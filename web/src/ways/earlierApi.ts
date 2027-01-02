/** What `GET /api/runs/{id}/bugs/earlier` answers. Text from the program under test is only ever under `guest`. */
import { request, unreadableAnswer } from '../api';

export type Seen = 'new' | 'not_before' | 'before' | 'part' | 'not_known';
export type InRun = 'yes' | 'part' | 'no' | 'not_known';
export type Standing = 'same' | 'differs' | 'not_known';

/** Why something is not known, as the server names it. */
export type Why = string | null;

export interface WayMark {
  /** Names the way in the run's own list. */
  readonly way: string;
  /** Null when the target has no earlier run. */
  readonly seen: Seen | null;
  readonly why: Why;
  /** The complete earlier runs that can tell of this way: what `new` and `not_before` rest on. */
  readonly complete: number;
  /** Only for `before` and `part`. `whole_way` is false when that run is only known to have had a part of the way. */
  readonly first_seen: { readonly run_id: string; readonly created_at: number; readonly whole_way: boolean } | null;
  readonly in_compared: InRun | null;
  readonly guest: { readonly not_before: readonly string[] };
}

/** A way the run compared with failed and this one did not, or not in all its parts. It is not a fix. */
export interface NotSeen {
  readonly way: string;
  readonly here: 'no' | 'part' | 'not_known';
  readonly why: Why;
  readonly trials: number;
  readonly first_seq: number;
  readonly seeds: readonly string[];
  readonly failed_in_all: number;
  /** How many of `seeds` ran in this run and gave an answer; null when nobody can say. */
  readonly seeds_ran_here: number | null;
  /** How many of them failed in this run, in whatever way. */
  readonly seeds_failed_here: number | null;
  readonly guest: { readonly failed: readonly string[]; readonly not_here: readonly string[] };
}

export interface ComparedRun {
  readonly run_id: string;
  readonly state: string;
  readonly created_at: number;
  readonly trials: number;
  readonly trials_stored: number;
  readonly no_answer: number;
  readonly ways: number;
  readonly ways_compared: number;
  readonly whole: boolean;
}

export interface Alike {
  readonly what: string;
  readonly standing: Standing;
  readonly fields: readonly string[];
}

export interface EarlierWays {
  readonly target: string;
  readonly finished: boolean;
  readonly run: ComparedRun;
  readonly compared: ComparedRun | null;
  readonly chosen: boolean;
  readonly passed_over: number;
  readonly alike: readonly Alike[];
  readonly earlier: { readonly runs: number; readonly not_looked_at: number; readonly in_part: number; readonly complete: number; readonly goes_on: boolean };
  readonly ways: readonly WayMark[];
  readonly not_seen: readonly NotSeen[];
}

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const isCount = (v: unknown): v is number => typeof v === 'number' && Number.isSafeInteger(v) && v >= 0;
const isText = (v: unknown): v is string => typeof v === 'string';
const areTexts = (v: unknown): boolean => Array.isArray(v) && v.every(isText);
const oneOf = (v: unknown, words: readonly string[]): boolean => isText(v) && words.includes(v);
const areAll = (v: unknown, is: (x: unknown) => boolean): boolean => Array.isArray(v) && v.every(is);

const isRun = (v: unknown): boolean =>
  isObject(v) && isText(v.run_id) && isText(v.state) && typeof v.whole === 'boolean' && [v.created_at, v.trials, v.trials_stored, v.no_answer, v.ways, v.ways_compared].every(isCount);

const isWhy = (v: unknown): boolean => v === null || isText(v);
const isFirst = (v: unknown): boolean => v === null || (isObject(v) && isText(v.run_id) && isCount(v.created_at) && typeof v.whole_way === 'boolean');

const isMark = (v: unknown): boolean =>
  isObject(v) &&
  isText(v.way) &&
  (v.seen === null || oneOf(v.seen, ['new', 'not_before', 'before', 'part', 'not_known'])) &&
  (v.in_compared === null || oneOf(v.in_compared, ['yes', 'part', 'no', 'not_known'])) &&
  isFirst(v.first_seen) &&
  isWhy(v.why) &&
  isCount(v.complete) &&
  isObject(v.guest) &&
  areTexts(v.guest.not_before);

const isNotSeen = (v: unknown): boolean =>
  isObject(v) &&
  isText(v.way) &&
  oneOf(v.here, ['no', 'part', 'not_known']) &&
  [v.trials, v.first_seq, v.failed_in_all].every(isCount) &&
  areTexts(v.seeds) &&
  isWhy(v.why) &&
  [v.seeds_ran_here, v.seeds_failed_here].every((n) => n === null || isCount(n)) &&
  isObject(v.guest) &&
  areTexts(v.guest.failed) &&
  (v.guest.failed as string[]).length > 0 &&
  areTexts(v.guest.not_here);

const isAlike = (v: unknown): boolean => isObject(v) && isText(v.what) && oneOf(v.standing, ['same', 'differs', 'not_known']) && areTexts(v.fields);

export function isEarlierWays(v: unknown): v is EarlierWays {
  if (!isObject(v) || !isText(v.target) || typeof v.finished !== 'boolean' || typeof v.chosen !== 'boolean' || !isCount(v.passed_over)) return false;
  if (!isRun(v.run) || !(v.compared === null || isRun(v.compared)) || !isObject(v.earlier)) return false;
  const counted = [v.earlier.runs, v.earlier.not_looked_at, v.earlier.in_part, v.earlier.complete].every(isCount) && typeof v.earlier.goes_on === 'boolean';
  return counted && areAll(v.alike, isAlike) && areAll(v.ways, isMark) && areAll(v.not_seen, isNotSeen);
}

export const earlierApi = {
  /** `chosen` is the earlier run to compare with; without it the server takes the newest that came to a result. */
  earlier: async (runId: string, chosen?: string): Promise<EarlierWays> => {
    const query = chosen === undefined ? '' : `?with=${encodeURIComponent(chosen)}`;
    const body = await request<unknown>(`/api/runs/${encodeURIComponent(runId)}/bugs/earlier${query}`);
    if (!isEarlierWays(body)) throw unreadableAnswer('the earlier runs');
    return body;
  },
};
