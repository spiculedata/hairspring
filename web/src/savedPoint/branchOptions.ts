/** The two fields of the branch form that can be left empty: the first seed and the time limit. */
import { SEED_NOT_VALID, seedFromText } from '../seedText';
import { MAX_WALL_SECS, parseSeconds } from '../startRun';
import { formatCount } from '../wording';

export interface OptionInput {
  readonly firstSeed: string;
  readonly seconds: string;
}
export type OptionField = keyof OptionInput;

export const NO_OPTIONS: OptionInput = { firstSeed: '', seconds: '' };
export const FIRST_SEED_LABEL = 'First seed (optional)';
export const FIRST_SEED_HINT = 'The seeds after it follow in order. Leave it empty for a random one. The trial’s own seed cannot be among them: it would only repeat the trial.';
export const secondsLabel = (max: number): string => `Time limit in seconds (1 to ${formatCount(max)}, optional)`;
export const SECONDS_HINT = 'For the new seeds only: the trial is repeated before this time begins. Leave it empty for the target’s own limit.';

interface ReadOptions {
  /** What to send of them; undefined when one is wrong. */
  readonly body?: { readonly first_seed?: string; readonly wall_secs?: number };
  readonly errors: Partial<Record<OptionField, string>>;
}

/** `maxSeconds` is the longest time limit this server gives a run. */
export function readOptions(input: OptionInput, maxSeconds = MAX_WALL_SECS): ReadOptions {
  const seed = seedFromText(input.firstSeed);
  const isSeedWrong = seed === undefined && input.firstSeed.trim() !== '';
  const seconds = parseSeconds(input.seconds, maxSeconds);
  if (isSeedWrong || !seconds.ok) {
    return { errors: { ...(isSeedWrong ? { firstSeed: SEED_NOT_VALID } : {}), ...(seconds.ok ? {} : { seconds: seconds.message }) } };
  }
  return { body: { ...(seed === undefined ? {} : { first_seed: seed }), ...(seconds.value === undefined ? {} : { wall_secs: seconds.value }) }, errors: {} };
}
