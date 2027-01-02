/**
 * Plain-text summaries for pasting into an issue or a message. They are built from the server's own figures and names,
 * and from the two pieces of program text that say what failed, the message and the property id. Each is escaped, cut to one
 * line, and written as Markdown code. A message can quote a line that the program printed; nothing else of its output goes
 * in, and no step, no witness value and no bundle: a summary is shared further than the page it came from.
 */
import { FINDING_LABELS } from '../confirmationWording';
import { failureText, rerunsMark } from '../failureText';
import { escapeGuest } from '../guest/escape';
import type { TrialRow } from '../trial/types';
import type { FailureSummary } from '../types';
import { trialTitle } from '../wording';
import { codeSpan } from './markdown';

/** Characters of any one name that a summary carries. */
const NAME_CHARS = 160;
/** Characters of a message: what one line of an issue can hold. */
const MESSAGE_CHARS = 300;

/** `text` with control, bidi and format characters written out, cut to `max` characters. */
function safe(text: string, max: number = NAME_CHARS): string {
  const { segments, truncated } = escapeGuest(text, max);
  return `${segments.map((s) => s.text).join('')}${truncated ? '…' : ''}`;
}

/** What failed, in the program's or the backend's words; nothing when there are none. */
function failedLine(what: string, mark?: string): string | undefined {
  if (what.trim() === '') return undefined;
  return `What failed: ${codeSpan(safe(what, MESSAGE_CHARS))}${mark === undefined ? '' : ` ${mark}`}`;
}

/** The line for a stored failure, whose message can have the frame of the backend. A trial's own reason has none: a count in it is the program's. */
function storedFailureLine(message: string, isFramed?: boolean): string | undefined {
  const text = failureText(message, isFramed);
  return failedLine(text.what, rerunsMark(text));
}

export interface TrialSummaryInput {
  readonly runId: string;
  readonly target?: string;
  readonly trial: TrialRow;
  readonly link: string;
  /** What the run says about how it ended, when it could be loaded. */
  readonly completionLabel: string | undefined;
  readonly stoppedAtFirstFailure: boolean;
}

/** A program that reports no properties has none to count, so a 0 would read as "nothing failed". */
function failingLine(trial: TrialRow): string | undefined {
  if (trial.digest_unreadable) return 'Failing properties: not known (the stored digest could not be read)';
  return trial.failing_count === 0 ? undefined : `Failing properties: ${trial.failing_count}`;
}

/** What to paste about one trial: which seed failed, where to look, and what the run did and did not establish. */
export function trialSummary({ runId, target, trial, link, completionLabel, stoppedAtFirstFailure }: TrialSummaryInput): string {
  const firstId = trial.guest.failing_ids[0];
  return [
    `${trialTitle(trial.verdict, safe(trial.seed))}`,
    trial.verdict === 'violation' ? failedLine(trial.guest.reason) : undefined,
    target === undefined ? undefined : `Target: ${safe(target)}`,
    `Run: ${safe(runId)}`,
    `Trial: ${trial.seq}`,
    failingLine(trial),
    firstId === undefined ? undefined : `First failing property: ${codeSpan(safe(firstId))}`,
    completionLabel === undefined ? undefined : `Run state: ${safe(completionLabel)}`,
    stoppedAtFirstFailure ? 'This run stopped at its first failure; one failing seed is not a rate.' : undefined,
    `Link: ${link}`,
  ]
    .filter((line): line is string => line !== undefined)
    .join('\n');
}

export interface FailureSummaryInput {
  readonly record: FailureSummary;
  /** The seed of its bundle, when it is known. */
  readonly seed?: string;
  /** Where it stands now, as the server has it; the record's own is from when the page was loaded. */
  readonly finding?: string;
  /** The number of its trial in the run, when the run kept it. */
  readonly seq?: number;
  /** False for a backend whose record counts something else than steps. */
  readonly hasSteps?: boolean;
  /** False for a backend that writes no count of reruns round a message: then nothing is read out of it. */
  readonly isFramed?: boolean;
  readonly link: string;
}

/** What to paste about one stored failure: what failed, where, and where it stands, as the server states it. */
export function failureSummary({ record, seed, finding = record.finding?.status, seq, hasSteps = true, isFramed, link }: FailureSummaryInput): string {
  const standing = finding === undefined ? undefined : FINDING_LABELS[finding];
  return [
    'Hairspring failure',
    storedFailureLine(record.message, isFramed),
    seed === undefined ? undefined : `Seed: ${safe(seed)}`,
    `Target: ${safe(record.target)}`,
    `Run: ${safe(record.run_id)}`,
    seq === undefined ? undefined : `Trial: ${seq}`,
    `Failure: ${safe(record.id)}`,
    hasSteps && record.shrunk_len > 0 ? `Shortest failing steps: ${record.shrunk_len} (from ${record.original_len})` : undefined,
    standing === undefined ? undefined : `Confirmation: ${standing}`,
    `Bundle hash: ${safe(record.bundle_hash)}`,
    `Link: ${link}`,
  ]
    .filter((line): line is string => line !== undefined)
    .join('\n');
}
