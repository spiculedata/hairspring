import { formatCount, plural } from '../wording';
import { isGoingOn, type Branch, type PointAt } from './branches';
import type { PointRoot } from './SavedPointPanel';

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
export const TEXT_HINT = 'A part of a line that this trial printed, as its Output section shows it. The line of a service starts with the name of the service, as in “web: ready”.';
export const COUNT_HINT = 'The machine’s own clock: how many times its processor chose between two paths. Earlier points, if there are any, are listed above with their counts.';
export const OCCURRENCE_LABEL = 'Which of the lines that hold it';
export const COUNT_LABEL = 'Processor branches after the save';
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
  if (isGoingOn(b)) return { name: 'Chosen point', detail: 'The trial is run again up to this moment and checked first.', caption: 'The seeds of this run are to start from this one point.' };
  if (b.state === 'cancelled') return { ...UNKNOWN_ROOT, caption: 'This branch was cancelled and stored no record of the check of its trial.' };
  return { ...UNKNOWN_ROOT, caption: 'The trial this branch starts from was not repeated and checked, so these seeds are not used as results from the chosen point.' };
}

/** While it is not known whether the run is a branch, or has any. */
export const ROOT_NOT_KNOWN: PointRoot = { detail: 'The machine was saved here.', caption: 'The seeds of this run start from one saved point.' };

export const ROOT_WITH_BRANCHES = 'The seeds of this run start from this one saved point. Points inside its trials are listed below.';

/** Said of a branch that nobody showed to start from its point; the server then sends no count of failures. */
export const NOT_CHECKED = 'Not repeated and checked: no result from this point';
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
  if (b.checked !== true) return b.state === 'cancelled' ? 'cancelled' : NOT_CHECKED;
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
