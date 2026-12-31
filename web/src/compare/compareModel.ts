import type { TrialRow } from '../trial/types';
import type { Budget, PropertyRow, Run } from '../types';

/** What one trial says about its seed, as far as two trials can be compared. */
export type SeedResult = 'failed' | 'did_not_fail' | 'no_result';
export type Match = 'same' | 'different' | 'cannot_tell' | 'only_a' | 'only_b';
export type Why = 'no_result' | 'unnamed' | 'names_unknown' | 'not_read' | 'repeated';

/** What was read of one run. `complete` is false when reading stopped before the end, so a missing row means nothing. */
export interface Side<T> {
  readonly rows: readonly T[];
  readonly complete: boolean;
}

export interface SeedPair {
  readonly seed: string;
  readonly a?: TrialRow;
  readonly b?: TrialRow;
  readonly match: Match;
  /** Why the page cannot tell; set only with `cannot_tell`. */
  readonly why?: Why;
}

export interface PropertyPair {
  readonly id: string;
  readonly a?: PropertyRow;
  readonly b?: PropertyRow;
  readonly match: Match;
}

export type Inputs = { readonly kind: 'differ'; readonly what: ReadonlyArray<'target' | 'backend'> } | { readonly kind: 'unknown' };
export type ResultCounts = Readonly<Record<SeedResult, number>>;

/**
 * A trial that was judged a pass did not fail, whether or not it counts towards a rate (a simulation trial never does).
 * A pass whose events were lost or never came is no evidence either way.
 */
export function seedResult(t: TrialRow): SeedResult {
  if (t.verdict === 'violation') return 'failed';
  return t.verdict === 'pass' && !t.degraded && !t.report_missing ? 'did_not_fail' : 'no_result';
}

export function countResults(rows: readonly TrialRow[]): ResultCounts {
  const count = (r: SeedResult): number => rows.filter((t) => seedResult(t) === r).length;
  return { failed: count('failed'), did_not_fail: count('did_not_fail'), no_result: count('no_result') };
}

type Verdict = Pick<SeedPair, 'match' | 'why'>;
const SAME: Verdict = { match: 'same' };
const DIFFERENT: Verdict = { match: 'different' };
const cannotTell = (why: Why): Verdict => ({ match: 'cannot_tell', why });

/** Whether the server has the trial's properties, so that their count is a fact and not just what was kept. */
const countKnown = (t: TrialRow): boolean => !t.digest_unreadable && t.digest_capped !== true && t.refused !== true;

/** Whether every failed property of the trial is named. The server names the first few and counts them all. */
const namesKnown = (t: TrialRow): boolean =>
  countKnown(t) && t.guest.failing_ids.length === t.failing_count;

/** Two failed trials. Ids are compared and not indexes, because an index belongs to one run's own list. */
function compareFailures(a: TrialRow, b: TrialRow): Verdict {
  const countsKnown = [a, b].every(countKnown);
  if (countsKnown && a.failing_count !== b.failing_count) return DIFFERENT;
  if (!namesKnown(a) || !namesKnown(b)) return cannotTell('names_unknown');
  if (a.failing_count === 0) return a.guest.reason === b.guest.reason ? SAME : cannotTell('unnamed');
  const ids = new Set(a.guest.failing_ids);
  return b.guest.failing_ids.every((id) => ids.has(id)) ? SAME : DIFFERENT;
}

function compareTrials(a: TrialRow, b: TrialRow): Verdict {
  const [ra, rb] = [seedResult(a), seedResult(b)];
  if (ra === 'no_result' || rb === 'no_result') return cannotTell('no_result');
  if (ra !== rb) return DIFFERENT;
  return ra === 'failed' ? compareFailures(a, b) : SAME;
}

function groupBy<T>(rows: readonly T[], key: (row: T) => string): Map<string, T[]> {
  const out = new Map<string, T[]>();
  for (const row of rows) {
    const held = out.get(key(row));
    if (held) held.push(row);
    else out.set(key(row), [row]);
  }
  return out;
}

