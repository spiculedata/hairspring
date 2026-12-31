import { describe, expect, it } from 'vitest';
import type { RunCompletion } from './types';
import { runOutcome } from './runOutcome';

const passed = (trials: number, completion?: RunCompletion) => runOutcome({ state: 'passed', trials, completion });

describe('runOutcome for a passed run whose completion is known', () => {
  it('shows "No failure seen" with the trial count, never "passed" and never a planned count it was not given', () => {
    const o = passed(30, { kind: 'complete' });
    expect(o).toMatchObject({ label: 'No failure seen', scope: '30 trials', tone: 'idle' });
    expect(o.scope).not.toMatch(/planned/);
    expect(passed(1, { kind: 'complete' }).scope).toBe('1 trial');
    expect(passed(4790, { kind: 'complete' }).scope).toBe('4,790 trials');
  });

  it('shows a neutral "No trials run" when no trial ran, never a green all-clear', () => {
    for (const completion of [undefined, { kind: 'complete' } as const]) {
      expect(passed(0, completion)).toMatchObject({ label: 'No trials run', tone: 'idle' });
      expect(passed(0, completion).scope).toBeUndefined();
    }
  });

  it('says "Stopped early" with trials run of planned when a limit cut the run short', () => {
    expect(passed(2, { kind: 'time_or_step_limited', trials_run: 2, trials_budget: 30 })).toEqual({
      label: 'Stopped early',
      scope: '2 of 30 planned trials',
      tone: 'idle',
      title: 'Server state: passed',
    });
    expect(passed(0, { kind: 'time_or_step_limited', trials_run: 0, trials_budget: 30 }).scope).toBe('0 of 30 planned trials');
  });

  it('does not say "Stopped early" or "40 of 30" when the limit was reached after every planned trial ran', () => {
    for (const [run, budget] of [[30, 30], [40, 30], [1, 1]] as const) {
      const o = passed(run, { kind: 'time_or_step_limited', trials_run: run, trials_budget: budget });
      expect(o.label).toBe('No failure seen');
      expect(o.scope).toBe(`${run} ${run === 1 ? 'trial' : 'trials'}`);
    }
    expect(passed(5, { kind: 'time_or_step_limited', trials_run: 5, trials_budget: 0 }).label).toBe('No failure seen');
  });

  it('says "Stopped early" for ended early, digest allowance used up, refused rows and aborted', () => {
    for (const kind of ['ended_early', 'digest_allowance_used_up', 'rows_refused', 'aborted'] as const) {
      expect(passed(5, { kind })).toMatchObject({ label: 'Stopped early', scope: '5 trials', tone: 'idle' });
    }
  });

  it('never calls a run that stopped at its first failure "No failure seen"', () => {
    const o = passed(3, { kind: 'stopped_at_first_failure' });
    expect(o.label).toBe('Stopped at first failure');
    expect(o.tone).toBe('bad');
  });

  it('shows a run still going as running, not as an outcome', () => {
    expect(passed(3, { kind: 'running' })).toMatchObject({ label: 'Running', tone: 'busy' });
  });
});

describe('runOutcome for a passed run whose completion is not known', () => {
  it('is neutral: no pass tone and no "No failure seen" until the completion has loaded', () => {
    for (const trials of [1, 30]) {
      const o = passed(trials);
      expect(o.label).toBe('Finished');
      expect(o.tone).toBe('idle');
      expect(o.scope).toBe(`${trials} ${trials === 1 ? 'trial' : 'trials'}`);
    }
  });
});

describe('runOutcome for a completion kind it does not know', () => {
  const unknown = { kind: 'something_new' } as unknown as RunCompletion;

  it('is a neutral "Finished", never "No failure seen", so an unknown server value cannot look like a pass', () => {
    const o = passed(30, unknown);
    expect(o).toMatchObject({ label: 'Finished', scope: '30 trials', tone: 'idle' });
    expect(o.label).not.toBe('No failure seen');
  });

  it('is "No trials run" when no trial ran', () => {
    expect(passed(0, unknown)).toMatchObject({ label: 'No trials run', tone: 'idle' });
  });
});

describe('runOutcome for the other states', () => {
  it('takes their words from the status table, without a scope', () => {
    for (const state of ['queued', 'running', 'inconclusive', 'failed', 'error', 'cancelled']) {
      const o = runOutcome({ state, trials: 3, completion: { kind: 'complete' } });
      expect(o.label).toBe(state[0].toUpperCase() + state.slice(1));
      expect(o.scope).toBeUndefined();
    }
    expect(runOutcome({ state: 'failed', trials: 3 }).tone).toBe('bad');
    expect(runOutcome({ state: 'running', trials: 3 }).tone).toBe('busy');
  });

  it('says how many of the planned trials ran when a limit ended an inconclusive run, and keeps the state\'s word', () => {
    const limited = (run: number, budget: number) =>
      runOutcome({ state: 'inconclusive', trials: run, completion: { kind: 'time_or_step_limited', trials_run: run, trials_budget: budget } });
    expect(limited(2, 30)).toEqual({
      label: 'Inconclusive',
      scope: '2 of 30 planned trials',
      tone: 'idle',
      title: 'Server state: inconclusive',
    });
    expect(limited(30, 30).scope).toBeUndefined();
    expect(runOutcome({ state: 'inconclusive', trials: 2 }).scope).toBeUndefined();
  });

  it('gives no other state a scope when a limit ended the run', () => {
    const completion = { kind: 'time_or_step_limited', trials_run: 2, trials_budget: 30 } as const;
    for (const state of ['failed', 'error', 'cancelled']) expect(runOutcome({ state, trials: 2, completion }).scope).toBeUndefined();
  });

  it('shows a state it does not know as a neutral "Unknown" and keeps the server word in the title', () => {
    expect(runOutcome({ state: 'succeeded', trials: 3, completion: { kind: 'complete' } })).toEqual({
      label: 'Unknown',
      tone: 'idle',
      title: 'Server state: succeeded',
    });
  });

  it('keeps the server word for a tooltip', () => {
    expect(runOutcome({ state: 'passed', trials: 3, completion: { kind: 'complete' } }).title).toBe('Server state: passed');
    expect(runOutcome({ state: 'failed', trials: 3 }).title).toBe('Server state: failed');
  });
});
