import { formatCount } from './wording';

/**
 * What the start-run form says. The sentences about search and sweep are the repository's own (docs/architecture.md,
 * "Sweep mode", and the quickstart): a search ends at its first confirmed failure and has no rate; a sweep runs every
 * trial of its budget and a rate can be stated for the trials it ran. Nothing here says a sweep shows that a failure
 * cannot happen.
 */
export const RUN_TYPE_LEGEND = 'Run type';
export const SEARCH_LABEL = 'Find a failure (search)';
export const SWEEP_LABEL = 'Measure how often (sweep)';

export const SEARCH_EXPLAINED =
  'Runs trials with different seeds until one fails, or until a limit below is reached. It ends at its first confirmed failure, so it gives no rate: it cannot say how often the target fails.';

export const SWEEP_EXPLAINED = [
  'A sweep runs the same target many times and can take a long time.',
  'It is bounded by the trial budget, the wall-clock budget and, for simulation targets, the step budget. A cancel, or three host failures in a row, ends it early.',
  'It runs every trial of its budget, continues after a failure and stores every trial, so a rate can be stated for the trials it ran.',
  'A sweep with no failure says only that those trials did not fail.',
] as const;

/** The `kind` the server gives a simulation target. Its trials share the step budget of the run (docs/architecture.md). */
export const SIMULATION_KIND = 'sim';
/** Its backend, which has the same id. */
export const SIMULATION_BACKEND = 'sim';
/** A trial of such a target has the step budget as its limit of instructions, and one that passes it fails (docs/guides/test-logic-with-wasm.md). */
export const WASM_KIND = 'wasm';
export const INSTRUCTIONS_LABEL = 'Instructions in a trial';
export const SEED_HINT = 'A seed is a number that decides what varies in a trial. The same seed makes the same choices again. Leave it empty for a random one.';
/** What a run of several services does to them by itself, before the kinds of fault. */
export const FAULTS_LEAD = 'Faults in its trials:';
export const BUDGET_HEADING = 'Budget the server will enforce';
export const TRIALS_LABEL = 'Trials (1 to 10,000)';
export const secondsLabel = (max: number): string => `Time limit in seconds (1 to ${formatCount(max)})`;
export const TRIALS_PLACEHOLDER = "the target's own";
export const START_RUN = 'Start run';
export const START_SWEEP = 'Start sweep';
export const STARTING = 'Starting…';

export const START_INTRO = 'Choose what to run and what you want to know. The run\'s own page opens as soon as the server accepts it.';
export const START_NO_TARGETS = 'This server lists no targets, so there is nothing to start. Add one to its hairspring.toml and start the server again.';
