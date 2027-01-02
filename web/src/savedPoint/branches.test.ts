import { describe, expect, it } from 'vitest';
import { buildStartBranch, byPoint, byTrial, isRunPoints, type BranchFormInput } from './branches';
import { branch, points } from './branchFixtures';
import { branchResult, placeOf, seedRange } from './branchWording';

const input: BranchFormInput = { trial: '7', by: 'line', text: 'job done', occurrence: '2', count: '', seeds: '10', firstSeed: '', seconds: '' };

describe('buildStartBranch', () => {
  it('sends the moment as a line or as a count', () => {
    expect(buildStartBranch(input)).toEqual({ ok: true, body: { trial: 7, at: { after_line: { text: 'job done', occurrence: 2 } }, seeds: 10 } });
    const count = buildStartBranch({ ...input, by: 'count', count: '2,500,000,000', text: '' });
    expect(count).toEqual({ ok: true, body: { trial: 7, at: { branches: 2_500_000_000 }, seeds: 10 } });
  });

  it('names every field that is wrong, and only those that are shown', () => {
    const line = buildStartBranch({ trial: '-1', by: 'line', text: ' ', occurrence: '0', count: 'x', seeds: '1001', firstSeed: '', seconds: '' });
    expect(line.ok).toBe(false);
    if (!line.ok) expect(Object.keys(line.errors).sort()).toEqual(['occurrence', 'seeds', 'text', 'trial']);
    const count = buildStartBranch({ ...input, by: 'count', count: '0', text: '', occurrence: '' });
    if (!count.ok) expect(Object.keys(count.errors)).toEqual(['count']);
    expect(count.ok).toBe(false);
  });

  it('refuses a number that JSON cannot carry exactly', () => {
    expect(buildStartBranch({ ...input, by: 'count', count: '9007199254740993' }).ok).toBe(false);
  });
});

describe('the server answer', () => {
  it('is checked before it is drawn', () => {
    expect(isRunPoints(points([branch()]))).toBe(true);
    expect(isRunPoints({ ...points([]), branches: [{ run_id: 'x' }] })).toBe(false);
    expect(isRunPoints({ ...points([]), branch_of: undefined })).toBe(false);
    expect(isRunPoints([])).toBe(false);
  });
});

describe('byPoint', () => {
  it('puts the branches from one point together and keeps one that found no point apart', () => {
    const at = (run_id: string, point: string | null, checked = true) => branch({ run_id, point, checked });
    const groups = byPoint([at('d', 'p'), at('c', 'q'), at('b', 'p'), at('a', 'p', false), at('z', null)]);
    expect(groups.map((g) => g.branches.map((b) => b.run_id))).toEqual([['d', 'b'], ['c'], ['a'], ['z']]);
  });
});

describe('byTrial', () => {
  it('puts the points of one trial together, the newest first', () => {
    const points = byPoint([branch({ run_id: 'a', point: 'p', trial: 7 }), branch({ run_id: 'b', point: 'q', trial: 2 }), branch({ run_id: 'c', point: 'r', trial: 7 })]);
    expect(byTrial(points).map((t) => t.points.map((p) => p.key))).toEqual([['p', 'r'], ['q']]);
  });
});

describe('the words', () => {
  it('give the seeds of a branch exactly', () => {
    expect(seedRange(branch({ first_seed: '18446744073709551600', seeds: 10 }))).toBe('(seeds 18446744073709551600 to 18446744073709551609)');
    expect(seedRange(branch({ seeds: 1 }))).toBe('(seed 500)');
  });

  it('say what came of a branch and never call it passed', () => {
    expect(branchResult(branch())).toBe('10 other seeds from here: no failure seen');
    expect(branchResult(branch({ violations: 2 }))).toBe('10 other seeds from here: 2 failed');
    expect(branchResult(branch({ state: 'running', checked: null }))).toBe('running');
    expect(branchResult(branch({ state: 'error', checked: false, trials: 0, violations: null }))).toBe('Not repeated and checked: no result from this point');
    expect(branchResult(branch({ state: 'cancelled', checked: null, trials: 3, violations: null }))).toBe('cancelled');
    expect(branchResult(branch({ state: 'passed', checked: null, trials: 3, violations: null }))).toBe('Not repeated and checked: no result from this point');
  });

  it('give the exact place once it is known', () => {
    const at = { after_line: { text: 'x', occurrence: 3 } };
    expect(placeOf(at, null)).toBe('match 3');
    expect(placeOf({ after_line: { text: 'x', occurrence: 1 } }, null)).toBeUndefined();
    expect(placeOf(at, 5000)).toBe('5,000 processor branches after the save');
  });
});
