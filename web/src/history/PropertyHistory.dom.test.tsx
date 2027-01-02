// @vitest-environment happy-dom
import axe from 'axe-core';
import { cleanup, render, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '../api';
import { historyApi, isTargetHistory, type HistoryRun, type TargetHistory } from './api';
import { HistoryView, PropertyHistory } from './PropertyHistory';

const run = (over: Partial<HistoryRun> = {}): HistoryRun => ({ run_id: 'run_2', state: 'failed', mode: 'sweep', apart: false, created_at: 1_790_000_000_000, trials: 40, inconclusive: 2, properties_recorded: true, ...over });
const history = (over: Partial<TargetHistory> = {}): TargetHistory => ({
  target: 'shop', more_runs: true, total: 60,
  runs: [run(), run({ run_id: 'run_1', state: 'cancelled', apart: true, properties_recorded: false, inconclusive: 0 })],
  properties: [{ guest: { id: '<b>paid once</b>' }, cells: [{ status: 'violation', rate: { kind: 'rate', basis: 'trials_false', k: 3, n: 40, point: 0.075, lower: 0.02, upper: 0.2 } }, null] }],
  ...over,
});
const text = (): string => document.body.textContent ?? '';

describe('PropertyHistory', () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('has a column for each run with its seeds, and says what was not recorded', async () => {
    vi.spyOn(historyApi, 'history').mockResolvedValue(history());
    const { container } = render(<PropertyHistory target="shop" />);
    await screen.findByRole('heading', { name: 'Properties over its runs' });
    expect(text()).toContain('40 seeds, 2 without a clear result');
    expect(text()).toContain('3/40');
    expect(text()).toContain('Cancelled, without faults or from a point of a trial');
    expect(text()).toContain('did not report the property, which is not a pass');
    expect(text()).toContain('not recorded');
    expect(text()).toContain('The first 1 of 60 properties');
    expect(text()).toContain('<b>paid once</b>');
    expect(document.querySelector('b')).toBeNull();
    expect((await axe.run(container, { rules: { 'color-contrast': { enabled: false } } })).violations).toEqual([]);
  });

  it('tells no run, no property and no answer apart', async () => {
    const { container } = render(<HistoryView history={history({ runs: [], properties: [] })} />);
    expect(container.innerHTML).toBe('');
    render(<HistoryView history={history({ properties: [], total: 0 })} />);
    expect(text()).toContain('None of its finished runs recorded a property.');
    cleanup();
    vi.spyOn(historyApi, 'history').mockRejectedValue(new ApiError(500, 'the store is locked'));
    render(<PropertyHistory target="shop" />);
    await waitFor(() => expect(text()).toContain('the store is locked'));
  });

  it('refuses an answer whose cells do not fit its runs', () => {
    expect(isTargetHistory(history())).toBe(true);
    expect(isTargetHistory(history({ runs: [run()] }))).toBe(false);
    expect(isTargetHistory({ ...history(), total: undefined })).toBe(false);
  });
});
