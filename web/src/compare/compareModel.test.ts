import { describe, expect, it } from 'vitest';
import { row } from '../explorer/fixtures';
import { failingRow, seedRow } from '../seeds/fixtures';
import { inputsDiffer } from './compareWording';
import type { TrialRow } from '../trial/types';
import type { Run } from '../types';
import { budgetOf, countResults, exactSeed, inputsOf, pairProperties, pairSeeds, seedResult, type Side } from './compareModel';

const side = <T,>(rows: readonly T[], complete = true): Side<T> => ({ rows, complete });
const run = (over: Partial<Run> = {}): Run => ({
  id: 'run_a', target: 't', backend: 'sim', state: 'passed', seed: 1, created_at: 1, started_at: 1, finished_at: 2, steps: 1, trials: 1, error: null, ...over,
});
/** The one pair a comparison of two trials of seed 5 gives. */
const pairOf = (a: Partial<TrialRow>, b: Partial<TrialRow>) => {
  const pairs = pairSeeds(side([seedRow({ seed: '5', ...a })]), side([seedRow({ seed: '5', ...b })]));
  expect(pairs).toHaveLength(1);
  return { match: pairs[0].match, why: pairs[0].why };
};
const failed = (over: Partial<TrialRow> = {}): Partial<TrialRow> => ({ ...failingRow(), seed: '5', ...over });
const unnamed = (reason: string): Partial<TrialRow> => failed({ failing_count: 0, failing_idx: [], guest: { reason, failing_ids: [] } });

describe('seedResult', () => {
  it('reads a failure, a trial that did not fail, and a trial with no clear result', () => {
    expect(seedResult(failingRow())).toBe('failed');
    expect(seedResult(seedRow())).toBe('did_not_fail');
    for (const verdict of ['inconclusive', 'cut', 'unusable', 'infra'] as const) {
      expect(seedResult(seedRow({ verdict, class: 'inconclusive' })), verdict).toBe('no_result');
    }
  });

  it('reads a simulation trial, which is never rated, as one that did not fail', () => {
    expect(seedResult(seedRow({ class: 'excluded', rated: false }))).toBe('did_not_fail');
  });

  it('does not take a pass at its word when events were lost or no report came', () => {
    expect(seedResult(seedRow({ class: 'excluded', degraded: true }))).toBe('no_result');
    expect(seedResult(seedRow({ class: 'excluded', report_missing: true }))).toBe('no_result');
  });

  it('claims nothing for a verdict this page does not know', () => {
    expect(seedResult(seedRow({ verdict: 'new' as TrialRow['verdict'] }))).toBe('no_result');
  });
});

