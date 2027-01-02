import { describe, expect, it } from 'vitest';
import type { FindingStatus, RateCellData, RunCompletion, SweepSummary } from '../types';
import { sweepCounts } from './runPanelWording';
import { runPanelModel as placed, type RunPanelInput } from './runPanelModel';

const complete: RunCompletion = { kind: 'complete' };
const sweepSummary = (over: Partial<SweepSummary> = {}): SweepSummary => ({
  trials: 100,
  passes: 97,
  violations: 3,
  inconclusive: 0,
  unusable: 0,
  infra: 0,
  first_failing_seeds: ['1016'],
  ...over,
});
const rateCell: RateCellData = { kind: 'rate', basis: 'TrialsFalse', k: 3, n: 100, point: 0.03, lower: 0.0103, upper: 0.0851 };

function input(over: Partial<RunPanelInput> = {}): RunPanelInput {
  return {
    state: 'passed',
    trials: 30,
    completion: complete,
    sweepPartial: false,
    failureCount: 0,
    failedRates: [],
    findings: [],
    ...over,
  };
}

/** Every sentence of the page on its side, wherever it stands. */
function runPanelModel(i: RunPanelInput): { shows: readonly string[]; doesNotShow: readonly string[] } {
  const m = placed(i);
  return { shows: [...m.answer, ...m.shows], doesNotShow: [...m.limits, ...m.doesNotShow] };
}
const all = (m: { shows: readonly string[]; doesNotShow: readonly string[] }): string => [...m.shows, ...m.doesNotShow].join('\n');

describe('a run with no sweep summary (the server reports mode "search" for sweeps too, so the panel never asserts a mode)', () => {
  it('that has a failure shows the failure and states no rate, without saying it was a search', () => {
    const m = runPanelModel(input({ state: 'failed', trials: 4, completion: { kind: 'stopped_at_first_failure' }, failureCount: 1, firstFailingSeed: '1016' }));
    expect(m.shows).toContain('A failure: seed 1016 failed.');
    expect(m.doesNotShow).toContain('A sweep rate: the server gave no sweep summary for this run, so no rate is stated here.');
    expect(all(m)).not.toMatch(/\bsearch\b/i);
  });
  it('that has a failure without a seed still says a failure was recorded', () => {
    const m = runPanelModel(input({ state: 'failed', completion: { kind: 'stopped_at_first_failure' }, failureCount: 2 }));
    expect(m.shows).toContain('2 failure records were stored for this run.');
  });
  it('with no failure gives the trial count and denies that the target cannot fail', () => {
    const m = runPanelModel(input());
    expect(m.shows).toEqual(['30 trials ran.']);
    expect(m.doesNotShow).toContain('That the target cannot fail: only those trials were run.');
    expect(all(m)).not.toMatch(/\bsearch\b/i);
  });
  it('that stopped early gives counts only, as the server marks, and never says none failed', () => {
    const m = runPanelModel(
      input({ trials: 2, completion: { kind: 'time_or_step_limited', trials_run: 2, trials_budget: 30 }, completionLabel: 'time- or step-limited (2 of 30 trials)' }),
    );
    expect(m.shows).toContain('2 trials ran.');
    expect(m.doesNotShow).toContain('How the run ended, as the server marks it: time- or step-limited (2 of 30 trials). The figures are counts of the trials that ran, not a rate.');
    expect(all(m)).not.toMatch(/none of them failed|did not fail/);
  });
});

