import { formatCount } from './wording';

/**
 * Words for a failure's finding and its stored checks. The state and check names are the server's own
 * (`hairspring-engine` `confirm::state`, served by `GET /api/failures/{id}/checks`); the meanings are the table under
 * "The finding" in docs/determinism.md and the text `hairspring confirm` prints. Nothing here is a rate, and nothing
 * says a failure is fixed.
 */

/** The rungs of the ladder, lowest first. `not_reproducible` and `control_failed` are ends, not rungs. */
export const LADDER_RUNGS = ['candidate', 'rerun_repeated', 'confirmed', 'verified'] as const;
export const LADDER_ENDS = ['not_reproducible', 'control_failed'] as const;

export const FINDING_LABELS: Readonly<Record<string, string>> = Object.freeze({
  candidate: 'Candidate',
  rerun_repeated: 'Rerun repeated',
  confirmed: 'Confirmed',
  verified: 'Verified',
  not_reproducible: 'Not reproducible',
  control_failed: 'Control failed',
});

export const FINDING_MEANINGS: Readonly<Record<string, string>> = Object.freeze({
  candidate: 'No check has repeated the failure.',
  rerun_repeated: 'The reruns repeat the failure; no replay of the bundle has yet.',
  confirmed: 'The reruns repeat the failure, and so does the replay of its bundle.',
  verified: 'Confirmed, and the strict verify agrees.',
  not_reproducible: 'A rerun or the replay did not repeat the failure on the environment it was recorded in.',
  control_failed: 'The reruns repeat the failure, but the fixed build still fails at this seed.',
});

/** The line that opens to how the state is worked out. */
export const LADDER_SUMMARY = 'How this is worked out';
export const COMMAND_SUMMARY = 'Confirm it from a terminal';
export const checksLinkText = (n: number): string => (n === 1 ? 'See the one stored check' : `See the ${formatCount(n)} stored checks`);

/** What each rung takes. It says nothing of this failure, so it holds for a rung that is reached and for one that is not. */
export const RUNG_TAKES: Readonly<Record<(typeof LADDER_RUNGS)[number], string>> = Object.freeze({
  candidate: 'A run stored the failure.',
  rerun_repeated: 'The reruns of its seed fail again.',
  confirmed: 'The replay of its bundle fails again too.',
  verified: 'The strict verify agrees too.',
});

export const LADDER_HEADING = 'Confirmation';
export const LADDER_NOTE =
  'The server works out where a failure stands from the checks stored for it, using one confirmation. None of the states says the failure is fixed.';
export const CURRENT_MARK = 'Current';
export const REACHED_MARK = 'Reached';
export const NOT_REACHED_MARK = 'Not reached';
export const END_NOTE = 'This state is an end of the ladder, not a rung.';
export const ENVIRONMENT_PINNED = 'Environment pinned';
export const ENVIRONMENT_NOT_PINNED = 'Environment not pinned';
export const UNKNOWN_FINDING_TEXT = 'The server reported a state this page has no wording for. It is shown as sent:';

// ---- Checks ----

export const CHECK_KIND_LABELS: Readonly<Record<string, string>> = Object.freeze({
  same_seed_rerun: 'Same-seed rerun',
  bundle_replay: 'Bundle replay',
  fixed_control: 'Fixed control',
  strict_verify: 'Strict verify',
  needed_faults: 'Needed faults',
});

export const CHECK_STATUS_LABELS: Readonly<Record<string, string>> = Object.freeze({
  pass: 'Pass',
  fail: 'Fail',
  inconclusive: 'Inconclusive',
  skipped: 'Skipped',
});

const FAILED_AGAIN = { pass: 'Failed again', fail: 'Did not fail in the same way' } as const;
/** What a check showed of this failure, by its kind. The server's own word, pass or fail, says whether the check went as hoped, and is in the tooltip. */
export const CHECK_RESULTS: Readonly<Record<string, Readonly<Partial<Record<string, string>>>>> = Object.freeze({
  same_seed_rerun: FAILED_AGAIN,
  bundle_replay: FAILED_AGAIN,
  fixed_control: { pass: 'Fixed build did not fail', fail: 'Fixed build still fails' },
  strict_verify: { pass: 'Agrees with the recording', fail: 'Does not agree' },
  // Never stored as a fail.
  needed_faults: { pass: 'Answered', inconclusive: 'No full answer' },
});
export const NEEDED_FAULTS = 'needed_faults';
const COUNT_WORDS: Readonly<Record<string, readonly [string, string]>> = Object.freeze({
  same_seed_rerun: ['failed in the same way', 'did not'],
  bundle_replay: ['failed in the same way', 'did not'],
  fixed_control: ['did not fail', 'failed'],
});