describe('pairSeeds', () => {
  it('says same when neither failed, or both failed the same properties in any order', () => {
    expect(pairOf({}, {}).match).toBe('same');
    const two = (ids: string[]) => failed({ failing_count: 2, guest: { reason: '', failing_ids: ids } });
    expect(pairOf(two(['p', 'q']), two(['q', 'p'])).match).toBe('same');
  });

  it('says different when one failed and one did not, or when the failed properties differ', () => {
    expect(pairOf(failed(), {}).match).toBe('different');
    expect(pairOf(failed(), failed({ guest: { reason: '', failing_ids: ['other'] } })).match).toBe('different');
    expect(pairOf(failed(), failed({ failing_count: 2, guest: { reason: '', failing_ids: ['wal.no-lost-commit', 'q'] } })).match).toBe('different');
  });

  it('compares the properties by id and never by index, which belongs to one run', () => {
    expect(pairOf(failed({ failing_idx: [0] }), failed({ failing_idx: [9] })).match).toBe('same');
  });

  it('cannot tell when either trial gave no clear result, even if both gave the same non-result', () => {
    const cut: Partial<TrialRow> = { verdict: 'cut', class: 'inconclusive' };
    expect(pairOf(failed(), cut)).toEqual({ match: 'cannot_tell', why: 'no_result' });
    expect(pairOf(cut, cut)).toEqual({ match: 'cannot_tell', why: 'no_result' });
  });

  it('cannot tell when both failed without naming a property and their text differs', () => {
    expect(pairOf(unnamed('after 22 steps'), unnamed('after 22 steps')).match).toBe('same');
    expect(pairOf(unnamed('after 22 steps'), unnamed('after 30 steps'))).toEqual({ match: 'cannot_tell', why: 'unnamed' });
  });

  it('cannot tell when the list of failed properties is cut short, unreadable or was not stored', () => {
    const many = failed({ failing_count: 9, guest: { reason: '', failing_ids: ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h'] } });
    expect(pairOf(many, many)).toEqual({ match: 'cannot_tell', why: 'names_unknown' });
    expect(pairOf(failed({ digest_unreadable: true }), failed())).toEqual({ match: 'cannot_tell', why: 'names_unknown' });
    expect(pairOf({ ...unnamed('x'), digest_capped: true }, unnamed('x'))).toEqual({ match: 'cannot_tell', why: 'names_unknown' });
    for (const other of [unnamed('x'), failed()]) {
      expect(pairOf({ ...unnamed('x'), refused: true }, other)).toEqual({ match: 'cannot_tell', why: 'names_unknown' });
    }
  });

  it('still says different when only one failed, whatever is known about its properties', () => {
    expect(pairOf(failed({ digest_unreadable: true }), {}).match).toBe('different');
  });

  it('lists a seed only one run has, and orders seeds as numbers beyond 2^53', () => {
    const pairs = pairSeeds(side([seedRow({ seed: '18446744073709551615' }), seedRow({ seed: '9' })]), side([seedRow({ seed: '10' }), seedRow({ seed: '18446744073709551614' })]));
    expect(pairs.map((p) => [p.seed, p.match])).toEqual([
      ['9', 'only_a'],
      ['10', 'only_b'],
      ['18446744073709551614', 'only_b'],
      ['18446744073709551615', 'only_a'],
    ]);
  });

  it('does not say "only in one" when the other run was not read to its end', () => {
    const [p] = pairSeeds(side([seedRow({ seed: '9' })]), side<TrialRow>([], false));
    expect([p.match, p.why]).toEqual(['cannot_tell', 'not_read']);
  });

  it('cannot tell when one run holds two trials of a seed', () => {
    const [p] = pairSeeds(side([seedRow({ seed: '9', seq: 1 }), seedRow({ seed: '9', seq: 2 })]), side([seedRow({ seed: '9' })]));
    expect([p.match, p.why]).toEqual(['cannot_tell', 'repeated']);
  });
});

describe('countResults', () => {
  it('counts the stored trials by result, and every trial once', () => {
    expect(countResults([failingRow(), seedRow(), seedRow(), seedRow({ verdict: 'cut' })])).toEqual({ failed: 1, did_not_fail: 2, no_result: 1 });
  });
});

describe('pairProperties', () => {
  const named = (id: string, over = {}) => row({ guest: { id, msg: '', loc: null }, ...over });
  const match = (a: ReturnType<typeof row>[], b: ReturnType<typeof row>[]) => pairProperties(side(a), side(b)).map((p) => [p.id, p.match]);

  it('matches by id and compares the status only', () => {
    expect(match([named('p', { idx: 0 }), named('q', { status: 'pass' })], [named('q', { status: 'violation' }), named('p', { idx: 7 })])).toEqual([
      ['p', 'same'],
      ['q', 'different'],
    ]);
  });

  it('cannot tell when a status is unrated, or the property is declared in two ways', () => {
    expect(match([named('p', { status: 'unrated' })], [named('p', { status: 'unrated' })])).toEqual([['p', 'cannot_tell']]);
    expect(match([named('p', { kind: 'always' })], [named('p', { kind: 'sometimes' })])).toEqual([['p', 'cannot_tell']]);
    expect(match([named('p', { must_hit: true })], [named('p')])).toEqual([['p', 'cannot_tell']]);
  });

  it('lists a property only one run has, unless the other was not read to its end', () => {
    expect(match([named('p')], [])).toEqual([['p', 'only_a']]);
    expect(match([], [named('p')])).toEqual([['p', 'only_b']]);
    expect(pairProperties(side([named('p')]), side<ReturnType<typeof row>>([], false))[0].match).toBe('cannot_tell');
  });
});

describe('inputsOf', () => {
  it('names what is known to differ', () => {
    expect(inputsOf(run(), run({ backend: 'hermit' }))).toEqual({ kind: 'differ', what: ['backend'] });
    expect(inputsOf(run(), run({ config_json: '{"seed":1,"without_faults":true}' }))).toEqual({ kind: 'differ', what: ['faults'] });
    expect(inputsOf(run(), run({ target: 'u', backend: 'hermit' }))).toEqual({ kind: 'differ', what: ['target', 'backend'] });
  });

  it('says so in one sentence', () => {
    expect(inputsDiffer(['faults'])).toBe('The inputs differ: one of the runs left out the faults between its services.');
    expect(inputsDiffer(['target', 'faults'])).toBe('The inputs differ: the two runs have a different target, and one of the runs left out the faults between its services.');
  });

  it('never says the inputs are equal: a matching target and backend leaves them unknown', () => {
    expect(inputsOf(run(), run())).toEqual({ kind: 'unknown' });
  });
});

describe('what a run was asked for', () => {
  const config_json = '{"target":"t","seed":18446744073709551615,"budget":{"max_steps":5000,"max_trials":60,"wall_secs":30},"mode":"sweep"}';
  it('reads the budget and the exact seed', () => {
    expect(budgetOf(run({ config_json }))).toEqual({ max_steps: 5000, max_trials: 60, wall_secs: 30 });
    expect(exactSeed(run({ config_json, seed: 18446744073709552000 }))).toBe('18446744073709551615');
  });
  it('gives nothing rather than a guess when it cannot be read', () => {
    for (const bad of [undefined, '', '{', '[]', 'null', '{"budget":null}', '{"budget":{"max_steps":"x"}}']) expect(budgetOf(run({ config_json: bad })), String(bad)).toBeUndefined();
    expect(exactSeed(run({ seed: 7 }))).toBe('7');
    expect(exactSeed(run({ seed: 18446744073709552000 }))).toBeUndefined();
  });
});
