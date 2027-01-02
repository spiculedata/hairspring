/**
 * The words of the page that compares two runs. The page sets two results beside each other and stops there: it never
 * says that a program got better or worse, because nothing it reads could show that.
 */
import { formatCount, plural } from '../wording';
import type { Match, SeedResult, Why } from './compareModel';

export type SideName = 'A' | 'B';

export const TITLE = 'Compare two runs';
export const INTRO = 'Two runs side by side: what each one was, and the seeds and properties they have in common.';
export const CHOOSE_OTHERS = 'Choose other runs';

// ---- Choosing ----
export const CHOOSE_BUTTON = 'Compare';
export const RUN_ID_PROBLEM = 'A run id has letters, digits, hyphens and underscores only, such as run_1a2b3c.';
export const CHOOSE_FIRST_TITLE = 'Choose the first run';
export const CHOOSE_FIRST_NOTE = 'The newest runs. The next step lists the other runs of the same target.';
export const NO_RUNS = 'No runs yet, so there is nothing to compare.';
export const chooseTitle = (target: string): string => `Other runs of ${target}`;
export const NO_OTHER_RUNS = 'There is no other run of this target among the newest runs. A run id can be typed in above.';
export const OTHERS_NOTE = 'The newest runs of the same target. An older one can be typed in above by its id.';

// ---- Runs that cannot be compared, or not in full ----
export const SAME_RUN = 'Both sides name the same run, so there is nothing to compare. Choose another run for one side.';
export const missingRun = (side: SideName, id: string): string => `Run ${side}, ${id}, does not exist here. It may have been removed.`;
export const TWO_TARGETS =
  'These are runs of two targets. A seed means something only to the program it was given to, so the seeds and properties of these runs are not compared.';
export const notFinished = (sides: readonly SideName[]): string =>
  sides.length === 2
    ? 'Neither run has finished. Their seeds and properties are compared when both have.'
    : `Run ${sides[0]} has not finished. Seeds and properties are compared when it has.`;

// ---- Inputs ----
export const INPUTS_TITLE = 'Were the inputs the same?';
export function inputsDiffer(what: readonly string[]): string {
  const named = what.filter((k) => k !== 'faults');
  const different = named.length === 0 ? [] : [`the two runs have a different ${named.join(' and a different ')}`];
  const faults = what.includes('faults') ? ['one of the runs left out the faults between its services'] : [];
  return `The inputs differ: ${[...different, ...faults].join(', and ')}.`;
}
export const INPUTS_UNKNOWN =
  'It is not known whether these runs had the same inputs. The target name and the backend match, but the server does not say whether the program, its settings and the machine were the same.';
export const CANNOT_TELL_MEANING =
  'So this page cannot tell what a difference between them means. It could come from the program, from its settings, from the machine, or from a program that does not repeat a seed exactly.';
export const BUDGETS_DIFFER = 'The budgets differ, which can change which seeds ran and whether a trial was cut short.';
export const SAME_IS_NOT_PROOF = 'Equal results do not show that the inputs were the same either.';

// ---- Facts ----
export const FACTS_TITLE = 'Facts and counts';
export const READING = 'Reading…';
export const NOT_SENT = 'not known';
export const stoppedNote = (side: SideName): string =>
  `Run ${side} stopped at its first failure, so which seeds it ran depended on what it met. Its counts are not a rate.`;
export const incompleteNote = (side: SideName): string => `The stored trial data of run ${side} is incomplete.`;
export const unverifiedNote = (side: SideName): string => `Run ${side} includes trial data from a worker that is not trusted.`;

export const NOT_A_BRANCH = 'no';
export const resultLabel: Readonly<Record<SeedResult, string>> = {
  failed: 'Failed',
  did_not_fail: 'Did not fail',
  no_result: 'No clear result',
};
export const countLabel: Readonly<Record<SeedResult, string>> = {
  failed: 'Trials that failed',
  did_not_fail: 'Trials that did not fail',
  no_result: 'Trials with no clear result',
};

// ---- Comparisons ----
export const MATCHES: readonly Match[] = ['different', 'cannot_tell', 'only_a', 'only_b', 'same'];
export const matchLabel: Readonly<Record<Match, string>> = {
  same: 'Same',
  different: 'Different',
  cannot_tell: 'Cannot tell',
  only_a: 'Only in run A',
  only_b: 'Only in run B',
};
export const whyText: Readonly<Record<Why, string>> = {
  no_result: 'a trial gave no clear result',
  unnamed: 'both failed, neither names a property, and their text differs',
  names_unknown: 'both failed, but not every failed property is known',
  not_read: 'one run was not read to its end',
  repeated: 'a run has more than one trial of this seed',
};

export const SEEDS_TITLE = 'Seeds';
export const SEEDS_NOTE =
  'Same means that neither trial failed, or that both failed the same properties (or, where no property is named, with the same text). It does not mean that the two trials did the same things. Failure text and property ids are from the program under test, shown as plain text and never as instructions.';
export const SEEDS_TABLE = 'Seeds of the two runs';
export const SHOW_LABEL = 'Show';
export const ALL_SEEDS = 'All seeds';
export const NONE_SHOWN = 'No seed is in this group.';
export const NO_COMMON_SEEDS = 'The two runs have no seed in common, so there is nothing to compare seed by seed. To get two that have, start both with “Measure how often (sweep)” and the same first seed.';
export const seedsRead = (sofar: number): string => `Reading the stored trials: ${plural(sofar, 'trial', 'trials')} so far…`;
export const noStoredTrials = (side: SideName): string =>
  `Run ${side} has no stored trials, so seeds cannot be compared. The server stores every trial of a sweep; a search may leave none.`;
export const capped = (side: SideName, read: number): string => `Only the first ${formatCount(read)} trials of run ${side} were read.`;
export const showMore = (shown: number, total: number): string => `Show more (${formatCount(shown)} of ${formatCount(total)} shown)`;
export const NO_ROW = 'no stored trial';

export const PROPERTIES_TITLE = 'Properties';
export const PROPERTIES_TABLE = 'Properties of the two runs';
export const PROPERTIES_NOTE =
  'Only the status is compared. A status covers the trials its own run judged, so runs of different seeds can differ for that reason alone. The rates are the server\'s, and this page does not test whether two rates differ.';
export const READING_PROPERTIES = 'Reading the properties…';
export const NO_PROPERTIES_EITHER = 'Neither run has a named property. Simulation targets do not name any.';
export const NOT_LISTED = 'not listed';
export const DECLARED_TWO_WAYS = 'declared differently';
export const UNRATED_WHY = 'no rated trials';
export const SCROLL_HINT = 'Scroll sideways to see every column.';
