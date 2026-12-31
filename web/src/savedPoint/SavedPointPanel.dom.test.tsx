// @vitest-environment happy-dom
import axe from 'axe-core';
import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiError, setToken } from '../api';
import { seedsApi } from '../seeds/api';
import { failingRow, seedRow, stripPage } from '../seeds/fixtures';
import { SavedPointPanel } from './SavedPointPanel';

const serve = (codes: string, first = 0) => {
  const strip = vi.spyOn(seedsApi, 'strip').mockResolvedValue(stripPage({ codes, first_seq: first, scanned_trials: codes.length }));
  const trials = vi.spyOn(seedsApi, 'trials').mockResolvedValue({
    run_id: 'run_1',
    trials: [...codes].slice(0, 200).map((c, seq) => (c === 'v' ? failingRow({ seq, seed: String(1000 + seq) }) : seedRow({ seq, seed: String(1000 + seq) }))),
    next_cursor: null,
    scanned_trials: codes.length,
  });
  return { strip, trials };
};
const mount = (backend = 'dhyve', live = false) => render(<SavedPointPanel runId="run_1" backend={backend} live={live} />);

describe('SavedPointPanel', () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    setToken(null);
  });

  it('draws one saved point with a line for each seed, named by verdict and linked to its trial', async () => {
    serve('eve');
    mount();
    const tree = await screen.findByRole('list', { name: 'Seeds that start from the saved point' });
    const lines = within(tree).getAllByRole('listitem');
    expect(lines).toHaveLength(3);
    await waitFor(() => expect(lines[1]?.textContent).toContain('Seed 1001'));
    expect(lines[1]?.textContent).toContain('failed');
    expect(lines[0]?.textContent).toContain('no failure seen');
    expect(within(lines[1]!).getByRole('link').getAttribute('href')).toBe('/runs/run_1/trials/1');
    expect(screen.getByText(/There are no other points in this run/)).toBeTruthy();
  });

  it('never calls an excluded trial held or passed', async () => {
    serve('ee');
    mount();
    await screen.findByRole('list');
    expect(document.body.textContent).not.toMatch(/\bheld\b|\bpassed\b/);
    expect(document.body.textContent).toContain('not counted in any rate');
  });

  it('stays short with hundreds of seeds and says how many each line stands for', async () => {
    serve('e'.repeat(640) + 'v');
    mount();
    const lines = within(await screen.findByRole('list')).getAllByRole('listitem');
    expect(lines).toHaveLength(2);
    expect(lines[0]?.textContent).toContain('Trial 640');
    expect(lines[1]?.textContent).toContain('640 seeds');
  });

  it('says that there is no tree for another backend, and asks the server for nothing', () => {
    const { strip, trials } = serve('p');
    mount('sim');
    expect(screen.getByText(/no tree to draw/)).toBeTruthy();
    expect(screen.queryByRole('list')).toBeNull();
    expect(strip).not.toHaveBeenCalled();
    expect(trials).not.toHaveBeenCalled();
  });

  it('says there is nothing to draw yet, and for an ended run that no seed was judged', async () => {
    serve('');
    const { rerender } = mount('dhyve', true);
    await waitFor(() => expect(screen.getByText(/No seed has been judged yet/)).toBeTruthy());
    rerender(<SavedPointPanel runId="run_1" backend="dhyve" live={false} />);
    await waitFor(() => expect(screen.getByText(/ended before a seed was judged/)).toBeTruthy());
  });

  it('still draws the lines when the seeds could not be read', async () => {
    serve('ev');
    vi.spyOn(seedsApi, 'trials').mockRejectedValue(new ApiError(500, 'store unavailable'));
    mount();
    expect(within(await screen.findByRole('list')).getAllByRole('listitem')[1]?.textContent).toContain('Trial 1');
  });

  it('says what failed to load, in an alert', async () => {
    vi.spyOn(seedsApi, 'strip').mockRejectedValue(new ApiError(500, 'store unavailable'));
    vi.spyOn(seedsApi, 'trials').mockRejectedValue(new ApiError(500, 'store unavailable'));
    mount();
    await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('store unavailable'));
  });

  it('has valid list and link markup', async () => {
    serve('eve');
    mount();
    await screen.findByRole('list');
    const result = await axe.run(document, { runOnly: { type: 'rule', values: ['list', 'listitem', 'link-name', 'aria-allowed-attr', 'aria-prohibited-attr', 'heading-order'] } });
    expect(result.violations.map((v) => v.id)).toEqual([]);
  });
});
