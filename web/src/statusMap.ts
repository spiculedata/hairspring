import type { PropertyStatus } from './types';
import { CHECK_RESULTS, CHECK_STATUS_LABELS, FINDING_LABELS, NEEDED_FAULTS } from './confirmationWording';
import { REPLAY_DID_NOT_FAIL, REPLAY_FAILED_AGAIN, REPLAY_FAILED_OTHERWISE, REPLAY_NO_ANSWER, UNKNOWN_LABEL, statusLabel } from './wording';

/**
 * The one table from a server status word to the words and colour a person sees. The label is always text; the tone
 * only adds emphasis, and the stylesheet gives each tone its own mark as well. A word the table does not have is a
 * neutral "Unknown", never a tone that reads as a pass.
 *
 * "passed" is not in the run table on purpose: a run's pass word is shown by `runOutcome`, which needs the trial count
 * and the completion before it may say "No failure seen".
 */
export type Tone = 'good' | 'bad' | 'busy' | 'idle' | 'gap' | 'confirm' | 'experiment';

export interface StatusEntry {
  readonly label: string;
  readonly tone: Tone;
}

export { UNKNOWN_LABEL };

const UNKNOWN: StatusEntry = Object.freeze({ label: UNKNOWN_LABEL, tone: 'idle' });

/** Looks `key` up as an own property only, so words such as "constructor" or "__proto__" are unknown, not inherited. */
function lookup(table: Readonly<Record<string, StatusEntry>>, key: string): StatusEntry {
  return Object.hasOwn(table, key) ? table[key] : UNKNOWN;
}

export const RUN_STATES: Readonly<Record<string, StatusEntry>> = Object.freeze({
  queued: { label: 'Queued', tone: 'idle' },
  running: { label: 'Running', tone: 'busy' },
  inconclusive: { label: 'Inconclusive', tone: 'idle' },
  failed: { label: 'Failed', tone: 'bad' },
  error: { label: 'Error', tone: 'bad' },
  cancelled: { label: 'Cancelled', tone: 'idle' },
});

export const PROPERTY_STATUSES: Readonly<Record<PropertyStatus, StatusEntry>> = Object.freeze({
  violation: { label: statusLabel('violation'), tone: 'bad' },
  unmet: { label: statusLabel('unmet'), tone: 'gap' },
  unrated: { label: statusLabel('unrated'), tone: 'idle' },
  pass: { label: statusLabel('pass'), tone: 'good' },
});

/** One replay is one more run of the same steps, so a replay that does not fail is neutral, not a pass. */
export const REPLAY_STATUSES = Object.freeze({
  failedAgain: { label: REPLAY_FAILED_AGAIN, tone: 'bad' },
  didNotFail: { label: REPLAY_DID_NOT_FAIL, tone: 'idle' },
  failedOtherwise: { label: REPLAY_FAILED_OTHERWISE, tone: 'gap' },
  noAnswer: { label: REPLAY_NO_ANSWER, tone: 'gap' },
} satisfies Record<string, StatusEntry>);

export const runStateEntry = (state: string): StatusEntry => lookup(RUN_STATES, state);
export const propertyStatusEntry = (status: string): StatusEntry => lookup(PROPERTY_STATUSES, status);
export type ReplayAnswer = keyof typeof REPLAY_STATUSES;
export const replayEntry = (answer: ReplayAnswer): StatusEntry => REPLAY_STATUSES[answer];

/**
 * Where a failure stands, by the six words the server derives from its stored checks. Only `confirmed` and `verified`
 * take the confirmation tone; every other state, and any word this table does not have, is neutral. None is a pass tone.
 */
export const FINDING_STATES: Readonly<Record<string, StatusEntry>> = Object.freeze({
  candidate: { label: FINDING_LABELS.candidate, tone: 'idle' },
  rerun_repeated: { label: FINDING_LABELS.rerun_repeated, tone: 'idle' },
  confirmed: { label: FINDING_LABELS.confirmed, tone: 'confirm' },
  verified: { label: FINDING_LABELS.verified, tone: 'confirm' },
  not_reproducible: { label: FINDING_LABELS.not_reproducible, tone: 'idle' },
  control_failed: { label: FINDING_LABELS.control_failed, tone: 'idle' },
});

/** One stored check's result. Inconclusive and skipped checks show nothing either way, so they are neutral. */
export const CHECK_STATUSES: Readonly<Record<string, StatusEntry>> = Object.freeze({
  pass: { label: CHECK_STATUS_LABELS.pass, tone: 'good' },
  fail: { label: CHECK_STATUS_LABELS.fail, tone: 'bad' },
  inconclusive: { label: CHECK_STATUS_LABELS.inconclusive, tone: 'idle' },
  skipped: { label: CHECK_STATUS_LABELS.skipped, tone: 'idle' },
});

export const findingEntry = (status: string): StatusEntry => lookup(FINDING_STATES, status);
/**
 * A check that made the failure come back is no good news, and one that did not is no bad news: both are said in words, without a pass or fail colour.
 * Which faults the failure needs says nothing of whether it comes back, so its answer is neutral.
 */
export function checkStatusEntry(status: string, kind = ''): StatusEntry {
  const words = Object.hasOwn(CHECK_RESULTS, kind) ? CHECK_RESULTS[kind] : undefined;
  const label = words !== undefined && Object.hasOwn(words, status) ? words[status] : undefined;
  if (label === undefined) return lookup(CHECK_STATUSES, status);
  return { label, tone: status === 'pass' && kind !== 'fixed_control' && kind !== NEEDED_FAULTS ? 'confirm' : 'idle' };
}

/**
 * What a worker is doing, by the three words the server works out. Busy takes the live tone, a worker that has gone
 * quiet takes the caution tone, and a word this table does not have is a neutral "Unknown".
 */
export const WORKER_STATES: Readonly<Record<string, StatusEntry>> = Object.freeze({
  busy: { label: 'Busy', tone: 'busy' },
  idle: { label: 'Idle', tone: 'idle' },
  not_seen_recently: { label: 'Not seen recently', tone: 'gap' },
});

export const workerStateEntry = (state: string): StatusEntry => lookup(WORKER_STATES, state);

/** The administrator-set trust flag. An untrusted worker's data is shown labelled, so it takes the caution tone. */
export const workerTrustEntry = (trusted: boolean): StatusEntry =>
  trusted ? { label: 'Trusted', tone: 'good' } : { label: 'Untrusted', tone: 'gap' };
