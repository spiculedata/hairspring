import { againText, REST_OF_RERUNS } from '../failureText';

/**
 * The first two sentences of the page of one failure or trial: what happened, and the most important thing it does not show.
 * Each limit holds for what the server says of the failure now. None says how often something fails.
 */
const NOT_HOW_OFTEN = 'This does not say how often it fails.';
const ONE_SEED = 'This is one seed that failed';

/** Of a failed trial whose checks gave an answer, by where they put it. The meanings are those of FINDING_MEANINGS in confirmationWording.ts. */
export const CHECKED_LIMITS: Readonly<Record<string, string>> = Object.freeze({
  rerun_repeated: `The reruns repeat it, but no replay of its bundle has yet. ${NOT_HOW_OFTEN}`,
  confirmed: `The reruns repeat it, and so does the replay of its bundle. ${NOT_HOW_OFTEN}`,
  verified: `Confirmed, and the strict verify agrees. ${NOT_HOW_OFTEN}`,
  not_reproducible: 'A rerun or the replay did not repeat it on the environment it was recorded in. This does not show that it is fixed.',
  control_failed: `The reruns repeat it, but the fixed build still fails at this seed. ${NOT_HOW_OFTEN}`,
});
/** The server can leave a failure a candidate although a check repeated it, when another one gave no answer or saw another failure. */
const CHECKED_BUT_CANDIDATE = 'A stored check repeated it, but the checks together do not confirm it.';

/** Of a candidate. A run can have rerun it itself before it stored it: then that is said first. */
export function candidateLimit(reruns: { same: number; of: number } | undefined, isRepeated = false): string {
  if (reruns === undefined) return isRepeated ? `${ONE_SEED}. ${CHECKED_BUT_CANDIDATE} ${NOT_HOW_OFTEN}` : `${ONE_SEED}, and no stored check has repeated it. ${NOT_HOW_OFTEN}`;
  const isAll = reruns.same >= reruns.of;
  const count = `${ONE_SEED}. In its own run it ${againText(reruns.same, reruns.of)}`;
  if (isRepeated) return `${count}. ${isAll ? '' : `${REST_OF_RERUNS} `}${CHECKED_BUT_CANDIDATE} ${NOT_HOW_OFTEN}`;
  return `${count}${isAll ? '; no' : `. ${REST_OF_RERUNS} No`} stored check has repeated it. ${NOT_HOW_OFTEN}`;
}
export const NO_CHECKS_LIMIT = `${ONE_SEED}, and there are no confirmation checks for it. ${NOT_HOW_OFTEN}`;
/** Where the failure stands is not known, or no failure is stored. */
export const FAILED_LIMIT = `${ONE_SEED}. ${NOT_HOW_OFTEN}`;
export const DID_NOT_FAIL_LIMIT = 'This is one trial with one seed. It does not show that the target cannot fail.';
export const NO_ANSWER_LIMIT = 'This trial has no clear result: it counts neither as a failure nor as a pass.';
export const FAILURE_SEEN_LIMIT = 'A property failed in this trial, but the trial has no clear result: it is not counted as a failure.';
export const TIMED_OUT_HINT = 'It was stopped before it ended. If it needs longer, raise trial_timeout_secs of the target.';

export const MORE_SUMMARY = 'More about what this page shows and does not show';
export const RECORDED_NOTE = 'The output and the events were recorded when the trial ran, for this one seed. Opening this page runs nothing.';
export const DEGRADED_NOTE = 'degraded: part of its property report is missing or does not fit';
export const storedFailureTitle = (target: string): string => `${target}: a stored failure`;
