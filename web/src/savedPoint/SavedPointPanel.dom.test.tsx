// @vitest-environment happy-dom
import axe from 'axe-core';
import { act, cleanup, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { api, ApiError, setToken } from '../api';
import { seedsApi } from '../seeds/api';
import { failingRow, seedRow, stripPage } from '../seeds/fixtures';
import { MAX_STRIP_TRIALS } from '../seeds/strip';
import { STRIP_LIVE_MS } from '../seeds/useStrip';
import type { Target } from '../types';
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

/** A target of each kind of backend, as the server lists them. */
const targetOn = (backend: string, shared_start?: boolean): Target => ({
  name: `on-${backend}`, kind: 'process', description: '', budget: { max_steps: 1, max_trials: 1, wall_secs: 1 }, backend,
  capabilities: { replay: false, confirm: false, shrink: false, strict_verify: false, snapshot_branch: false, fault_injection: false, multi_process: false, shared_start },
});

describe('SavedPointPanel', () => {
  beforeEach(() => {
    vi.spyOn(api, 'targets').mockResolvedValue([targetOn('sim', false), targetOn('dhyve', true), targetOn('older'), { ...targetOn('not-here'), capabilities: null }]);
  });
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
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
    expect(lines[1]?.querySelector('.point-end')?.textContent).toBe('✕');
    expect(lines[0]?.querySelector('.point-end')?.textContent).toBe('◌');
    expect(tree.getAttribute('role')).toBe('list');
    expect(lines[0]?.textContent).toContain('no failure seen');
    expect(within(lines[1]!).getByRole('link').getAttribute('href')).toBe('/runs/run_1/trials/1');
    expect(screen.getByText(/There are no other points in this run/)).toBeTruthy();
  });

  it('never calls an excluded trial held or passed', async () => {
    serve('ee');
    mount();
    await screen.findByRole('list');
    expect(document.body.textContent).not.toMatch(/\bheld\b|\bpassed\b/);
    expect(document.body.textContent).toContain('not counted in any property rate');
  });

  it('stays short with hundreds of seeds and says how many each line stands for', async () => {
    serve('e'.repeat(640) + 'v');
    mount();
    const lines = within(await screen.findByRole('list')).getAllByRole('listitem');
    expect(lines).toHaveLength(2);
    expect(lines[0]?.textContent).toContain('Trial 640');
    expect(lines[1]?.textContent).toContain('640 seeds');
  });

  it.each(['sim', 'older', 'not-here', 'unheard-of'])('is left out, and asks for no trials, unless the server says the backend shares a start: %s', async (backend) => {
    const { strip } = serve('eve');
    const { container } = mount(backend);
    await waitFor(() => expect(api.targets).toHaveBeenCalled());
    await act(async () => { await Promise.resolve(); });
    expect(container.innerHTML).toBe('');
    expect(strip).not.toHaveBeenCalled();
  });

  it('goes by the capability and never by the name of the backend', async () => {
    vi.spyOn(api, 'targets').mockResolvedValue([targetOn('something-new', true)]);
    serve('eve');
    mount('something-new');
    expect(await screen.findByRole('list', { name: 'Seeds that start from the saved point' })).toBeTruthy();
  });

  it('speaks of stored results, not of judged seeds, when there is nothing to draw', async () => {
    serve('');
    const { rerender } = mount('dhyve', true);
    await waitFor(() => expect(screen.getByText(/No results are stored yet/)).toBeTruthy());
    rerender(<SavedPointPanel runId="run_1" backend="dhyve" live={false} />);
    await waitFor(() => expect(screen.getByText(/holds no stored results/)).toBeTruthy());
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

  it('opens exactly the seeds a group line stands for', async () => {
    serve('e'.repeat(300) + 'v'.repeat(40) + 'x');
    mount();
    const links = within(await screen.findByRole('list')).getAllByRole('link', { name: /^Show them/ });
    expect(links.map((l) => l.getAttribute('href'))).toEqual([
      '/runs/run_1/seeds?verdict=violation&from=312',
      '/runs/run_1/seeds?verdict=infra',
      '/runs/run_1/seeds?verdict=pass',
    ]);
    expect(links[0]?.textContent).toBe('Show them: 28 more, failed');
  });

  it('says how a big run is drawn, and speaks of failures only when there are some', async () => {
    serve('e'.repeat(60));
    mount();
    await screen.findByRole('list');
    expect(document.body.textContent).toContain('share a line');
    expect(document.body.textContent).not.toContain('first failures');
    cleanup();
    serve('e'.repeat(60) + 'v');
    mount();
    await screen.findByRole('list');
    expect(document.body.textContent).toContain('first failures');
  });

  it('says that a seed with an error of the host may not have started, only when there is one', async () => {
    serve('ex');
    mount();
    await screen.findByRole('list');
    expect(document.body.textContent).toMatch(/infrastructure error may never have started/);
    cleanup();
    serve('ev');
    mount();
    await screen.findByRole('list');
    expect(document.body.textContent).not.toMatch(/may never have started/);
  });

  it('does not link a trial that has no stored row', async () => {
    serve('ee', 1);
    mount();
    const lines = within(await screen.findByRole('list')).getAllByRole('listitem');
    expect(lines).toHaveLength(3);
    expect(lines[0]?.textContent).toContain('no stored row');
    expect(within(lines[0]!).queryByRole('link')).toBeNull();
    expect(within(lines[1]!).getByRole('link').getAttribute('href')).toBe('/runs/run_1/trials/1');
  });

  it('asks for the trials only once there are results', async () => {
    const { strip, trials } = serve('');
    mount();
    await screen.findByText(/holds no stored results/);
    expect(strip).toHaveBeenCalled();
    expect(trials).not.toHaveBeenCalled();
  });

  it('keeps the lines it has when a later request fails, and says so', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { strip } = serve('ev');
    mount('dhyve', true);
    await screen.findByRole('list');
    strip.mockRejectedValue(new ApiError(500, 'store unavailable'));
    await vi.advanceTimersByTimeAsync(STRIP_LIVE_MS * 2);
    await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('Could not load the newest seeds: store unavailable'));
    expect(screen.getAllByRole('listitem')).toHaveLength(2);
  });

  it('asks again while the run is live and stops when it has ended', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { strip, trials } = serve('ev');
    const { rerender } = mount('dhyve', true);
    await screen.findByRole('list');
    const first = strip.mock.calls.length;
    await vi.advanceTimersByTimeAsync(STRIP_LIVE_MS * 3);
    expect(strip.mock.calls.length).toBeGreaterThan(first);
    rerender(<SavedPointPanel runId="run_1" backend="dhyve" live={false} />);
    await vi.advanceTimersByTimeAsync(STRIP_LIVE_MS);
    const [atEnd, trialsAtEnd] = [strip.mock.calls.length, trials.mock.calls.length];
    await vi.advanceTimersByTimeAsync(STRIP_LIVE_MS * 10);
    expect(strip.mock.calls.length).toBe(atEnd);
    expect(trials.mock.calls.length).toBe(trialsAtEnd);
  });

  it('says when only the first trials are drawn', async () => {
    serve('e'.repeat(MAX_STRIP_TRIALS + 1));
    mount();
    expect(await screen.findByText('Only the first 250,000 trials are drawn.')).toBeTruthy();
  });

  it('has valid list and link markup', async () => {
    serve('eve');
    mount();
    await screen.findByRole('list');
    const result = await axe.run(document, { runOnly: { type: 'rule', values: ['list', 'listitem', 'link-name', 'aria-allowed-attr', 'aria-prohibited-attr', 'heading-order'] } });
    expect(result.violations.map((v) => v.id)).toEqual([]);
  });
});
