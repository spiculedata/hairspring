/** The words of the list of problems. A row says what was seen; it never says how many bugs there are. */
import { formatCount } from '../wording';
import type { LookedAt, Problem, ProblemRun } from './problemsApi';

const plural = (n: number, one: string, many: string): string => `${formatCount(n)} ${n === 1 ? one : many}`;

export const VIEWS_LABEL = 'What this page lists';
export const PROBLEMS = 'Problems';
export const RECORDS = 'Stored failures';

export const WHAT_A_ROW_IS = 'Each row is one thing that failed in the runs of a target: a property, a message without its numbers, or only an exit status. That is not proof of one bug: two bugs can fail in the same way, and one bug in two ways.';
export const COUNTED_TWICE = 'A trial in which several things failed counts in the row of each, and so does its stored failure. Runs that still go on are not in this list.';
export const CANNOT_TELL = 'An exit status says how a trial ended, not why, so different failures can be in this row.';
export const NO_RUN_FAILED = 'No finished run has failed yet.';
export const NO_STORED_FAILURE = 'No stored failure';
export const CANNOT_KEEP = 'This database cannot keep what this list is made from, so there is no list of problems. The stored failures are in the other list.';
export const NONE_FOR_TARGET = 'No problem of a target with this name is listed.';

/** The runs in which it was seen, and how many of them are branches. */
export function runsText(p: Problem): string {
  const branches = p.runs_from_branch;
  if (branches === 0) return formatCount(p.runs);
  if (branches === p.runs) return `${formatCount(p.runs)}, ${p.runs === 1 ? 'a branch' : 'all branches'}`;
  return `${formatCount(p.runs)}, ${formatCount(branches)} of them ${branches === 1 ? 'a branch' : 'branches'}`;
}

/** What the count of trials leaves out. Nothing when every run stored its trials. */
export function withoutTrialsText(p: Problem): string {
  const n = p.runs_without_trials;
  if (n === 0) return '';
  return n === p.runs ? 'No trial of it is stored' : `${plural(n, 'run', 'runs')} stored no trial of it`;
}

/** What the state rests on, when that is not every stored failure. */
export const stateNote = (p: Problem): string => (p.states_cut ? 'Best of the 100 newest that were checked' : '');

/** The button's name stays the same; whether it is open is its state. */
export const ITS_RUNS = 'Its runs';
export const runsLabel = (p: Problem): string => `Runs of ${p.target} with this problem`;

/** What one run has of it. */
export function runText(r: ProblemRun): string {
  return r.first_seq === null ? 'No trial of it is stored.' : `${plural(r.trials, 'trial', 'trials')}.`;
}

/** What may be missing from the list, in sentences. */
export function missingTexts(l: LookedAt): readonly string[] {
  const left = l.not_looked_at;
  const next = l.goes_on
    ? 'This page goes on with them.'
    : 'What was seen of them could not be saved in this database, so they may stay out of this list.';
  return [
    ...(left > 0 ? [`${plural(left, 'run that did not pass has', 'runs that did not pass have')} not been looked at yet, so rows and counts can still change. ${next}`] : []),
    ...(l.in_part > 0 ? [`Not everything of ${plural(l.in_part, 'run', 'runs')} was stored or could be read, so some of what failed there may be missing here.`] : []),
    ...(l.with_more > 0 ? [`In ${plural(l.with_more, 'run', 'runs')} more failed than is kept of one run. What failed in the fewest trials is missing here.`] : []),
  ];
}

/** Why the list is empty. */
export function emptyText(l: LookedAt, target: string | undefined): string {
  if (target !== undefined) return NONE_FOR_TARGET;
  const seen = l.runs - l.not_looked_at;
  if (seen === 0) return 'No problem is listed yet.';
  return `${plural(seen, 'finished run that did not pass was', 'finished runs that did not pass were')} looked at, and no failure of ${seen === 1 ? 'it' : 'them'} is stored.`;
}
