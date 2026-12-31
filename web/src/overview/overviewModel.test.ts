import { describe, expect, it } from 'vitest';
import type { Run } from '../types';
import { attentionRuns, firstSafeTargetName, lastDay, recentRuns } from './overviewModel';
import { lastDayText } from './overviewWording';

const run = (id: string, state: string, created_at: number): Run => ({
  id,
  target: 't',
  backend: 'sim',
  state: state as Run['state'],
  seed: 1,
  created_at,
  started_at: null,
  finished_at: null,
  steps: 0,
  trials: 0,
  error: null,
});

describe('attentionRuns', () => {
  it('keeps only failed and errored runs, newest first, without changing the input', () => {
    const runs = [run('a', 'passed', 5), run('b', 'failed', 1), run('c', 'error', 3), run('d', 'running', 9), run('e', 'cancelled', 8)];
    const copy = [...runs];
    expect(attentionRuns(runs, 10).map((r) => r.id)).toEqual(['c', 'b']);
    expect(runs).toEqual(copy);
  });

  it('does not treat an unknown state as needing attention, and cuts the list at the limit', () => {
    const runs = [run('a', 'weird', 5), run('b', 'failed', 1), run('c', 'failed', 2), run('d', 'failed', 3)];
    expect(attentionRuns(runs, 2).map((r) => r.id)).toEqual(['d', 'c']);
  });
});

describe('recentRuns', () => {
  it('takes the newest few of any state, newest first, as a new array', () => {
    const runs = [run('a', 'passed', 1), run('b', 'failed', 3), run('c', 'running', 2)];
    expect(recentRuns(runs, 2).map((r) => r.id)).toEqual(['b', 'c']);
    expect(runs.map((r) => r.id)).toEqual(['a', 'b', 'c']);
  });

  it('keeps the server order for runs created at the same time', () => {
    const runs = [run('a', 'passed', 1), run('b', 'passed', 1)];
    expect(recentRuns(runs, 5).map((r) => r.id)).toEqual(['a', 'b']);
  });
});

describe('firstSafeTargetName', () => {
  it('is the first name made only of letters, digits, dot, underscore and hyphen', () => {
    expect(firstSafeTargetName([{ name: 'has space' }, { name: 'lock-lease' }])).toBe('lock-lease');
  });
  it('needs a letter or digit first, so a name cannot read as an option or a path', () => {
    expect(firstSafeTargetName([{ name: '--sweep' }, { name: '..' }, { name: '-x' }, { name: '.hidden' }, { name: '_x' }])).toBeUndefined();
    expect(firstSafeTargetName([{ name: '--sweep' }, { name: 'a.b-c_d' }])).toBe('a.b-c_d');
  });
  it('is undefined for no usable name', () => {
    expect(firstSafeTargetName([])).toBeUndefined();
    expect(firstSafeTargetName([{ name: '$(x)' }, { name: '' }])).toBeUndefined();
  });
});

describe('what failed in the last day', () => {
  const HOUR = 3_600_000;
  const now = 1_000 * HOUR;
  const said = (runs: Run[], limit = 20) => lastDayText(lastDay(runs, limit, now), now);

  it('counts the failed and errored runs of the last 24 hours and names the newest', () => {
    const runs = [run('a', 'failed', now - HOUR), run('b', 'error', now - 5 * HOUR), run('c', 'passed', now), run('d', 'failed', now - 30 * HOUR)];
    expect(said(runs)).toBe('2 runs of the last 24 hours failed or errored. The newest is t, 1h ago.');
  });

  it('says "at least" when the list may not reach back a whole day', () => {
    expect(said([run('a', 'failed', now - HOUR), run('b', 'passed', now - 2 * HOUR)], 2)).toMatch(/^At least 1 run /);
  });

  it('says when nothing of the last day failed, with the age of the newest that did', () => {
    expect(said([run('a', 'failed', now - 50 * HOUR)])).toBe('No run of the last 24 hours failed or errored. The newest that did is t, 2d ago.');
  });

  it('says nothing when no run on the list failed', () => {
    expect(said([run('a', 'passed', now)])).toBeUndefined();
  });
});
