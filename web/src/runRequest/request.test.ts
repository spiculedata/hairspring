import { describe, expect, it } from 'vitest';
import type { Budget, Run } from '../types';
import { baseBudget, filledIn, NOW_CHOSEN, otherBackend, tooLong, tooManyTrials, withBase, type Asked } from './filledIn';
import { readRequest, seedsText } from './request';

const own: Budget = { max_steps: 1000, max_trials: 200, wall_secs: 60 };
const run = (config: unknown, over: Partial<Run> = {}): Run =>
  ({ id: 'run_1', target: 'shop', backend: 'sim', state: 'passed', seed: 7, config_json: typeof config === 'string' ? config : JSON.stringify(config), ...over }) as Run;
const stored = (over: Record<string, unknown> = {}) => ({ target: 'shop', seed: 7, budget: own, mode: 'sweep', ...over });

describe('readRequest', () => {
  it('reads what the server stored', () => {
    expect(readRequest(run(stored({ range_named: true })))).toEqual({ kind: 'sweep', seed: '7', budget: own, isRangeNamed: true, faults: undefined, faultsKey: '', from: undefined });
    expect(readRequest(run(stored({ mode: undefined })))?.kind).toBe('search');
    expect(readRequest(run(stored({ mode: 'search', without_faults: true })))?.kind).toBe('without-faults');
  });

  it('reads a seed above 2^53 in full', () => {
    const text = '{"target":"shop","seed":18446744073709551615,"budget":null,"mode":"sweep"}';
    expect(readRequest(run(text, { seed: 18446744073709552000 }))).toMatchObject({ seed: '18446744073709551615', budget: undefined });
  });

  it('reads the moment a branch began from: the last step is the new one', () => {
    const at = (text: string) => ({ after_line: { text, occurrence: 2 } });
    const branch = { run_id: 'run_0', trial: 3, run_seed: '1', input_id: 'a', save_count: 1, steps: [{ seed: '1', at: { branches: 5 } }, { seed: '9', at: at('ready') }] };
    expect(readRequest(run(stored({ branch })))).toMatchObject({ kind: 'from-a-moment', from: { runId: 'run_0', trial: 3, at: at('ready') } });
    expect(readRequest(run(stored({ branch: { run_id: 5 } })))).toMatchObject({ kind: 'from-a-moment', from: undefined });
  });

  it('is undefined for a run stored without one', () => {
    for (const config of ['{}', '', '{', 'null', '[]', '{"mode":"sweep"}']) expect(readRequest(run(config)), config).toBeUndefined();
  });
});

describe('seedsText', () => {
  const text = (kind: 'search' | 'sweep' | 'without-faults', seed: string, trials: number) =>
    seedsText({ kind, seed, budget: { ...own, max_trials: trials }, isRangeNamed: false, faults: undefined, faultsKey: '', from: undefined });
  it('names the range of a sweep exactly and the first seed of a search', () => {
    expect(text('sweep', '18446744073709551600', 10)).toBe('18446744073709551600 to 18446744073709551609');
    expect(text('sweep', '7', 1)).toBe('7 only');
    expect(text('search', '7', 200)).toBe('from 7 on');
    expect(text('search', '7', 1)).toBe('7 only');
    expect(text('without-faults', '7', 1)).toBe('7 only');
  });
});

