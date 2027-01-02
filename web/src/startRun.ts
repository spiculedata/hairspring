import { ApiError } from './api';
import { formatSeedInput } from './format';
import type { Budget, Target } from './types';
import { formatCount } from './wording';

/** The limits the server clamps a run's budget to (`Budget::clamp` in hairspring-engine). The form refuses past them. */
export const MAX_TRIALS = 10_000;
export const MAX_STEPS = 50_000_000;
/** The time limit of a server that does not say its own (`longestRunSecs`), and of one that was started without another. */
export const MAX_WALL_SECS = 600;

export type RunMode = 'search' | 'sweep';

/** `POST /api/runs` for one seed again, with the target's faults left out. */
export interface StartWithoutFaults {
  readonly target: string;
  readonly seed: number;
  readonly without_faults: true;
  /** The target's own limits when it is left out. The server runs one trial in any case. */
  readonly budget?: Budget;
}

/** The body of `POST /api/runs`. `budget`, when sent, replaces the target's budget whole. */
export interface StartRunBody {
  readonly target: string;
  readonly seed?: number;
  readonly mode: RunMode;
  readonly budget?: Budget;
}

export interface StartFormInput {
  readonly target: Target;
  readonly mode: RunMode;
  readonly seedText: string;
  /** Only read for a sweep. */
  readonly trialsText: string;
  readonly secondsText: string;
  /** The longest time limit this server gives a run. */
  readonly maxSeconds?: number;
}

export interface StartFormErrors {
  readonly seed?: string;
  readonly trials?: string;
  readonly seconds?: string;
}

export type StartFormResult = { readonly ok: true; readonly body: StartRunBody } | { readonly ok: false; readonly errors: StartFormErrors };

export const TRIALS_NOT_WHOLE = 'Trials must be a whole number';
export const TRIALS_OUT_OF_RANGE = 'Trials must be between 1 and 10,000';
export const SECONDS_NOT_WHOLE = 'The time limit must be a whole number of seconds';
export const secondsOutOfRange = (max: number): string => `The time limit must be between 1 and ${formatCount(max)} seconds`;

type LimitParse = { readonly ok: true; readonly value: number | undefined } | { readonly ok: false; readonly message: string };

function parseLimit(text: string, max: number, notWhole: string, outOfRange: string): LimitParse {
  const t = text.trim();
  if (t === '') return { ok: true, value: undefined };
  if (!/^(0|[1-9]\d*)$/.test(t)) return { ok: false, message: notWhole };
  const n = Number(t);
  return n >= 1 && n <= max ? { ok: true, value: n } : { ok: false, message: outOfRange };
}

const parseTrials = (text: string): LimitParse => parseLimit(text, MAX_TRIALS, TRIALS_NOT_WHOLE, TRIALS_OUT_OF_RANGE);
export const parseSeconds = (text: string, max: number = MAX_WALL_SECS): LimitParse => parseLimit(text, max, SECONDS_NOT_WHOLE, secondsOutOfRange(max));

/** The seeds a sweep of `trials` runs from the seed as typed; undefined when either is not known. */
export function seedRangeText(seedText: string, trials: number | undefined): string | undefined {
  const seed = formatSeedInput(seedText);
  if (!seed.ok || seed.value === undefined || trials === undefined || trials < 1) return undefined;
  const last = seed.value + (trials - 1);
  if (!Number.isSafeInteger(last)) return undefined;
  return trials === 1 ? `Seed ${seed.value} only` : `Seeds ${seed.value} to ${last}`;
}

/** The budget the server will hold a run to (none when the server did not send the target's): the target's, with the chosen trials for a sweep and the chosen time limit, within the server's caps. */
export function enforcedBudget(budget: Budget | undefined, mode: RunMode, trials?: number, seconds?: number, maxSeconds: number = MAX_WALL_SECS): Budget | undefined {
  if (budget === undefined) return undefined;
  return {
    max_steps: Math.min(budget.max_steps, MAX_STEPS),
    max_trials: Math.min(mode === 'sweep' && trials !== undefined ? trials : budget.max_trials, MAX_TRIALS),
    wall_secs: Math.min(seconds ?? budget.wall_secs, maxSeconds),
  };
}

/**
 * The request for the form as filled in, or the error of each field that is wrong. A budget is sent only when
 * trials (for a sweep) or a time limit is given, and then as a whole: the server replaces the target's budget with what it is sent, filling any
 * missing field with its default, so sending trials alone would change the steps and seconds too. A target the server
 * sent without a budget gets none from the form either.
 */
export function buildStartRun({ target, mode, seedText, trialsText, secondsText, maxSeconds }: StartFormInput): StartFormResult {
  const seed = formatSeedInput(seedText);
  const trials = mode === 'sweep' ? parseTrials(trialsText) : ({ ok: true, value: undefined } as const);
  const seconds = parseSeconds(secondsText, maxSeconds);
  if (!seed.ok || !trials.ok || !seconds.ok) {
    return {
      ok: false,
      errors: {
        ...(seed.ok ? {} : { seed: seed.message }),
        ...(trials.ok ? {} : { trials: trials.message }),
        ...(seconds.ok ? {} : { seconds: seconds.message }),
      },
    };
  }
  const limits = {
    ...(trials.value === undefined ? {} : { max_trials: trials.value }),
    ...(seconds.value === undefined ? {} : { wall_secs: seconds.value }),
  };
  return {
    ok: true,
    body: {
      target: target.name,
      ...(seed.value === undefined ? {} : { seed: seed.value }),
      mode,
      ...(Object.keys(limits).length === 0 || target.budget === undefined ? {} : { budget: { ...target.budget, ...limits } }),
    },
  };
}

/** Why a start failed, by cause, in words that say what the reader can do. The server's own reason is quoted, never replaced. */
export function startErrorText(e: unknown): string {
  if (!(e instanceof ApiError)) return `Could not reach the server: ${e instanceof Error ? e.message : String(e)}.`;
  if (e.status === 401) return 'The server did not accept the token, so this browser cannot start runs. Enter a token that can.';
  if (e.status === 403) return `This token cannot start runs. The server says: ${e.message}.`;
  if (e.status === 429) return `The server is limiting requests: ${e.message}.`;
  if (e.status >= 500) return `The server failed to start the run: ${e.message}.`;
  return `The server did not accept this run: ${e.message}.`;
}