export const CHECKS_SUMMARY = 'What each result means';
export const CHECKS_HEADING = 'Checks';
export const CHECKS_NOTE =
  'The same-seed rerun and the bundle replay say whether the failure came back in the same way. The strict verify agrees when the result file says verified with bitwise parity and a matched verdict, and the verify run failed the way the recording did. The fixed control runs the fixed build at the same seed. The needed faults are answered when the runs show which faults this trial did not fail in the same way without, or that it failed in the same way with none. That is not a cause, and it does not change the finding. Inconclusive and Skipped show nothing either way. No full answer means that the runs did not settle it; the details can still name faults with which the seed failed in the same way. A claim uses only checks from trusted runners.';
export const UNTRUSTED_COUNTED_NOTE = 'Some checks counted here came from runners that are not trusted.';
export const TABLE_CAPTION = 'Stored checks for this failure';
export const OTHER_CONFIRMATION_NOTE =
  'The finding is worked out from one confirmation. Checks from other confirmations are listed but do not count towards it.';
export const NO_ANSWER_TEXT = 'The latest confirmation changed nothing: some or all of its checks were inconclusive.';
export const NO_ANSWER_KEEPS_TEXT = 'The state above comes from an earlier confirmation.';
export const ENVIRONMENT_DIFFERS_NOTE = 'inconclusive: environment differs from the recording; this does not show the bug is fixed';
export const ENV_DIFFERS = 'Environment differs from the recording';
export const ENV_MATCHES = 'Environment matches the recording';
export const ENV_NOT_REPORTED = 'Not reported';

export const NO_CHECKS_TEXT = 'No checks recorded. This failure has not been confirmed.';
export const NO_CHECKS_HINT = 'To record checks, run the command below. It needs Hermit, which runs on Linux on x86-64.';
/** For a backend that states its own limit: its confirmation takes minutes, and it is not Hermit. */
export const NO_CHECKS_HINT_SLOW = "To record checks, run the command below on the machine that runs this target's backend. It takes minutes.";
const FAILURE_ID = /^fail_[0-9a-f]{16}$/;
/** The command to record checks. An id not in the server's format is replaced by a placeholder, never echoed. */
export const noChecksCommand = (failureId: string): string => `hairspring confirm ${FAILURE_ID.test(failureId) ? failureId : '<failure id>'}`;

/** How many runs of a check ended which way, in the words of its kind; in the server's words for a kind this page does not know. */
export function countsText(c: { passed: number; failed: number; inconclusive: number }, kind = ''): string {
  // A run that did not fail is an answer as well, so none of these counts as failed.
  if (kind === NEEDED_FAULTS) return `${formatCount(c.passed)} gave an answer, ${formatCount(c.inconclusive)} gave none`;
  const words = Object.hasOwn(COUNT_WORDS, kind) ? COUNT_WORDS[kind] : undefined;
  if (words !== undefined) return `${formatCount(c.passed)} ${words[0]}, ${formatCount(c.failed)} ${words[1]}, ${formatCount(c.inconclusive)} gave no answer`;
  return `${formatCount(c.passed)} passed, ${formatCount(c.failed)} failed, ${formatCount(c.inconclusive)} inconclusive`;
}

// ---- Running a confirmation from the page (only when the server says this caller may) ----

export const RUN_CONFIRMATION = 'Run confirmation';
export const CONFIRM_STEP_TITLE = 'Run a confirmation on the server?';
export const START_CONFIRMATION = 'Start confirmation';
export const NOT_NOW = 'Not now';
export const STARTING_CONFIRMATION = 'Starting…';

/** What a confirmation costs, in the server's own bound. The checks it stores are trusted and can move the finding either way. */
export const confirmStepText = (wallSecs: number): string =>
  `This runs on the server for up to ${formatCount(wallSecs)} seconds. It reruns the failing target and replays its bundle there, which uses the server's machine time. The checks it stores are recorded as from a trusted runner, and they can move where this failure stands in either direction.`;

export const runningText = (wallSecs: number): string =>
  `Running on the server, for up to ${formatCount(wallSecs)} seconds. This page checks every few seconds and shows the checks when they are stored.`;

export const FINISHED_TEXT = 'The confirmation has finished. The state and the checks on this page are what the server stored.';

/** Said when the server refused with 429: it is running as many as it allows, and when to try again. */
export const busyText = (retryAfterMs: number | undefined): string =>
  `The server is already running as many confirmations as it allows. ${
    retryAfterMs === undefined ? 'Try again shortly.' : `Try again in about ${Math.max(1, Math.ceil(retryAfterMs / 1000))} seconds.`
  }`;
