import { failureText, headline } from '../failureText';
import type { FailureSummary } from '../types';
import type { RunContext } from '../trial/runContext';
import type { TrialRow } from '../trial/types';
import { rankedCaveats } from '../trial/caveats';
import { trialTitle } from '../wording';
import * as w from './answerWording';

export interface AnswerInput {
  /** Left out while it loads, and when the server kept no row of it. */
  readonly trial?: TrialRow;
  readonly record?: FailureSummary;
  readonly seed?: string;
  readonly target?: string;
  /** Where the failure stands, in the server's word. */
  readonly finding?: string;
  /** The server says that failures of this target have no checks to run, and none is stored. */
  readonly hasNoChecks?: boolean;
  /** Whether a stored check repeated the failure; undefined until the checks are known. */
  readonly isRepeated?: boolean;
  /** False where the backend writes no frame round a message: then the message is the program's text, and nothing is read out of it. */
  readonly isFramed?: boolean;
  readonly context?: RunContext;
  /** The trial has a property that failed, whatever its verdict. */
  readonly hasFailing?: boolean;
  /** The property list was too large to keep. */
  readonly truncated?: boolean;
}

/** What the page says before anything else. `message` and `how` are untrusted text. */
export interface Answer {
  readonly title: string;
  readonly failed: boolean;
  readonly message?: string;
  readonly how?: string;
  readonly limit: string;
  /** What to do about a trial that was stopped. */
  readonly hint?: string;
  readonly more: readonly string[];
}

function titleOf({ trial, seed = trial?.seed, target }: AnswerInput): string {
  if (seed === undefined) return w.storedFailureTitle(target ?? 'Hairspring');
  const title = trialTitle(trial?.verdict ?? 'violation', seed);
  return target === undefined ? title : `${target}: ${title.charAt(0).toLowerCase()}${title.slice(1)}`;
}

/** The checks that are stored decide; what is said of them is never more than where the server puts the failure. */
function failedLimit({ finding, hasNoChecks, isRepeated }: AnswerInput, reruns: { same: number; of: number } | undefined): string {
  if (finding !== undefined && Object.hasOwn(w.CHECKED_LIMITS, finding)) return w.CHECKED_LIMITS[finding];
  if (hasNoChecks === true) return w.NO_CHECKS_LIMIT;
  return finding === 'candidate' && isRepeated !== undefined ? w.candidateLimit(reruns, isRepeated) : w.FAILED_LIMIT;
}

function limitOf(input: AnswerInput, verdict: string, reruns: { same: number; of: number } | undefined): string {
  if (verdict === 'violation') return failedLimit(input, reruns);
  if (verdict === 'pass') return w.DID_NOT_FAIL_LIMIT;
  return input.hasFailing === true ? w.FAILURE_SEEN_LIMIT : w.NO_ANSWER_LIMIT;
}

/** The answer of the page, from the trial's row, the stored failure or both: a stored failure is always one of a trial that failed. */
export function answerOf(input: AnswerInput): Answer {
  const { trial, record, context, truncated = false } = input;
  const verdict = trial?.verdict ?? 'violation';
  // Only a stored message has the frame of its backend. A trial's own reason is the program's text, so nothing is read out of it.
  const stored = record === undefined ? undefined : failureText(record.message, input.isFramed);
  const what = headline(stored?.what ?? trial?.guest.reason ?? '');
  const caveats = rankedCaveats({ stoppedAtFirstFailure: context?.stoppedAtFirstFailure === true, truncated });
  const limit = limitOf(input, verdict, stored?.reruns);
  // The count of the reruns is a fact of its own unless the limit has just said it.
  const isSaid = stored?.reruns !== undefined && stored.saysMore !== true && limit === w.candidateLimit(stored.reruns, input.isRepeated);
  return {
    title: titleOf(input),
    failed: verdict === 'violation',
    ...(what === '' ? {} : { message: what }),
    ...(stored?.how === undefined || isSaid ? {} : { how: stored.how }),
    limit,
    ...(verdict !== 'violation' && verdict !== 'pass' && verdict !== 'cut' && trial?.timed_out === true ? { hint: w.TIMED_OUT_HINT } : {}),
    more: caveats.length === 0 ? [] : [w.RECORDED_NOTE, ...caveats],
  };
}