describe('a sweep', () => {
  const base = { trials: 100 } as const;
  it('with failures gives the rate for the trials run with the server interval, and no other rate', () => {
    const m = runPanelModel(input({ ...base, state: 'failed', sweep: sweepSummary(), failureCount: 1, failedRates: [rateCell] }));
    expect(m.shows).toContain('3 of 100 trials failed.');
    expect(m.shows).toContain('Rate for the trials run: 3/100 · 3.00% · [1.03%–8.51%]');
    expect(m.doesNotShow).toContain('How often it fails outside these trials: the rate is for the trials run.');
  });
  it('with failures but no rate cell loaded states the counts and no rate', () => {
    const m = runPanelModel(input({ ...base, state: 'failed', sweep: sweepSummary(), failureCount: 1 }));
    expect(m.shows).toContain('3 of 100 trials failed.');
    expect(all(m)).not.toMatch(/Rate for the trials run/);
  });
  it('with several failed properties points to the table instead of choosing one rate', () => {
    const m = runPanelModel(input({ ...base, state: 'failed', sweep: sweepSummary(), failureCount: 2, failedPropertyCount: 2 }));
    expect(m.shows).toContain('2 properties failed; any rate is in the property table.');
    expect(all(m)).not.toMatch(/Rate for the trials run: /);
  });
  it('with no failure says only that those trials did not fail', () => {
    const m = runPanelModel(input({ ...base, sweep: sweepSummary({ passes: 100, violations: 0, first_failing_seeds: [] }) }));
    expect(m.shows).toContain('None of the 100 trials failed.');
    expect(m.doesNotShow).toContain('That the target cannot fail. A sweep with no failure says only that those trials did not fail.');
  });
  it('lists timeouts, unusable trials and host failures apart from every rate', () => {
    const m = runPanelModel(input({ ...base, sweep: sweepSummary({ trials: 110, passes: 100, violations: 0, inconclusive: 4, unusable: 2, infra: 4, first_failing_seeds: [] }) }));
    expect(m.doesNotShow).toContain('Not in any rate: 4 timed out or were cut short, 2 could not be used, 4 failed in the host.');
  });
  it('that was cancelled says on both sides that a trial failed, when only its seed is known', () => {
    const m = runPanelModel(input({ ...base, state: 'cancelled', completion: { kind: 'aborted' }, completionLabel: 'aborted', firstFailingSeed: '7' }));
    expect(m.shows.join(' ')).toContain('7');
    expect(m.doesNotShow).toContain('How often the target fails: the run did not finish.');
  });

  it('that ended in an error or was cancelled gives counts only and no rate', () => {
    const m = runPanelModel(
      input({ ...base, state: 'cancelled', completion: { kind: 'aborted' }, completionLabel: 'aborted', sweep: sweepSummary(), sweepPartial: true, failedRates: [rateCell] }),
    );
    expect(m.shows).toContain('100 trials ran, 3 of them failed.');
    expect(m.doesNotShow).toContain('A rate: the sweep stopped when something happened, so the figures are counts only and stopping then can bias them.');
    expect(all(m)).not.toMatch(/Rate for the trials run/);
  });
  it('without a server summary gives the trial count and no rate', () => {
    const m = runPanelModel(input({ ...base, completion: { kind: 'ended_early' }, completionLabel: 'ended early: trial data is incomplete', failedRates: [rateCell] }));
    expect(m.shows).toEqual(['100 trials ran.']);
    expect(m.doesNotShow).toContain('A sweep rate: the server gave no sweep summary for this run, so no rate is stated here.');
    expect(all(m)).not.toMatch(/Rate for the trials run/);
  });
  it('with a full sweep summary but a stopped-early completion still states counts only', () => {
    const m = runPanelModel(
      input({ ...base, trials: 60, completion: { kind: 'time_or_step_limited', trials_run: 60, trials_budget: 100 }, completionLabel: 'time- or step-limited (60 of 100 trials)', sweep: sweepSummary({ trials: 60, passes: 60, violations: 0, first_failing_seeds: [] }) }),
    );
    expect(all(m)).not.toMatch(/did not fail/);
  });
});

describe('a sweep as the real server reports it (run mode "search", with a sweep summary)', () => {
  it('is treated as a sweep: rate, not the search sentence', () => {
    const m = runPanelModel(input({ state: 'failed', trials: 100, sweep: sweepSummary(), failureCount: 1, failedRates: [rateCell] }));
    expect(m.shows).toContain('Rate for the trials run: 3/100 · 3.00% · [1.03%–8.51%]');
    expect(all(m)).not.toMatch(/a search ends/);
  });
  it('with none failing says only that those trials did not fail', () => {
    const m = runPanelModel(input({ trials: 100, sweep: sweepSummary({ passes: 100, violations: 0, first_failing_seeds: [] }) }));
    expect(m.shows).toContain('None of the 100 trials failed.');
  });
  it('that errored gives counts only', () => {
    const m = runPanelModel(input({ state: 'error', trials: 100, completion: { kind: 'aborted' }, sweep: sweepSummary(), sweepPartial: true }));
    expect(m.shows).toContain('100 trials ran, 3 of them failed.');
    expect(all(m)).not.toMatch(/Rate for the trials run|a search ends/);
  });
  it('does not say none failed when the run is marked failed or holds a failure record', () => {
    const clean = sweepSummary({ passes: 100, violations: 0, first_failing_seeds: [] });
    for (const over of [{ state: 'failed' }, { failureCount: 1 }]) {
      const m = runPanelModel(input({ trials: 100, sweep: clean, ...over }));
      expect(m.shows.join('\n')).not.toMatch(/did not fail/);
      expect(m.shows.length).toBeGreaterThan(0);
    }
  });
  it('states counts only until the property page has loaded', () => {
    const m = runPanelModel(input({ trials: 100, completion: undefined, sweep: sweepSummary(), failedRates: [rateCell] }));
    expect(m.shows).toEqual(['A failure: seed 1016 failed.', '100 trials ran, 3 of them failed.']);
    expect(m.doesNotShow).toContain('How the run ended: its completion has not loaded.');
  });
});

