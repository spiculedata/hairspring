import type { FailureSummary, Run } from '../types';

/** Run states that put a run in "needs attention": the two the server uses for a run that did not end well. */
const ATTENTION_STATES: readonly string[] = ['failed', 'error'];
const SAFE_NAME = /^[A-Za-z0-9][A-Za-z0-9._-]*$/;

/** The runs newest first, as a new array; runs created at the same time keep the order the server sent them in. */
function newestFirst(runs: readonly Run[]): Run[] {
  return runs
    .map((r, i) => ({ r, i }))
    .sort((a, b) => b.r.created_at - a.r.created_at || a.i - b.i)
    .map(({ r }) => r);
}

/** Failed or errored runs among `runs`, newest first, at most `limit`. A state the table does not know is not included. */
export function attentionRuns(runs: readonly Run[], limit: number): Run[] {
  return newestFirst(runs.filter((r) => ATTENTION_STATES.includes(r.state))).slice(0, limit);
}

const DAY_MS = 86_400_000;

export interface LastDay {
  readonly failed: number;
  /** The list ends within the last day, so older runs of the day may be missing from the count. */
  readonly atLeast: boolean;
  /** The newest run that failed or ended in an error, whenever it was. */
  readonly newest: Run | undefined;
}

/** What failed in the last 24 hours among the newest runs. `limit` is how many runs were asked for. */
export function lastDay(runs: readonly Run[], limit: number, now: number): LastDay {
  const isNew = (r: Run) => r.created_at > now - DAY_MS;
  const failed = attentionRuns(runs, runs.length);
  return { failed: failed.filter(isNew).length, atLeast: runs.length >= limit && runs.every(isNew), newest: failed[0] };
}

/** The newest `limit` runs of any state. */
export function recentRuns(runs: readonly Run[], limit: number): Run[] {
  return newestFirst(runs).slice(0, limit);
}

/** The first target name that is safe to show inside a command (starts with a letter or digit, then only letters, digits, dot, underscore or hyphen, so it cannot read as an option or a path), or undefined. */
export function firstSafeTargetName(targets: readonly { name: string }[]): string | undefined {
  return targets.find((t) => SAFE_NAME.test(t.name))?.name;
}

/** The newest `limit` failures, as a new array; failures made at the same time keep the order the server sent them in. */
export function newestFailures(failures: readonly FailureSummary[], limit: number): FailureSummary[] {
  return failures
    .map((f, i) => ({ f, i }))
    .sort((a, b) => b.f.created_at - a.f.created_at || a.i - b.i)
    .map(({ f }) => f)
    .slice(0, limit);
}
