/** Every phrase the ways of failing write themselves. */
import { formatCount, plural } from '../wording';
import type { RunWays, Way } from './api';

export const NOT_ONE_BUG = 'Trials that failed in the same way are together. That is not proof of one bug: two bugs can fail in the same way, and one bug in two ways.';
export const LINES_SUMMARY = 'Lines that no passing trial printed, as far as their output was read';
export const LINES_HINT = 'A hint, not a cause: a harmless line that is rarely printed looks the same.';
export const AGAIN_SUMMARY = 'Run the first seed again';
export const OPEN_FIRST = 'Open the first trial';
export const STORED_FAILURES = 'Stored failures';
export const STILL_RUNNING = 'The run has not finished. These are the trials stored so far.';

export const waysTitle = (w: RunWays): string => `${plural(w.ways, 'way', 'ways')} of failing in ${plural(w.failing.trials, 'failed trial', 'failed trials')}`;

/** How many trials, and which seeds; a long list ends in a count. */
export function seedsOf(way: Way): string {
  const more = way.trials - way.seeds.length;
  const rest = more > 0 ? ` and ${formatCount(more)} more` : '';
  return `${plural(way.trials, 'trial', 'trials')}. ${way.trials === 1 ? 'Seed' : 'Seeds'} ${way.seeds.join(', ')}${rest}.`;
}

/** What the lines were compared with, or why there was nothing to compare. */
export function comparedWith(w: RunWays): string {
  if (w.can_compare) return `Compared with the output of ${formatCount(w.passing.outputs_read)} of the ${plural(w.passing.trials, 'trial', 'trials')} that did not fail.`;
  const why =
    w.passing.outputs_read === 0
      ? 'No output of a passing trial could be read'
      : w.passing.outputs_incomplete > 0
        ? 'A passing trial lost part of its output'
        : 'The passing trials printed too many different lines';
  return `${why}, so no line can be called new, and trials that ended with the same exit code are not told apart.`;
}

const LIMITS: Record<string, string> = {
  trials: 'Not every trial was looked at.',
  passing_output: 'Not all output of passing trials was read, so a line may be listed wrongly.',
  failing_output: 'Not all output of failed trials was read, so some cannot be told apart.',
  passing_lines: 'Passing trials printed too many different lines to compare with.',
  failing_lines: 'Failed trials printed too many different lines, so some were not looked at.',
  properties: 'Too many properties failed, so some trials are only under their first.',
  trials_not_sent: 'The run stored fewer trials than were judged.',
};

/** What the answer leaves out, one sentence each. A limit this page does not know still says that something is missing. */
export function leftOut(w: RunWays): string[] {
  const limits = w.limits.map((l) => LIMITS[l] ?? 'Something was not looked at.');
  const unclear = w.no_answer > 0 ? [`${plural(w.no_answer, 'trial', 'trials')} had no clear result and ${w.no_answer === 1 ? 'is' : 'are'} not listed.`] : [];
  const more = w.ways > w.groups.length ? [`The ${formatCount(w.groups.length)} with the most trials are listed, of ${formatCount(w.ways)}.`] : [];
  return [...unclear, ...limits, ...more];
}

export const moreInCommon = (n: number): string => `${formatCount(n)} more failed in the same trials.`;

export const inTrials = (n: number, of: number): string => `in ${formatCount(n)} of ${formatCount(of)}`;

/** The command for one seed. `--seeds` takes a range whose end is left out; a seed can be larger than a number holds. */
export function againCommand(target: string, seed: string | undefined): string | undefined {
  if (seed === undefined || !/^\d{1,20}$/.test(seed)) return undefined;
  const end = BigInt(seed) + 1n;
  return end > 0xffff_ffff_ffff_ffffn ? undefined : `hairspring test ${target} --sweep --seeds ${seed}..${end}`;
}
