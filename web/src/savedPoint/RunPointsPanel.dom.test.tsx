// @vitest-environment happy-dom
import axe from 'axe-core';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { api, ApiError } from '../api';
import { resetMeForTests } from '../meStore';
import { seedsApi } from '../seeds/api';
import { seedRow, stripPage } from '../seeds/fixtures';
import { branchFormPath } from '../router';
import type { Target } from '../types';
import { branchesApi, type RunPoints } from './branches';
import { branch, points } from './branchFixtures';
import { RunPointsPanel } from './RunPointsPanel';

const answer = (p: RunPoints) => vi.spyOn(branchesApi, 'points').mockResolvedValue(p);
const mount = (backend = 'dhyve') => render(<RunPointsPanel runId="run_1" backend={backend} live={false} />);
const targetOn = (backend: string, shared_start: boolean): Target => ({
  name: `on-${backend}`, kind: 'process', description: '', budget: { max_steps: 1, max_trials: 1, wall_secs: 1 }, backend,
  capabilities: { replay: false, confirm: false, shrink: false, strict_verify: false, snapshot_branch: false, fault_injection: false, multi_process: false, shared_start },
});
const type = (label: string | RegExp, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });

describe('RunPointsPanel', () => {
  beforeEach(() => {
    resetMeForTests();
    vi.spyOn(api, 'me').mockResolvedValue({ role: 'run', open_mode: false, can: { read: true, run: true, admin: false }, roles: ['read', 'run', 'admin'] });
    vi.spyOn(api, 'targets').mockResolvedValue([targetOn('sim', false), targetOn('dhyve', true)]);
    vi.spyOn(seedsApi, 'strip').mockResolvedValue(stripPage({ codes: 'e', first_seq: 0, scanned_trials: 1 }));
    vi.spyOn(seedsApi, 'trials').mockResolvedValue({ run_id: 'run_1', trials: [seedRow({ seq: 0, seed: '1' })], next_cursor: null, scanned_trials: 1 });
  });
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('shows a run of a target without the setting as it always was', async () => {
    const asked = answer(points([], { available: false, why_not: 'the target does not have `branch_points = true`' }));
    mount();
    await screen.findByRole('list');
    await waitFor(() => expect(asked).toHaveBeenCalled());
    expect(screen.getByText(/There are no other points in this run/)).toBeTruthy();
    expect(screen.queryByText('Points inside a trial')).toBeNull();
  });

  it('asks and draws nothing for a backend whose seeds do not share a start', async () => {
    const asked = answer(points([]));
    const { container } = mount('sim');
    await waitFor(() => expect(api.targets).toHaveBeenCalled());
    await Promise.resolve();
    expect(container.textContent).toBe('');
    expect(asked).not.toHaveBeenCalled();
  });

  it('lists each branch with its point, its trial and what came of it', async () => {
    answer(points([branch({ violations: 2 }), branch({ run_id: 'run_c', state: 'error', checked: false, trials: 0, error: 'the repeat was not the same run' })], { branch_count: 150 }));
    mount();
    const list = await screen.findByRole('list', { name: 'Branches from this run' });
    expect(within(list).getByRole('heading', { level: 3, name: 'Trial 7, seed 18446744073709551615' })).toBeTruthy();
    expect(list.textContent).toContain('Right after the line half way (5,000 processor branches after the save)');
    expect(list.textContent).toContain('10 other seeds from here: 2 failed');
    expect(within(list).getByRole('link', { name: 'Open the run run_b' }).getAttribute('href')).toBe('/runs/run_b');
    expect(list.textContent).toContain('no result from this point');
    expect(list.textContent).toContain('the repeat was not the same run');
    expect(screen.getByText('The newest 2 of 150 branches are listed.')).toBeTruthy();
    expect(screen.queryByText(/There are no other points in this run/)).toBeNull();
  });

  it('stays short with hundreds of branches', async () => {
    const many = Array.from({ length: 200 }, (_, i) => branch({ run_id: `run_${i}`, point: `p${i % 25}` }));
    answer(points(many));
    mount();
    const list = await screen.findByRole('list', { name: 'Branches from this run' });
    expect(list.querySelectorAll('.point-root')).toHaveLength(10);
    expect(within(list).getAllByRole('link', { name: /Open the run/ })).toHaveLength(80);
    expect(screen.getByText('15 older points')).toBeTruthy();
  });

  it('says that a run is a branch, and of what', async () => {
    answer(points([], { branch_of: branch({ from_run: 'run_0' }), available: false }));
    mount();
    expect((await screen.findByText(/This run is a branch/)).textContent).toContain('Trial 7');
    expect(await screen.findByText('The seeds of this run start from this one point.')).toBeTruthy();
    expect(document.body.textContent).not.toContain('before any seed was used');
  });

  it.each([
    ['not checked', { state: 'error', checked: false, violations: null }, /was not repeated and checked/],
    ['still going', { state: 'running', checked: null, violations: null }, /are to start from this one point/],
    ['cancelled', { state: 'cancelled', checked: null, violations: null }, /cancelled and stored no record/],
  ] as const)('does not say that the seeds of a branch start from its point when it is %s', async (_, change, caption) => {
    answer(points([], { branch_of: branch({ from_run: 'run_0', ...change }), available: false }));
    mount();
    expect(await screen.findByText(caption)).toBeTruthy();
    expect(document.body.textContent).not.toContain('The seeds of this run start from this one point');
    expect(document.body.textContent).not.toContain('The machine was saved at this moment');
    expect(document.body.textContent).not.toContain('before any seed was used');
  });

  it('says when the points could not be loaded, and claims nothing about other points', async () => {
    vi.spyOn(branchesApi, 'points').mockRejectedValue(new ApiError(500, 'the store is busy'));
    mount();
    expect(await screen.findByText(/the store is busy/)).toBeTruthy();
    await screen.findByRole('list');
    expect(document.body.textContent).not.toContain('no other points');
    expect(document.body.textContent).not.toContain('before any seed was used');
  });

  it('gives a branch without a check no count of failures', async () => {
    answer(points([branch({ state: 'error', checked: false, violations: null }), branch({ run_id: 'run_c', state: 'cancelled', checked: null, violations: null })]));
    mount();
    const list = await screen.findByRole('list', { name: 'Branches from this run' });
    expect([...list.querySelectorAll('.point-result')].map((r) => r.textContent)).toEqual([expect.stringMatching(/no result from this point/), 'cancelled']);
    expect(list.querySelector('.point-code-v')).toBeNull();
  });

  it('starts a branch and lists it, without leaving the page', async () => {
    const asked = answer(points([]));
    const start = vi.spyOn(branchesApi, 'start').mockResolvedValue({ run: { id: 'run_b' } });
    mount();
    fireEvent.click(await screen.findByText('Run other seeds from another moment'));
    type(/Trial number/, '7');
    type('Text in the line', 'job done');
    asked.mockResolvedValue(points([branch({ state: 'queued', checked: null })]));
    await waitFor(() => expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Start the branch' }).disabled).toBe(false));
    fireEvent.click(screen.getByRole('button', { name: 'Start the branch' }));
    await waitFor(() => expect(start).toHaveBeenCalledWith('run_1', { trial: 7, at: { after_line: { text: 'job done', occurrence: 1 } }, seeds: 10 }));
    expect(await screen.findByText('waiting for a worker')).toBeTruthy();
  });

  it('opens the form for the trial the reader comes from', async () => {
    window.history.replaceState({}, '', branchFormPath('run_1', 41));
    answer(points([]));
    mount();
    expect((await screen.findByLabelText<HTMLInputElement>(/Trial number/)).value).toBe('41');
    expect(screen.getByText('Run other seeds from another moment').closest('details')?.open).toBe(true);
    // The form is far down the page: without this the reader lands at the top and sees nothing of it.
    expect(document.activeElement).toBe(screen.getByLabelText('Text in the line'));
    expect(document.body.textContent).toContain('as its Output section shows it');
    window.history.replaceState({}, '', '/');
  });

  it('does not pull the reader back to the form when the run ends', async () => {
    window.history.replaceState({}, '', branchFormPath('run_1', 41));
    answer(points([]));
    const { rerender } = render(<RunPointsPanel runId="run_1" backend="dhyve" live />);
    const first = await screen.findByLabelText('Text in the line');
    expect(document.activeElement).toBe(first);
    first.blur();
    rerender(<RunPointsPanel runId="run_1" backend="dhyve" live={false} />);
    await waitFor(() => expect(screen.getByLabelText('Text in the line')).not.toBe(first));
    expect(document.activeElement).toBe(document.body);
    window.history.replaceState({}, '', '/');
  });

  it('puts the cursor in the first field that is wrong and shows what the server refused', async () => {
    answer(points([]));
    const start = vi.spyOn(branchesApi, 'start').mockRejectedValue(new ApiError(400, 'a branch can be at most 2 levels deep'));
    mount();
    fireEvent.click(await screen.findByText('Run other seeds from another moment'));
    await waitFor(() => expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Start the branch' }).disabled).toBe(false));
    fireEvent.click(screen.getByRole('button', { name: 'Start the branch' }));
    expect(document.activeElement).toBe(screen.getByLabelText(/Trial number/));
    expect(start).not.toHaveBeenCalled();
    type(/Trial number/, '7');
    fireEvent.click(screen.getByLabelText('At a count of processor branches'));
    type('Processor branches after the save', '5000');
    fireEvent.click(screen.getByRole('button', { name: 'Start the branch' }));
    expect((await screen.findByText(/at most 2 levels/)).getAttribute('role')).toBe('alert');
  });

  it('says who may not start one, and keeps the button off', async () => {
    vi.mocked(api.me).mockResolvedValue({ role: 'read', open_mode: false, can: { read: true, run: false, admin: false }, roles: ['read', 'run', 'admin'] });
    answer(points([]));
    mount();
    fireEvent.click(await screen.findByText('Run other seeds from another moment'));
    expect(await screen.findByText(/Your role \(read\) cannot start runs/)).toBeTruthy();
    expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Start the branch' }).disabled).toBe(true);
  });

  it('gives the form the time limit of the server', async () => {
    vi.mocked(api.me).mockResolvedValue({ role: 'run', open_mode: false, can: { read: true, run: true, admin: false }, roles: ['read', 'run', 'admin'], run: { max_wall_secs: 7200 } });
    answer(points([]));
    mount();
    fireEvent.click(await screen.findByText('Run other seeds from another moment'));
    expect(await screen.findByLabelText('Time limit in seconds (1 to 7,200, optional)')).toBeTruthy();
  });

  it('shows text of the program as text', async () => {
    answer(points([branch({ line: '<b>x</b>\u202e' })]));
    const { container } = mount();
    await screen.findByRole('list', { name: 'Branches from this run' });
    expect(container.querySelector('b')).toBeNull();
    expect(container.textContent).not.toContain('\u202e');
  });

  it('has no accessibility problem that axe finds, with the form open', async () => {
    answer(points([branch({ violations: 1 })]));
    const { container } = mount();
    fireEvent.click(await screen.findByText('Run other seeds from another moment'));
    const { violations } = await axe.run(container, { rules: { 'color-contrast': { enabled: false }, region: { enabled: false } } });
    expect(violations.map((v) => v.id)).toEqual([]);
  });
});
