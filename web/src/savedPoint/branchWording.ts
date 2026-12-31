import { formatCount, plural } from '../wording';
import { isGoingOn, type Branch, type PointAt } from './branches';

export const BRANCHES_TITLE = 'Points inside a trial';
export const BRANCHES_LEAD = 'A point is a moment of a trial from which other seeds were run. The trial is run again up to it and checked first. The trial and its result stay as they are.';
export const BRANCHES_LIST_LABEL = 'Branches from this run';
export const OLDER_POINTS_LABEL = 'Older points of this run';
export const BRANCHES_NONE = 'No branch was started from this run yet.';
export const OPEN_BRANCH = 'Open the run';
export const FORM_SUMMARY = 'Run other seeds from another moment';
export const FORM_LABEL = 'Start a branch';
export const START = 'Start the branch';
export const STARTING = 'Starting…';
export const TRIAL_LABEL = 'Trial number (the first is 0)';
export const POINT_LEGEND = 'The moment';
export const BY_LINE = 'Right after an output line';
export const BY_COUNT = 'At a count of processor branches';
export const TEXT_LABEL = 'Text in the line';
export const OCCURRENCE_LABEL = 'Which of the lines that hold it';
export const COUNT_LABEL = 'Processor branches after the save';
export const SEEDS_LABEL = 'Seeds to run';
export const PROGRAM_SEED_NOTE = 'A new seed changes thread switches and the kernel’s random numbers from that moment on. A seed the program has already read does not change.';

/** What stands in the place of "saved once, before any seed was used" when the run is a branch. */
export const branchRoot = {
  name: 'Chosen point',
  detail: 'The machine was saved at this moment of an earlier trial.',
  caption: 'The seeds of this run start from this one point.',
} as const;

export const ROOT_WITH_BRANCHES = 'The seeds of this run start from this one saved point. Points inside its trials are listed below.';

/** Said of a branch whose repeat did not come out as the trial did. */
export const NOT_THE_SAME = 'The repeat could not be shown to be the same run, so nothing was run from here';
export const AFTER_LINE = 'Right after the line';
export const CHOSEN_MOMENT = 'A chosen moment';

/** The exact place. "Branches" alone would read as the runs started there, so these are the processor's. */
export function placeOf(at: PointAt, count: number | null): string | undefined {
  const exact = count ?? ('branches' in at ? at.branches : undefined);
  if (exact !== undefined) return `${formatCount(exact)} processor branches after the save`;
  return 'after_line' in at && at.after_line.occurrence > 1 ? `match ${formatCount(at.after_line.occurrence)}` : undefined;
}

export const fromTrial = (b: Branch): string => `Trial ${b.trial}, seed ${b.trial_seed}`;

export function branchResult(b: Branch): string {
  if (isGoingOn(b)) return b.state === 'queued' ? 'waiting for a worker' : 'running';
  if (b.checked === false) return b.state === 'cancelled' ? 'cancelled' : NOT_THE_SAME;
  const seeds = `${plural(b.trials, 'other seed', 'other seeds')} from here`;
  if (b.violations !== null && b.violations > 0) return `${seeds}: ${formatCount(b.violations)} failed`;
  return b.state === 'error' ? `${seeds}, ended in an error` : `${seeds}: no failure seen`;
}

export const moreBranches = (shown: number, all: number): string => `The newest ${formatCount(shown)} of ${formatCount(all)} branches are listed.`;

export const olderPoints = (count: number): string => plural(count, 'older point', 'older points');

/** The seeds a branch was asked to run. Seeds are too large for a number, so the last is worked out as a big integer. */
export function seedRange(b: Branch): string {
  if (!/^\d{1,20}$/.test(b.first_seed) || b.seeds <= 1) return `(seed ${b.first_seed})`;
  return `(seeds ${b.first_seed} to ${BigInt.asUintN(64, BigInt(b.first_seed) + BigInt(b.seeds - 1))})`;
}
