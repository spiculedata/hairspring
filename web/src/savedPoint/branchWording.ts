import { formatCount, plural } from '../wording';
import { isGoingOn, type Branch, type PointAt } from './branches';
import type { PointRoot } from './SavedPointPanel';

export const BRANCHES_TITLE = 'Points inside a trial';
export const BRANCHES_LEAD = 'Other seeds can be run from a chosen moment of a trial. The trial is run again up to that moment and checked first; each branch is a run of its own.';
export const BRANCHES_LIST_LABEL = 'Branches from this run';
export const OLDER_POINTS_LABEL = 'Older points of this run';
export const BRANCHES_NONE = 'No branch was started from this run yet.';
export const OPEN_BRANCH = 'Open the run';
export const FORM_SUMMARY = 'Run other seeds from a moment of a trial';
export const FORM_LABEL = 'Start a branch';
export const START = 'Start the branch';
export const STARTING = 'Starting…';
export const TRIAL_LABEL = 'Trial number (the first is 0)';
export const POINT_LEGEND = 'The moment';
export const BY_LINE = 'Right after an output line';
export const BY_COUNT = 'At a count of branches';
export const TEXT_LABEL = 'Text in the line';
export const OCCURRENCE_LABEL = 'Which of the lines that hold it';
export const COUNT_LABEL = 'Branches after the save';
export const SEEDS_LABEL = 'Seeds to run';
export const PROGRAM_SEED_NOTE = 'A new seed changes thread switches and the kernel’s random numbers from that moment on. A seed the program has already read does not change.';

const CHECKED_ROOT = {
  name: 'Chosen point',
  detail: 'The machine was saved at this moment of an earlier trial.',
  caption: 'The seeds of this run start from this one point.',
} as const;

const UNKNOWN_ROOT = {
  name: 'Start not known',
  detail: 'No record says that these seeds started from the chosen point.',
} as const;

/** What stands in the place of "saved once, before any seed was used" when the run is a branch. Only a checked one is said to start from its point. */
export function branchRoot(b: Branch): PointRoot {
  if (b.checked === true) return CHECKED_ROOT;
  if (b.checked === false) return { ...UNKNOWN_ROOT, caption: 'The trial this branch starts from was not repeated and checked, so these seeds are not used as results from the chosen point.' };
  if (isGoingOn(b)) return { name: 'Chosen point', detail: 'The trial is run again up to this moment and checked first.', caption: 'The seeds of this run are to start from this one point.' };
  return { ...UNKNOWN_ROOT, caption: 'This branch was cancelled and stored no record of the check of its trial.' };
}

/** While it is not known whether the run is a branch, or has any. */
export const ROOT_NOT_KNOWN: PointRoot = { detail: 'The machine was saved here.', caption: 'The seeds of this run start from one saved point.' };

export const ROOT_WITH_BRANCHES = 'The seeds of this run start from this one saved point. Branches from its trials are listed below.';

export function pointName(at: PointAt, count: number | null): string {
  if (count !== null) return `${formatCount(count)} branches after the save`;
  if ('branches' in at) return `${formatCount(at.branches)} branches after the save`;
  return at.after_line.occurrence === 1 ? 'After an output line' : `After an output line, match ${at.after_line.occurrence}`;
}

export const fromTrial = (b: Branch): string => `Trial ${b.trial}, seed ${b.trial_seed}`;

export function branchResult(b: Branch): string {
  if (isGoingOn(b)) return b.state === 'queued' ? 'waiting for a worker' : 'running';
  if (b.state === 'cancelled' && b.checked !== true) return 'cancelled';
  if (b.checked !== true) return 'no result from this point';
  const seeds = plural(b.trials, 'seed', 'seeds');
  if (b.violations !== null && b.violations > 0) return `${seeds}, ${formatCount(b.violations)} failed`;
  return b.state === 'error' ? `${seeds}, ended in an error` : `${seeds}, no failure seen`;
}

export const moreBranches = (shown: number, all: number): string => `The newest ${formatCount(shown)} of ${formatCount(all)} branches are listed.`;

export const olderPoints = (count: number): string => plural(count, 'older point', 'older points');

/** The seeds a branch was asked to run. Seeds are too large for a number, so the last is worked out as a big integer. */
export function seedRange(b: Branch): string {
  if (!/^\d{1,20}$/.test(b.first_seed) || b.seeds <= 1) return `(seed ${b.first_seed})`;
  return `(seeds ${b.first_seed} to ${BigInt.asUintN(64, BigInt(b.first_seed) + BigInt(b.seeds - 1))})`;
}
