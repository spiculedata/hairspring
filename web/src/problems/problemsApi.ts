/** What `GET /api/problems` and `GET /api/problems/{problem}` answer. Text from the program under test is only ever under `guest`. */
import { request, unreadableAnswer } from '../api';
import type { ListPage } from '../lists/listPaging';

export interface SeenIn {
  readonly run_id: string;
  readonly created_at: number;
}

/** One thing that failed in the runs of a target. It is not proof of one bug. */
export interface Problem {
  readonly target: string;
  readonly problem: string;
  /** False for an exit status alone, which different failures can share. */
  readonly told_apart: boolean;
  readonly runs: number;
  readonly trials: number;
  readonly runs_without_trials: number;
  readonly runs_from_branch: number;
  readonly failures: number;
  /** Null when no stored failure shows it. */
  readonly best_state: string | null;
  readonly states_cut: boolean;
  readonly first_seen: SeenIn;
  readonly last_seen: SeenIn;
  readonly guest: { readonly failed: string };
}

export interface LookedAt {
  readonly runs: number;
  readonly not_looked_at: number;
  readonly in_part: number;
  readonly with_more: number;
  readonly goes_on: boolean;
}

export interface ProblemsPage extends ListPage<Problem> {
  readonly canKeep: boolean;
  readonly lookedAt: LookedAt;
}

export interface ProblemRun {
  readonly run_id: string;
  readonly state: string;
  readonly created_at: number;
  readonly branch?: { readonly run_id: string; readonly trial: number };
  readonly trials: number;
  readonly first_seq: number | null;
  readonly failures: readonly { readonly id: string; readonly state: string }[];
}

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const isCount = (v: unknown): v is number => typeof v === 'number' && Number.isSafeInteger(v) && v >= 0;
const isText = (v: unknown): v is string => typeof v === 'string';
const isFlag = (v: unknown): v is boolean => typeof v === 'boolean';
const isSeenIn = (v: unknown): boolean => isObject(v) && isText(v.run_id) && isCount(v.created_at);

const isProblem = (v: unknown): v is Problem =>
  isObject(v) &&
  [v.target, v.problem].every(isText) &&
  [v.told_apart, v.states_cut].every(isFlag) &&
  [v.runs, v.trials, v.runs_without_trials, v.runs_from_branch, v.failures].every(isCount) &&
  (v.best_state === null || isText(v.best_state)) &&
  isSeenIn(v.first_seen) &&
  isSeenIn(v.last_seen) &&
  isObject(v.guest) &&
  isText(v.guest.failed);

const isLookedAt = (v: unknown): v is LookedAt => isObject(v) && [v.runs, v.not_looked_at, v.in_part, v.with_more].every(isCount) && isFlag(v.goes_on);
const isBranch = (v: unknown): boolean => v === undefined || (isObject(v) && isText(v.run_id) && isCount(v.trial));
const isFailure = (v: unknown): boolean => isObject(v) && isText(v.id) && isText(v.state);

const isRun = (v: unknown): v is ProblemRun =>
  isObject(v) &&
  isText(v.run_id) &&
  isText(v.state) &&
  [v.created_at, v.trials].every(isCount) &&
  (v.first_seq === null || isCount(v.first_seq)) &&
  isBranch(v.branch) &&
  Array.isArray(v.failures) &&
  v.failures.every(isFailure);

const isCursor = (v: unknown): v is string | undefined => v === undefined || isText(v);

/** The address of a page; every value is encoded, so none can add or override a parameter. */
function url(path: string, values: Readonly<Record<string, string | undefined>>): string {
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(values)) if (value !== undefined) params.set(key, value);
  return params.size === 0 ? path : `${path}?${params.toString()}`;
}

export async function problemsPage(target: string | undefined, cursor: string | undefined, signal?: AbortSignal): Promise<ProblemsPage> {
  const v = await request<unknown>(url('/api/problems', { target, cursor }), { signal });
  if (!isObject(v) || !Array.isArray(v.problems) || !v.problems.every(isProblem) || !isCursor(v.next_cursor) || !isFlag(v.can_keep) || !isLookedAt(v.looked_at)) {
    throw unreadableAnswer('the list of problems');
  }
  return { items: v.problems, nextCursor: v.next_cursor, canKeep: v.can_keep, lookedAt: v.looked_at };
}

export async function problemRuns(p: Problem, cursor: string | undefined, signal?: AbortSignal): Promise<ListPage<ProblemRun>> {
  const v = await request<unknown>(url(`/api/problems/${encodeURIComponent(p.problem)}`, { target: p.target, cursor }), { signal });
  if (!isObject(v) || !Array.isArray(v.runs) || !v.runs.every(isRun) || !isCursor(v.next_cursor)) throw unreadableAnswer('the runs of a problem');
  return { items: v.runs, nextCursor: v.next_cursor };
}