describe('whatever the mode', () => {
  it('says nothing was run for zero trials', () => {
    const m = runPanelModel(input({ trials: 0 }));
    expect(m.shows).toEqual(['No trials were run.']);
    expect(m.doesNotShow).toEqual(['Anything about the target: nothing was run.']);
  });
  it('makes no result claim while the run is going', () => {
    for (const state of ['queued', 'running']) {
      const m = runPanelModel(input({ state, trials: 7 }));
      expect(m.shows).toEqual(['The run has not finished, so nothing here is a result yet.']);
    }
    expect(runPanelModel(input({ completion: { kind: 'running' } })).shows).toEqual(['The run has not finished, so nothing here is a result yet.']);
  });
  it('says an errored or cancelled run has no result', () => {
    for (const [state, how] of [['error', 'The run ended in an error.'], ['cancelled', 'The run was cancelled.']]) {
      const m = runPanelModel(input({ state, trials: 5, completion: { kind: 'aborted' }, completionLabel: 'aborted' }));
      expect(m.shows).toContain(how);
      expect(m.shows).toContain('5 trials ran before it stopped. The figures are counts only.');
      expect(m.doesNotShow).toContain('Whether the target fails: the run did not finish.');
    }
  });
  it('does not say that it is not known whether the target fails once a trial has failed', () => {
    const cut = { state: 'cancelled', completion: { kind: 'aborted' }, completionLabel: 'aborted' } as const;
    const seen = [
      input({ ...cut, trials: 15, failureCount: 1 }),
      input({ ...cut, sweep: sweepSummary(), sweepPartial: true }),
      input({ ...cut, state: 'error', firstFailingSeed: '202' }),
      input({ state: 'running', failureCount: 1 }),
    ];
    for (const m of seen.map(runPanelModel)) {
      expect(all(m)).not.toContain('Whether the target fails');
      expect(m.doesNotShow[0]).toMatch(/^How often the target fails: the run (did not finish|has not finished)\.$/);
    }
  });
  it('makes no claim for a state it does not know', () => {
    expect(runPanelModel(input({ state: 'mystery' })).shows).toEqual(['The server sent a run state this page does not know, so it makes no claim.']);
  });
  it('makes no claim from a passed run whose completion has not loaded', () => {
    const m = runPanelModel(input({ completion: undefined }));
    expect(m.shows).toEqual(['30 trials ran.']);
    expect(m.doesNotShow).toContain('How the run ended: its completion has not loaded.');
  });
  it('treats incomplete trial data as stopped early', () => {
    const m = runPanelModel(input({ ingestIncomplete: true }));
    expect(all(m)).not.toMatch(/none of them failed/);
  });
  it('lists what was left out of every rate, using the existing wording', () => {
    const m = runPanelModel(input({ excluded: { degraded: 9, perturbing: 0, inconclusive: 13, report_missing: 0 } }));
    expect(all(m)).toContain('Excluded from every rate: 9 degraded, 13 inconclusive.');
  });
  it('says unverified worker data is included', () => {
    const m = runPanelModel(input({ unverifiedWorkerData: true }));
    expect(m.doesNotShow).toContain('That the trial data is trustworthy: it includes unverified worker data.');
  });
  it('says no failure is confirmed when every failure has a status and none is confirmed or verified', () => {
    const open = runPanelModel(input({ state: 'failed', failureCount: 2, firstFailingSeed: '3', findings: ['candidate', 'rerun_repeated'] }));
    expect(open.doesNotShow).toContain('That a failure is confirmed: no failure of this run has a confirmed or verified status.');
    const future = runPanelModel(input({ state: 'failed', failureCount: 1, firstFailingSeed: '3', findings: ['from_the_future' as FindingStatus] }));
    expect(all(future)).not.toMatch(/That a failure is confirmed/);
    const done = runPanelModel(input({ state: 'failed', failureCount: 2, firstFailingSeed: '3', findings: ['candidate', 'confirmed'] }));
    expect(all(done)).not.toMatch(/That a failure is confirmed/);
    const unknown = runPanelModel(input({ state: 'failed', failureCount: 1, firstFailingSeed: '3', findings: [undefined] }));
    expect(all(unknown)).not.toMatch(/That a failure is confirmed/);
  });
});

