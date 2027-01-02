import { describe, expect, it } from 'vitest';
import { trialRow } from '../trial/fixtures';
import type { FailureSummary } from '../types';
import { answerOf } from './answer';

const WORD = 'reproduced';
const record = (message = 'two holders at once'): FailureSummary => ({ id: 'f', run_id: 'r', target: 'lock', message, original_len: 0, shrunk_len: 0, bundle_hash: 'aa', created_at: 1 });
const HOW_OFTEN = 'This does not say how often it fails';

describe('the title', () => {
  it('names the target, the seed and what came of it', () => {
    expect(answerOf({ trial: trialRow({ seed: '5' }), target: 'shop' }).title).toBe('shop: seed 5 failed');
    expect(answerOf({ trial: trialRow({ seed: '5', verdict: 'pass' }), target: 'shop' }).title).toBe('shop: seed 5 did not fail');
    expect(answerOf({ record: record(), seed: '7', target: 'lock' }).title).toBe('lock: seed 7 failed');
  });
  it('says that it is a stored failure where the server does not say the seed', () => {
    expect(answerOf({ record: record(), target: 'lock' }).title).toBe('lock: a stored failure');
  });
});

describe('the limit', () => {
  it.each(['candidate', 'rerun_repeated', 'control_failed', 'confirmed', 'verified'])('never says how often it fails: %s', (finding) => {
    expect(answerOf({ record: record(), finding }).limit).toContain(HOW_OFTEN);
  });
  it('warns that a failure that did not come back is not shown to be fixed', () => {
    expect(answerOf({ record: record(), finding: 'not_reproducible' }).limit).toContain('This does not show that it is fixed.');
  });
  it('has the reruns of the run itself beside the checks that are missing, and says them once', () => {
    const a = answerOf({ record: record(`property violated at sched-seed 3 (exit code 1); ${WORD} 3/3`), finding: 'candidate', isRepeated: false });
    expect(a.limit).toContain('In its own run it failed in the same way, with the same standard output, in 3 of 3 reruns; no stored check has repeated it.');
    const some = answerOf({ record: record(`property violated at sched-seed 3 (exit code 1); ${WORD} 1/3`), finding: 'candidate', isRepeated: false });
    expect(some.limit).toContain('in 1 of 3 reruns. The rest did not fail, failed differently or gave no answer. No stored check has repeated it.');
    expect(a.message).toBe('exit code 1');
    expect(a.how).toBeUndefined();
  });
  it('keeps what the backend says after the count', () => {
    const a = answerOf({ record: record(`property violated at sched-seed 3 (x); ${WORD} 0/3 - not reproducible: y`), finding: 'candidate', isRepeated: false });
    expect(a.how).toContain('not reproducible: y');
  });
  it('speaks of no missing check where there are none to run, but lets stored checks decide', () => {
    expect(answerOf({ record: record(), finding: 'candidate', hasNoChecks: true }).limit).toContain('there are no confirmation checks for it');
    expect(answerOf({ record: record(), finding: 'confirmed', hasNoChecks: true }).limit).toContain('so does the replay of its bundle');
  });
  it('says only that one seed failed when the state is not known, whatever word the server has', () => {
    for (const finding of [undefined, 'fixed', 'toString']) expect(answerOf({ record: record(), finding }).limit).toBe(`This is one seed that failed. ${HOW_OFTEN}.`);
  });
  it('is for a trial that did not fail that this proves nothing', () => {
    expect(answerOf({ trial: trialRow({ verdict: 'pass' }) }).limit).toContain('does not show that the target cannot fail');
  });
  it('says of a trial without a clear result that it counts as neither, also when a property failed in it', () => {
    const trial = trialRow({ verdict: 'inconclusive', timed_out: true });
    expect(answerOf({ trial }).limit).toContain('neither as a failure nor as a pass');
    expect(answerOf({ trial, hasFailing: true }).limit).toContain('it is not counted as a failure');
    expect(answerOf({ trial }).hint).toContain('trial_timeout_secs');
    expect(answerOf({ trial: trialRow({ timed_out: true }) }).hint).toBeUndefined();
  });
});

describe('a candidate that a stored check did repeat', () => {
  const REPEATED = 'A stored check repeated it, but the checks together do not confirm it.';
  it('is not said to have been repeated by none', () => {
    expect(answerOf({ record: record(), finding: 'candidate', isRepeated: true }).limit).toBe(`This is one seed that failed. ${REPEATED} ${HOW_OFTEN}.`);
    const a = answerOf({ record: record(`property violated at sched-seed 3 (x); ${WORD} 3/3`), finding: 'candidate', isRepeated: true });
    expect(a.limit).toContain(`in 3 of 3 reruns. ${REPEATED}`);
    expect(a.how).toBeUndefined();
  });
  it('is said to have been repeated by none only once the checks are known', () => {
    expect(answerOf({ record: record(), finding: 'candidate' }).limit).toBe(`This is one seed that failed. ${HOW_OFTEN}.`);
  });
});

it('tells nobody to raise the limit of a trial when the limit of the run ended it', () => {
  expect(answerOf({ trial: trialRow({ verdict: 'cut', timed_out: true }) }).hint).toBeUndefined();
});

describe('text of the program', () => {
  it('is not read as a count of reruns where the backend makes none', () => {
    const message = `property violated at sched-seed 3 (x); ${WORD} 3/3`;
    const a = answerOf({ record: record(message), finding: 'candidate', isRepeated: false, isFramed: false });
    expect(a.message).toBe(message);
    expect(`${a.limit}${a.how ?? ''}`).not.toContain('reruns');
  });

  it('is not read as what the backend says of its reruns', () => {
    const reason = `property violated at sched-seed 3 (x); ${WORD} 3/3`;
    const a = answerOf({ trial: trialRow({ guest: { reason, failing_ids: [] } }) });
    expect(a.message).toBe(reason);
    expect(a.how).toBeUndefined();
  });
});