/** Decimal strings in number order; a seed can exceed 2^53. */
const bySeed = (x: SeedPair, y: SeedPair): number => x.seed.length - y.seed.length || (x.seed < y.seed ? -1 : 1);

export function pairSeeds(a: Side<TrialRow>, b: Side<TrialRow>): SeedPair[] {
  const [inA, inB] = [groupBy(a.rows, (t) => t.seed), groupBy(b.rows, (t) => t.seed)];
  const pair = (seed: string): SeedPair => {
    const [as, bs] = [inA.get(seed) ?? [], inB.get(seed) ?? []];
    const held = { seed, a: as[0], b: bs[0] };
    if (as.length > 1 || bs.length > 1) return { ...held, ...cannotTell('repeated') };
    if (!held.a) return { ...held, ...(a.complete ? { match: 'only_b' } : cannotTell('not_read')) };
    if (!held.b) return { ...held, ...(b.complete ? { match: 'only_a' } : cannotTell('not_read')) };
    return { ...held, ...compareTrials(held.a, held.b) };
  };
  return [...new Set([...inA.keys(), ...inB.keys()])].map(pair).sort(bySeed);
}

function compareProperties(a: PropertyRow, b: PropertyRow): Match {
  if (a.kind !== b.kind || a.must_hit !== b.must_hit) return 'cannot_tell';
  if (a.status === 'unrated' || b.status === 'unrated') return 'cannot_tell';
  return a.status === b.status ? 'same' : 'different';
}

export function pairProperties(a: Side<PropertyRow>, b: Side<PropertyRow>): PropertyPair[] {
  const [inA, inB] = [new Map(a.rows.map((p) => [p.guest.id, p])), new Map(b.rows.map((p) => [p.guest.id, p]))];
  const pair = (id: string): PropertyPair => {
    const held = { id, a: inA.get(id), b: inB.get(id) };
    if (!held.a) return { ...held, match: a.complete ? 'only_b' : 'cannot_tell' };
    if (!held.b) return { ...held, match: b.complete ? 'only_a' : 'cannot_tell' };
    return { ...held, match: compareProperties(held.a, held.b) };
  };
  return [...new Set([...inA.keys(), ...inB.keys()])].map(pair).sort((x, y) => (x.id < y.id ? -1 : 1));
}

/**
 * What is known about the inputs of two runs. There is no "equal": the server sends the target's name and the backend,
 * and neither says whether the program, its settings or the machine were the same.
 */
export function inputsOf(a: Run, b: Run): Inputs {
  const what = (['target', 'backend'] as const).filter((k) => a[k] !== b[k]);
  return what.length > 0 ? { kind: 'differ', what } : { kind: 'unknown' };
}

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);

/** The budget the run was held to, or undefined when the server did not send one this page can read. */
export function budgetOf(run: Run): Budget | undefined {
  let config: unknown;
  try {
    config = JSON.parse(run.config_json ?? '');
  } catch {
    return undefined;
  }
  const b = isObject(config) ? config.budget : undefined;
  if (!isObject(b)) return undefined;
  const { max_steps, max_trials, wall_secs } = b;
  if (typeof max_steps !== 'number' || typeof max_trials !== 'number' || typeof wall_secs !== 'number') return undefined;
  return { max_steps, max_trials, wall_secs };
}

/** Whether the two runs are known to have had different budgets. False when either budget cannot be read. */
export function budgetsDiffer(a: Run, b: Run): boolean {
  const [x, y] = [budgetOf(a), budgetOf(b)];
  return x !== undefined && y !== undefined && (['max_steps', 'max_trials', 'wall_secs'] as const).some((k) => x[k] !== y[k]);
}

/** The run's first seed in full. A number above 2^53 is rounded when the page reads it, so it is taken from the text. */
export function exactSeed(run: Run): string | undefined {
  if (Number.isSafeInteger(run.seed)) return String(run.seed);
  return /"seed":(\d{1,20})[,}]/.exec(run.config_json ?? '')?.[1];
}