describe('no case reads as a pass', () => {
  const PASS_LOOKING = /\b(pass|passed|passes|passing|safe|correct|healthy|no bugs?|always holds|all good|ok)\b/i;
  const NONE_FAILED = /none of them failed|did not fail/;
  const cases: ReadonlyArray<readonly [string, RunPanelInput, boolean]> = [
    ['zero trials', input({ trials: 0 }), false],
    ['zero trials, failed state', input({ state: 'failed', trials: 0 }), false],
    ['unknown state', input({ state: 'mystery' }), false],
    ['unknown completion', input({ completion: undefined }), false],
    ['running', input({ state: 'running' }), false],
    ['queued', input({ state: 'queued' }), false],
    ['error', input({ state: 'error', completion: { kind: 'aborted' } }), false],
    ['cancelled', input({ state: 'cancelled', completion: { kind: 'aborted' } }), false],
    ['ended early', input({ completion: { kind: 'ended_early' } }), false],
    ['digest allowance used up', input({ completion: { kind: 'digest_allowance_used_up' } }), false],
    ['refused rows', input({ completion: { kind: 'rows_refused' } }), false],
    ['step limited', input({ completion: { kind: 'time_or_step_limited', trials_run: 2, trials_budget: 30 } }), false],
    ['ingest incomplete', input({ ingestIncomplete: true }), false],
    ['sweep partial', input({ sweep: sweepSummary({ passes: 100, violations: 0 }), sweepPartial: true }), false],
    ['no summary, failure', input({ state: 'failed', failureCount: 1, firstFailingSeed: '3' }), false],
    ['sweep that rated nothing', input({ sweep: sweepSummary({ trials: 3, passes: 0, violations: 0, infra: 3, first_failing_seeds: [] }) }), false],
    ['no summary, no failure', input(), true],
    ['sweep with no failure', input({ sweep: sweepSummary({ passes: 100, violations: 0, first_failing_seeds: [] }) }), true],
  ];
  it.each(cases)('%s', (_name, i, mayDescribeNoFailure) => {
    const m = runPanelModel(i);
    expect(all(m)).not.toMatch(PASS_LOOKING);
    // Only the does-not-show side may say "cannot fail", and only to deny it.
    expect(m.shows.join('\n')).not.toMatch(/cannot fail/);
    expect(all(m)).not.toMatch(/reproduced/i);
    if (!mayDescribeNoFailure) expect(m.shows.join('\n')).not.toMatch(NONE_FAILED);
    expect(m.shows.length).toBeGreaterThan(0);
    expect(m.doesNotShow.length).toBeGreaterThan(0);
  });

  it.each([
    [20, 0, 20, 'All 20 trials failed.'],
    [20, 20, 0, 'None of the 20 trials failed.'],
    [600, 597, 3, '3 of 600 trials failed.'],
    [600, 593, 3, '3 of 600 trials failed, 593 did not, and 4 had no clear result.'],
    [20, 0, 18, '18 of 20 trials failed, and 2 had no clear result.'],
    [20, 18, 0, 'None of the 18 trials with a clear result failed.'],
    [1, 0, 1, 'The one trial failed.'],
    [1, 1, 0, 'The one trial did not fail.'],
  ])('says in one sentence how many of %i trials failed (%i held, %i failed)', (trials, passes, violations, said) => {
    expect(sweepCounts(trials, passes, violations)).toBe(said);
  });
});

