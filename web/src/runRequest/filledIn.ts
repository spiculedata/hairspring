/** What the start form is filled in with when a run is to be started again, and what of the run could not be taken over. */
import type { RunMode } from '../startRun';
import { MAX_STEPS, MAX_TRIALS, MAX_WALL_SECS, type StartFormResult } from '../startRun';
import type { Budget, Run, Target } from '../types';
import { formatCount } from '../wording';
import { keyOf, type RunRequest } from './request';

export interface Asked {
  readonly target: string;
  readonly mode: RunMode;
  readonly seedText: string;
  readonly trialsText: string;
  readonly secondsText: string;
  /** The limits of the run, for those the form has no field for. */
  readonly budget: Budget | undefined;
}

const LIMITS = ['max_steps', 'max_trials', 'wall_secs'] as const;
/** A run is stored with the limits of the server applied, and the target is listed without them, so both are held to them before they are compared. */
const held = (b: Budget, maxSeconds: number): Budget => ({
  max_steps: Math.min(b.max_steps, MAX_STEPS),
  max_trials: Math.min(b.max_trials, MAX_TRIALS),
  wall_secs: Math.min(b.wall_secs, maxSeconds),
});
const sameLimits = (a: Budget, b: Budget, maxSeconds = MAX_WALL_SECS): boolean => {
  const [x, y] = [held(a, maxSeconds), held(b, maxSeconds)];
  return LIMITS.every((k) => x[k] === y[k]);
};

export const tooManyTrials = (n: number): string => `The run had ${formatCount(n)} trials. A run started here has ${formatCount(MAX_TRIALS)} at most.`;
export const tooLong = (secs: number, max: number): string => `The run had a time limit of ${formatCount(secs)} seconds. This form takes ${formatCount(max)} at most.`;
export const seedTooLarge = (seed: string): string => `The run’s seed, ${seed}, is too large for this form, so the seed is left empty. Use the command line to run it again.`;
export const NO_LIMITS_STORED = 'The run was stored without its limits, so the target’s own are used.';
export const OTHER_FAULTS = 'The run had other faults than this target has now. They cannot be chosen here: the new run gets the target’s own.';

export const NOW_CHOSEN =
  'Nobody chose the number of trials of the run, but its limits are not the target’s own now, so they are filled in. A sweep with a chosen number that ends early without a failure is inconclusive.';
export const otherBackend = (then: string, now: string): string => `The run used the ${then} backend and the target now has ${now}, where the same seed makes other choices.`;

interface Source {
  readonly run: Pick<Run, 'target' | 'backend'>;
  readonly request: RunRequest;
  /** The run's target as the server has it now. */
  readonly target: Target;
  readonly maxSeconds?: number;
}

/**
 * A limit that is filled in counts as chosen, and a sweep with a chosen limit that ends early without a failure is inconclusive.
 * So the fields stay empty when the run had the target's own limits and nobody chose them.
 */
export function filledIn({ run, request, target, maxSeconds = MAX_WALL_SECS }: Source): { readonly asked: Asked; readonly notes: readonly string[] } {
  const { budget, seed } = request;
  const own = target.budget;
  const isOwn = budget === undefined || own === undefined || (sameLimits(budget, own, maxSeconds) && !request.isRangeNamed);
  const mode = request.kind === 'sweep' ? 'sweep' : 'search';
  const fitsForm = Number.isSafeInteger(Number(seed));
  const isCut = { trials: mode === 'sweep' && (budget?.max_trials ?? 0) > MAX_TRIALS, seconds: (budget?.wall_secs ?? 0) > maxSeconds };
  const notes = [
    ...(fitsForm ? [] : [seedTooLarge(seed)]),
    ...(budget === undefined ? [NO_LIMITS_STORED] : []),
    ...(budget !== undefined && isCut.trials ? [tooManyTrials(budget.max_trials)] : []),
    ...(budget !== undefined && isCut.seconds ? [tooLong(budget.wall_secs, maxSeconds)] : []),
    ...(isOwn || mode === 'search' || request.isRangeNamed ? [] : [NOW_CHOSEN]),
    ...(target.backend === undefined || target.backend === run.backend ? [] : [otherBackend(run.backend, target.backend)]),
    ...(request.faultsKey === keyOf(target.dhyve?.faults) ? [] : [OTHER_FAULTS]),
  ];
  const asked: Asked = {
    target: run.target,
    mode,
    seedText: fitsForm ? seed : '',
    trialsText: isOwn || mode === 'search' ? '' : String(Math.min(budget.max_trials, MAX_TRIALS)),
    secondsText: isOwn ? '' : String(Math.min(budget.wall_secs, maxSeconds)),
    budget,
  };
  return { asked, notes };
}

/** The limits that count when the fields of the form are empty: the target's own, with what the run had of those without a field. */
export function baseBudget(own: Budget | undefined, asked: Asked | undefined, target: string | undefined, mode: RunMode, maxSeconds = MAX_WALL_SECS): Budget | undefined {
  if (own === undefined || asked?.budget === undefined || asked.target !== target) return own;
  const isSearchAgain = mode === 'search' && asked.mode === 'search';
  return { ...held(own, maxSeconds), max_steps: asked.budget.max_steps, max_trials: isSearchAgain ? asked.budget.max_trials : own.max_trials };
}

/** The form's request with the base limits in it, when no field was filled in and they are not the target's own. */
export function withBase(built: StartFormResult, own: Budget | undefined, base: Budget | undefined, maxSeconds = MAX_WALL_SECS): StartFormResult {
  if (!built.ok || built.body.budget !== undefined || own === undefined || base === undefined || sameLimits(own, base, maxSeconds)) return built;
  return { ok: true, body: { ...built.body, budget: base } };
}
