/** Every phrase the Output tab writes itself. */
import { classLabel, formatCount, plural, verdictFilterLabel } from '../wording';
import type { TrialClass } from '../trial/types';
import { countOf, readEverything, type SeedsSoFar } from './model';
import type { OutputQuery } from './query';
import type { OutputRun, TextState, TrialGroup } from './types';

export const OUTPUT_INTRO =
  "Searches what this run's trials wrote to standard output and standard error, as far as it was kept. Most passing trials keep no output, and a long stream loses part of it.";
export const ORDER_NOTE =
  'Lines are listed by trial, then standard output before standard error, then by line number. In a trial with several services the test service comes first. Each stream is in the order it was recorded; no time order between the two streams, between services, or between threads or processes that share a stream, is recorded.';
export const NOT_FINISHED = 'The run has not finished, so more trials can follow. Search again to include them.';

export const GROUPS: readonly TrialGroup[] = ['failed', 'passed', 'other'];
export const TEXT_STATES: readonly TextState[] = ['present', 'absent', 'unknown'];

const GROUP_LABELS: Record<TrialGroup, string> = { failed: 'Failed', passed: 'Did not fail', other: 'Other' };
const TEXT_LABELS: Record<TextState, string> = { present: 'Has the text', absent: 'Does not have it', unknown: 'Cannot tell' };
const WHY: Record<string, string> = {
  not_kept: 'no output was kept',
  over_allowance: "output dropped, the run's allowance was used up",
  unreadable: 'stored output cannot be read',
  stream_missing: 'only one stream was kept',
  cut: 'part of the output was cut',
  lost: 'part of the output was lost before it was recorded',
};

/** The words of the other pages. The API and the command line say "passed" for a trial that did not fail. */
export const outcomeLabel = (c: TrialClass): string => classLabel(c);
export const filterLabel = (verdict: string): string => verdictFilterLabel(verdict);
export const groupLabel = (g: TrialGroup): string => GROUP_LABELS[g];
export const textLabel = (t: TextState): string => TEXT_LABELS[t];
/** Why it cannot be told for a trial; a reason this browser does not know still says that something was not read. */
export const whyText = (why: string | null): string => (why === null ? '' : (WHY[why] ?? 'not all of its output was read'));

const trialsText = (n: number): string => plural(n, 'trial', 'trials');

/** Why the run's stored trials may not be all it ran. */
function missingTrials(why: string, run: OutputRun): string {
  if (why === 'not_finished') return NOT_FINISHED;
  if (why === 'ended_in_error') return 'The run ended in an error. Trials that were not reported cannot be searched, and the one that caused the error may be among them.';
  if (why === 'cancelled') return 'The run was cancelled. Trials that were not reported cannot be searched.';
  if (why === 'not_stored') return `${trialsText(Math.max(0, run.trials_run - run.trials_stored))}: ran but not stored.`;
  return 'It is not known how many trials the run ran, so some may be missing.';
}

/** What was not read, one sentence each; empty when everything was. */
export function gapSentences(s: SeedsSoFar): string[] {
  const { read, run } = s;
  const gaps: ReadonlyArray<readonly [number, string]> = [
    [read.not_kept, 'kept no output'],
    [read.over_allowance, "had output that was dropped, because the run's allowance was used up"],
    [read.searched_in_part, 'could be searched only in part, because some of the output was cut, lost or not kept'],
    [read.unreadable, 'have stored output that cannot be read'],
  ];
  const said = gaps.filter(([n]) => n > 0).map(([n, what]) => `${trialsText(n)}: ${what}.`);
  return run.incomplete === null ? said : [...said, missingTrials(run.incomplete, run)];
}

/** The verdict that was asked for, before "trial": the filters are named, so that no answer is read as one for the whole run. */
function kindOf(q: OutputQuery): { readonly one: string; readonly many: string } {
  if (q.verdict === undefined) return { one: 'trial', many: 'trials' };
  if (q.verdict === 'pass') return { one: 'trial that did not fail', many: 'trials that did not fail' };
  return { one: `${filterLabel(q.verdict)} trial`, many: `${filterLabel(q.verdict)} trials` };
}

/** The answer about one seed, which is about one trial at most. */
function seedAnswer(s: SeedsSoFar, q: OutputQuery, seed: string): string {
  const where = q.stream === undefined ? '' : ` in ${q.stream}`;
  if (s.cursor !== undefined && s.read.trials === 0) return `The search stopped before it reached seed ${seed}.`;
  if (s.read.trials === 0) {
    const verdict = q.verdict === undefined ? '' : ` and the verdict ${filterLabel(q.verdict)}`;
    return `The stored trials have none with seed ${seed}${verdict}, so nothing was searched.`;
  }
  if (countOf(s, 'present') > 0) return `The output of seed ${seed} has the text${where}.`;
  if (s.read.not_kept > 0) return `No output was kept for seed ${seed}, so nothing was searched.`;
  if (s.read.searched + s.read.searched_in_part === 0) return `None of the output of seed ${seed} could be read, so nothing was searched.`;
  if (s.read.searched_in_part > 0 || s.unread !== null) return `No line of seed ${seed} that was read has the text${where}, but not all of its output could be read.`;
  return `The output of seed ${seed} does not have the text${where}. Nothing else was searched.`;
}

/** The answer in one sentence. It says "no" only when all that was asked about was read, and names what that was. */
export function answerSentence(s: SeedsSoFar, q: OutputQuery): string {
  if (q.seed !== undefined) return seedAnswer(s, q, q.seed);
  const present = countOf(s, 'present');
  const kind = kindOf(q);
  const looked = plural(s.read.trials, kind.one, kind.many);
  const where = q.stream === undefined ? '' : ` in ${q.stream}`;
  if (s.cursor !== undefined) return `The search stopped after ${looked}, before the end of the run. ${formatCount(present)} of them have the text${where} so far.`;
  if (s.read.trials === 0) return 'No stored trial fits, so nothing was searched.';
  if (s.read.searched + s.read.searched_in_part === 0) return `None of the output of ${looked} could be read, so nothing was searched.`;
  if (present > 0) return `${formatCount(present)} of ${looked} have the text${where}.`;
  if (!readEverything(s)) return `No line that was read has the text${where}, but not everything could be read. Of ${looked}, ${formatCount(s.read.searched)} ${s.read.searched === 1 ? 'was' : 'were'} read whole.`;
  if (q.verdict === undefined && q.stream === undefined) return `No trial has the text. All output of ${looked} was read.`;
  const none = q.verdict === 'pass' ? `None of the ${kind.many}` : `No ${kind.one}`;
  return `${none} has the text${where}. ${looked} ${s.read.trials === 1 ? 'was' : 'were'} searched, and nothing else.`;
}

export const LINES_NOT_REACHED = 'Some trials have the text, but the search for its lines stopped before it reached them.';

export const seedsListed = (shown: number, total: number): string => `The first ${formatCount(shown)} of ${formatCount(total)} are listed.`;

export function hitsShown(shown: number, more: boolean): string {
  return more ? `The first ${plural(shown, 'matching line', 'matching lines')}` : plural(shown, 'matching line', 'matching lines');
}

export const timesInLine = (n: number): string => (n > 1 ? `, ${formatCount(n)} times in the line` : '');