describe('the answer, which is never behind a line that opens', () => {
  const FAILED = 'A failure: seed 7 failed.';
  const UNCONFIRMED = 'That a failure is confirmed: no failure of this run has a confirmed or verified status.';
  const failed = { state: 'failed', failureCount: 1, findings: ['candidate'] as FindingStatus[] };
  const timedOut = (over: Partial<SweepSummary>) => sweepSummary({ trials: 200, inconclusive: 195, violations: 0, passes: 5, first_failing_seeds: [], ...over });

  it('names the failing seed before the count of a search', () => {
    const m = placed(input({ ...failed, trials: 7, firstFailingSeed: '7' }));
    expect(m.answer).toEqual([FAILED, '7 trials ran.']);
    expect(m.limits[0]).toBe(UNCONFIRMED);
  });

  it('takes the seed from the stored failure when nothing else has it', () => {
    expect(placed(input({ ...failed, trials: 1, storedSeed: '7' })).answer[0]).toBe(FAILED);
  });

  it.each(['cancelled', 'error'])('names the failing seed of a run that ended as %s, with the counts', (state) => {
    const m = placed(input({ ...failed, state, trials: 15, sweep: sweepSummary({ trials: 15, passes: 13, violations: 2, first_failing_seeds: ['7'] }), sweepPartial: true }));
    expect(m.answer[0]).toBe(FAILED);
    expect(m.answer).toContain('15 trials ran, 2 of them failed.');
    expect(m.limits).toContain(UNCONFIRMED);
  });

  it('names the time-outs beside the few trials that did not fail', () => {
    const m = placed(input({ trials: 200, state: 'inconclusive', sweep: timedOut({}) }));
    expect(m.answer).toEqual(['None of the 5 trials with a clear result failed.', '195 of 200 trials timed out or were cut short, so they say nothing either way.']);
  });

  it('names them for a sweep that stopped early too', () => {
    const m = placed(input({ trials: 200, state: 'inconclusive', sweep: timedOut({}), sweepPartial: true }));
    expect(m.answer.join(' ')).toContain('195 of 200 trials timed out');
  });

  it('has the failure, the counts and the time-outs when there are all three', () => {
    const m = placed(input({ ...failed, trials: 200, sweep: timedOut({ violations: 1, passes: 4, first_failing_seeds: ['7'] }) }));
    expect(m.answer).toEqual([FAILED, '1 of 200 trials failed, 4 did not, and 195 had no clear result.', 'Of those without a clear result, 195 timed out or were cut short.']);
  });

  it('tells trials that could not be used from those that timed out', () => {
    const m = placed(input({ trials: 200, state: 'inconclusive', sweep: timedOut({ inconclusive: 190, infra: 5 }) }));
    expect(m.answer[1]).toBe('195 of 200 trials had no clear result, 190 of them because they timed out or were cut short.');
  });

  it('has the trials without an answer of a search, which has no summary', () => {
    const excluded = { degraded: 0, perturbing: 0, inconclusive: 195, report_missing: 0 };
    const m = placed(input({ trials: 200, excluded }));
    expect(m.answer).toEqual(['200 trials ran.', 'Excluded from every rate: 195 inconclusive.']);
    expect(m.doesNotShow).not.toContain('Excluded from every rate: 195 inconclusive.');
  });

  it('names the trials without an answer where the counts do not, as before the property page has come', () => {
    const m = placed(input({ ...failed, trials: 200, completion: undefined, sweep: timedOut({ violations: 1, passes: 4, first_failing_seeds: ['7'] }) }));
    expect(m.answer).toEqual([FAILED, '200 trials ran, 1 of them failed.', '195 of 200 trials timed out or were cut short, so they say nothing either way.']);
  });

  it('says nothing of the trials of a run in a state it does not know', () => {
    const m = placed(input({ state: 'mystery', trials: 200, sweep: timedOut({ violations: 0 }) }));
    expect(m.answer).toEqual(['The server sent a run state this page does not know, so it makes no claim.']);
  });

  it('speaks of no time-out where there was none', () => {
    const m = placed(input({ trials: 200, state: 'inconclusive', sweep: timedOut({ inconclusive: 0, unusable: 5, passes: 195 }) }));
    expect(m.answer[1]).toBe('5 of 200 trials had no clear result.');
  });

  it('keeps data that is not to be trusted in the open', () => {
    expect(placed(input({ unverifiedWorkerData: true })).limits).toContain('That the trial data is trustworthy: it includes unverified worker data.');
  });

  it('speaks of a rate only where one is shown, and else leads with what is not confirmed', () => {
    const OUTSIDE = 'How often it fails outside these trials: the rate is for the trials run.';
    const noRate = placed(input({ ...failed, trials: 200, sweep: timedOut({ violations: 1, passes: 4, first_failing_seeds: ['7'] }) }));
    expect(noRate.limits).toEqual([UNCONFIRMED]);
    expect([...noRate.shows, ...noRate.doesNotShow]).not.toContain(OUTSIDE);
    const rated = placed(input({ ...failed, trials: 100, sweep: sweepSummary(), failedRates: [rateCell] }));
    expect(rated.limits).toEqual([OUTSIDE, UNCONFIRMED]);
    expect(placed(input({ ...failed, findings: ['confirmed'], trials: 100, sweep: sweepSummary() })).limits).toEqual([OUTSIDE]);
  });

  it('says each sentence once', () => {
    const m = placed(input({ ...failed, firstFailingSeed: '7', sweep: sweepSummary({ first_failing_seeds: ['7'] }) }));
    const lines = [...m.answer, ...m.shows, ...m.limits, ...m.doesNotShow];
    expect(new Set(lines).size).toBe(lines.length);
  });
});