describe('what the start form is filled in with', () => {
  const fill = (config: Record<string, unknown>, budget: Budget | undefined = own, over = {}) => {
    const r = run(stored(config), over);
    const request = readRequest(r);
    if (request === undefined) throw new Error('no request');
    return filledIn({ run: r, request, target: { name: 'shop', kind: 'sim', description: '', budget } });
  };

  it('leaves the limits empty when the run had the target’s own, so that the new run is judged the same way', () => {
    expect(fill({})).toEqual({ asked: { target: 'shop', mode: 'sweep', seedText: '7', trialsText: '', secondsText: '', budget: own }, notes: [] });
  });

  it('fills them in when they were chosen, or are no longer the target’s own', () => {
    expect(fill({ range_named: true }).asked).toMatchObject({ trialsText: '200', secondsText: '60' });
    expect(fill({ budget: { ...own, wall_secs: 90 } }).asked).toMatchObject({ trialsText: '200', secondsText: '90' });
    expect(fill({ mode: 'search', budget: { ...own, max_steps: 5 } }).asked).toMatchObject({ mode: 'search', trialsText: '', secondsText: '60' });
  });

  it('holds the target to the limits of the server before it compares: a run is stored with those', () => {
    const wide: Budget = { max_steps: 90_000_000, max_trials: 20_000, wall_secs: 3600 };
    const capped: Budget = { max_steps: 50_000_000, max_trials: 10_000, wall_secs: 600 };
    const again = fill({ budget: capped }, wide);
    expect(again).toMatchObject({ asked: { trialsText: '', secondsText: '' }, notes: [] });
    const built = { ok: true as const, body: { target: 'shop', seed: 7, mode: 'sweep' as const } };
    expect(withBase(built, wide, baseBudget(wide, again.asked, 'shop', 'sweep')), 'no limit is sent, so none counts as chosen').toBe(built);
    expect(fill({ budget: wide }, wide), 'a run of the command line, which allows more').toMatchObject({ asked: { trialsText: '', secondsText: '' }, notes: [tooManyTrials(20_000), tooLong(3600, 600)] });
  });

  it('says that a number of trials nobody chose now counts as chosen', () => {
    expect(fill({ budget: { ...own, wall_secs: 90 } }).notes).toEqual([NOW_CHOSEN]);
    expect(fill({ budget: { ...own, wall_secs: 90 }, range_named: true }).notes).toEqual([]);
    expect(fill({ budget: { ...own, wall_secs: 90 }, mode: 'search' }).notes, 'a search is not judged by it').toEqual([]);
  });

  it('says that a seed means something else on another backend', () => {
    const r = run(stored());
    const request = readRequest(r);
    if (request === undefined) throw new Error('no request');
    const target = { name: 'shop', kind: 'sim', description: '', budget: own, backend: 'hermit' };
    expect(filledIn({ run: r, request, target }).notes).toEqual([otherBackend('sim', 'hermit')]);
  });

  it('says what it could not take over', () => {
    const long = fill({ range_named: true, budget: { max_steps: 5, max_trials: 20_000, wall_secs: 86_400 } });
    expect(long.asked).toMatchObject({ trialsText: '10000', secondsText: '600' });
    expect(long.notes).toEqual([
      'The run had 20,000 trials. A run started here has 10,000 at most.',
      'The run had a time limit of 86,400 seconds. This form takes 600 at most.',
    ]);
    const big = fill({}, own, { seed: 18446744073709552000, config_json: '{"target":"shop","seed":18446744073709551615,"mode":"sweep"}' });
    expect(big.asked.seedText).toBe('');
    expect(big.notes).toEqual([
      'The run’s seed, 18446744073709551615, is too large for this form, so the seed is left empty. Use the command line to run it again.',
      'The run was stored without its limits, so the target’s own are used.',
    ]);
  });

  it('goes by the time limit of this server', () => {
    const r = run(stored({ range_named: true, budget: { ...own, wall_secs: 7200 } }));
    const request = readRequest(r);
    if (request === undefined) throw new Error('no request');
    const target = { name: 'shop', kind: 'sim', description: '', budget: own };
    expect(filledIn({ run: r, request, target, maxSeconds: 7200 })).toMatchObject({ asked: { secondsText: '7200' }, notes: [] });
    expect(filledIn({ run: r, request, target, maxSeconds: 3600 })).toMatchObject({ asked: { secondsText: '3600' }, notes: [tooLong(7200, 3600)] });
  });

  it('says when the run had other faults than the target has now', () => {
    const other = 'The run had other faults than this target has now. They cannot be chosen here: the new run gets the target’s own.';
    const faults = { level: 'low', kinds: ['cut'], window_ms: 5000 };
    const r = run(stored({ faults }));
    const request = readRequest(r);
    if (request === undefined) throw new Error('no request');
    const target = (level: string | undefined, window_ms = 5000) => ({
      name: 'shop', kind: 'compose', description: '', budget: own,
      dhyve: { memory_mib: 1, branch_limit: 1, checkpoint_at: 'ready' as const, ...(level === undefined ? {} : { faults: { window_ms, kinds: ['cut'], level } }) },
    });
    expect(filledIn({ run: r, request, target: target('low') }).notes).toEqual([]);
    expect(filledIn({ run: r, request, target: target('high') }).notes).toEqual([other]);
    expect(filledIn({ run: r, request, target: target('low', 9000) }).notes, 'faults for a longer time').toEqual([other]);
    expect(filledIn({ run: r, request, target: target(undefined) }).notes).toEqual([other]);
  });
});

describe('the budget behind the fields of the form', () => {
  const asked: Asked = { target: 'shop', mode: 'search', seedText: '', trialsText: '', secondsText: '', budget: { max_steps: 5, max_trials: 30, wall_secs: 90 } };
  it('keeps what the form has no field for, and nothing for another target', () => {
    expect(baseBudget(own, asked, 'shop', 'search')).toEqual({ max_steps: 5, max_trials: 30, wall_secs: 60 });
    expect(baseBudget(own, asked, 'shop', 'sweep')).toEqual({ max_steps: 5, max_trials: 200, wall_secs: 60 });
    expect(baseBudget(own, asked, 'other', 'search')).toBe(own);
    expect(baseBudget(own, undefined, 'shop', 'search')).toBe(own);
    expect(baseBudget(undefined, asked, 'shop', 'search')).toBeUndefined();
  });

  it('holds the target’s own time to the limit of this server', () => {
    const wide: Budget = { ...own, wall_secs: 9000 };
    expect(baseBudget(wide, asked, 'shop', 'sweep')?.wall_secs).toBe(600);
    expect(baseBudget(wide, asked, 'shop', 'sweep', 7200)?.wall_secs).toBe(7200);
  });
  it('is sent when it is not the target’s own under the limit of this server', () => {
    const built = { ok: true as const, body: { target: 'shop', mode: 'sweep' as const } };
    const [hour, twoHours]: Budget[] = [{ ...own, wall_secs: 3600 }, { ...own, wall_secs: 7200 }];
    expect(withBase(built, hour, twoHours), 'both are 600 on a server with that limit').toBe(built);
    expect(withBase(built, hour, twoHours, 7200)).toMatchObject({ body: { budget: twoHours } });
  });
});
