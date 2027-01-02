import { DETAIL_TRUNCATED_NOTE, NOT_A_RATE_TEXT, STOPPED_TRIAL_NOTE } from '../wording';

export interface CaveatFacts {
  readonly stoppedAtFirstFailure: boolean;
  /** A detail record was kept but its property list was left out for size. */
  readonly truncated: boolean;
}

/**
 * The caveats that apply to this trial, most important first: what changes how the result may be read comes before what
 * only limits what is shown. They stand behind the line under the answer. What makes the trial itself less sure (an unverified
 * worker, a damaged report, a schedule that its own measuring changed) is a warning and always in the open (TrialView).
 */
export function rankedCaveats(f: CaveatFacts): readonly string[] {
  return [
    f.stoppedAtFirstFailure ? `${STOPPED_TRIAL_NOTE} (${NOT_A_RATE_TEXT})` : undefined,
    f.truncated ? DETAIL_TRUNCATED_NOTE : undefined,
  ].filter((c): c is string => c !== undefined);
}
