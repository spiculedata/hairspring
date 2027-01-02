import { FINDING_STATUSES, type Excluded, FindingStatus, RateCellData, RunCompletion, SweepSummary } from '../types';
import { excludedText, rateText } from '../wording';
import * as w from './runPanelWording';

/** Everything the panel may say is built from these server fields. Nothing else is read. */
export interface RunPanelInput {
  /** `run.state` as sent. */
  readonly state: string;
  /** `run.trials`. */
  readonly trials: number;
  /** The property page's `header.completion`; absent until the page has loaded. */
  readonly completion: RunCompletion | undefined;
  /** The property page's `header.completion_label`, the server's own words. */
  readonly completionLabel?: string;
  /** `GET /api/runs/{id}` `sweep`: absent for a search, a live run and a sweep the server withholds a summary for. */
  readonly sweep?: SweepSummary;
  readonly sweepPartial: boolean;
  /** Failure records the run holds. */
  readonly failureCount: number;
  /** `properties.first_failing_seed`. */
  readonly firstFailingSeed?: string | null;
  /** The seed of a stored failure, where the server says it. It need not be the first that failed. */
  readonly storedSeed?: string;
  /** The rate cell of the failed property, given only when the loaded page holds the one failed property in full. */
  readonly failedRates: readonly RateCellData[];
  /** `counts_by_status.violation` of the property page, when it has loaded. */
  readonly failedPropertyCount?: number;
  /** Each failure's finding status; `undefined` where the server did not send one. */
  readonly findings: ReadonlyArray<FindingStatus | undefined>;
  readonly excluded?: Excluded;
  readonly ingestIncomplete?: boolean;
  readonly unverifiedWorkerData?: boolean;
}

export interface RunPanelModel {
  /** What stands first: a failure before anything else, then the counts, and trials without a clear result where they are many of them. */
  readonly answer: readonly string[];
  /** The limits that are never behind a line that opens, the most important one first. */
  readonly limits: readonly string[];
  readonly shows: readonly string[];
  readonly doesNotShow: readonly string[];
}

type Sentences = Pick<RunPanelModel, 'shows' | 'doesNotShow'>;

const LIVE_STATES = new Set(['queued', 'running']);
/** How a run that was cut off ended, by its state. */
const CUT_OFF: Readonly<Record<string, string>> = { error: w.ERROR_SHOWS, cancelled: w.CANCELLED_SHOWS };
const FINISHED_STATES = new Set(['passed', 'inconclusive', 'failed']);
const CONFIRMED: ReadonlySet<string> = new Set<FindingStatus>(['confirmed', 'verified']);
const KNOWN_FINDINGS: ReadonlySet<string> = new Set<string>(FINDING_STATUSES);

const only = (lines: ReadonlyArray<string | undefined>): string[] => lines.filter((l): l is string => l !== undefined);

function isLive({ state, completion }: RunPanelInput): boolean {
  return LIVE_STATES.has(state) || completion?.kind === 'running';
}

/** The run ended short of its plan, or the server marks its data incomplete: figures are counts only. */
function isStoppedEarly(i: RunPanelInput): boolean {
  if (i.sweepPartial || i.ingestIncomplete === true) return true;
  switch (i.completion?.kind) {
    case 'aborted':
    case 'ended_early':
    case 'digest_allowance_used_up':
    case 'rows_refused':
      return true;
    case 'time_or_step_limited':
      return i.completion.trials_budget > 0 && i.completion.trials_run < i.completion.trials_budget;
    default:
      return false;
  }
}

function hasFailure(i: RunPanelInput): boolean {
  return i.failureCount > 0 || Boolean(i.firstFailingSeed) || i.state === 'failed' || i.completion?.kind === 'stopped_at_first_failure';
}

function failureLines(i: RunPanelInput): string[] {
  if (i.firstFailingSeed) return [w.failureSeed(i.firstFailingSeed)];
  if (i.failureCount > 0) return [w.failureRecords(i.failureCount)];
  return [i.completion?.kind === 'stopped_at_first_failure' ? w.STOPPED_AT_FIRST_FAILURE_SHOWS : w.MARKED_FAILED_SHOWS];
}

function earlyResult(i: RunPanelInput): Sentences | undefined {
  const failed = hasFailure(i) || (i.sweep?.violations ?? 0) > 0;
  if (isLive(i)) return failed ? { shows: [w.LIVE_FAILED_SHOWS], doesNotShow: [w.LIVE_FAILED_NOT] } : { shows: [w.LIVE_SHOWS], doesNotShow: [w.LIVE_NOT] };
  if (Object.hasOwn(CUT_OFF, i.state)) {
    const counts = i.sweep ? w.sweepPartialCounts(i.sweep.trials, i.sweep.violations) : w.trialsRanBeforeStop(i.trials);
    return {
      shows: only([CUT_OFF[i.state], (i.sweep?.trials ?? i.trials) > 0 ? counts : undefined, ...(i.failureCount > 0 ? [w.failureRecords(i.failureCount)] : failed && !i.sweep?.violations ? failureLines(i) : [])]),
      doesNotShow: only([failed ? w.UNFINISHED_FAILED_NOT : w.UNFINISHED_NOT, i.sweepPartial ? w.SWEEP_PARTIAL_RATE_NOT : undefined]),
    };
  }
  if (!FINISHED_STATES.has(i.state)) return { shows: [w.UNKNOWN_STATE_SHOWS], doesNotShow: [w.UNKNOWN_STATE_NOT] };
  if ((i.sweep?.trials ?? i.trials) === 0 && i.failureCount === 0) return { shows: [w.ZERO_SHOWS], doesNotShow: [w.ZERO_NOT] };
  return undefined;
}

function rateLines(i: RunPanelInput): string[] {
  if ((i.failedPropertyCount ?? 0) > 1) return [w.severalRates(i.failedPropertyCount ?? 0)];
  return i.failedRates.length === 1 ? [w.rateForTrialsRun(rateText(i.failedRates[0]))] : [];
}

/** A sweep the server gave a summary for, that ran to its plan: the one case a rate may be stated. */
function sweepWithSummary(i: RunPanelInput, s: SweepSummary): Sentences {
  const rated = s.passes + s.violations;
  const apart = w.notInAnyRate(s);
  if (rated === 0) return { shows: [w.sweepNothingRated(s.trials)], doesNotShow: only([w.SWEEP_NOTHING_RATED_NOT, apart]) };
  if (s.violations === 0) {
    // The counts and the run disagree: say the counts and make no claim.
    if (hasFailure(i)) return { shows: [w.trialsRan(s.trials), ...failureLines(i)], doesNotShow: only([w.SWEEP_DISAGREES_NOT, apart]) };
    return { shows: [w.sweepCounts(s.trials, s.passes, 0)], doesNotShow: only([w.SWEEP_NO_FAILURE_NOT, apart]) };
  }
  const seed = i.firstFailingSeed ?? s.first_failing_seeds[0];
  const rates = rateLines(i);
  // Where no rate is shown, that nothing is confirmed is the limit to begin with. Without that one, this stays: a run always has a limit.
  const outside = rates.length === 0 && noFailureConfirmed(i) ? undefined : w.SWEEP_OUTSIDE_NOT;
  return {
    shows: only([
      w.sweepCounts(s.trials, s.passes, s.violations),
      seed ? w.firstFailingSeed(seed) : undefined,
      ...rates,
    ]),
    doesNotShow: only([outside, apart]),
  };
}

/** Counts only: the run's completion is not known yet, or it stopped early, or the server gave no sweep summary. */
function countsOnly(i: RunPanelInput, stoppedEarly: boolean): Sentences {
  const s = i.sweep;
  const failure = hasFailure(i);
  const noRate = i.sweepPartial ? w.SWEEP_PARTIAL_RATE_NOT : !s && (failure || stoppedEarly) && i.completion !== undefined ? w.SWEEP_NO_SUMMARY_NOT : undefined;
  return {
    shows: only([s ? w.sweepPartialCounts(s.trials, s.violations) : w.trialsRan(i.trials), ...(!s && failure ? failureLines(i) : [])]),
    doesNotShow: only([
      i.completion === undefined ? w.COMPLETION_NOT_LOADED_NOT : undefined,
      stoppedEarly ? w.stoppedEarlyNot(i.completionLabel) : undefined,
      noRate,
      !s && !failure && !stoppedEarly && i.completion !== undefined ? w.NO_FAILURE_NOT : undefined,
    ]),
  };
}

/**
 * The server's run detail reports mode "search" for sweeps as well, so the mode is never read. Only a sweep carries a
 * summary (and only once it is over), so a summary is the one sign of a sweep; without one the panel says nothing that
 * depends on the mode.
 */
function modeLines(i: RunPanelInput, stoppedEarly: boolean): Sentences {
  if (i.sweep && i.completion !== undefined && !stoppedEarly) return sweepWithSummary(i, i.sweep);
  return countsOnly(i, stoppedEarly);
}

function noFailureConfirmed(i: RunPanelInput): boolean {
  return i.failureCount > 0 && i.findings.length > 0 && i.findings.every((f) => f !== undefined && KNOWN_FINDINGS.has(f) && !CONFIRMED.has(f));
}

/** What failed in the run, first. Undefined when nothing did, as far as is known. */
function failedFirst(i: RunPanelInput): string | undefined {
  const violations = i.sweep?.violations ?? 0;
  if (!hasFailure(i) && violations === 0) return undefined;
  const seed = i.firstFailingSeed ?? i.sweep?.first_failing_seeds[0] ?? i.storedSeed;
  return seed ? w.failureSeed(seed) : hasFailure(i) ? failureLines(i)[0] : undefined;
}

/** The run has a summary and ran to its plan, so its sentences are those of `sweepWithSummary`. */
const countsAreFull = (i: RunPanelInput): boolean => i.sweep !== undefined && i.completion !== undefined && !isStoppedEarly(i) && !Object.hasOwn(CUT_OFF, i.state);

/** Trials without a clear result, when there are any: a sweep that mostly timed out says so in its answer. */
function unclearLine(i: RunPanelInput): string | undefined {
  const s = i.sweep;
  // Without a summary the property page has the counts.
  if (s === undefined) return i.excluded !== undefined && i.excluded.inconclusive > 0 ? excludedText(i.excluded) : undefined;
  const unclear = s.inconclusive + s.unusable + s.infra;
  // Only the full counts of a sweep name them already.
  if (s.violations > 0 && countsAreFull(i)) return s.inconclusive === 0 ? undefined : w.ofThoseUnclear(s.inconclusive);
  return unclear === 0 ? undefined : w.noClearResult(unclear, s.trials, s.inconclusive);
}

/**
 * What a run shows and what it does not, in plain sentences. Every sentence comes from a server field or from wording
 * already in the repository (runPanelWording.ts). A run that is going, errored, cancelled, in a state this page does not
 * know, or that ran no trial makes no result claim; "none of them failed" is said only for a finished, complete run whose
 * completion is known and the server gave a sweep summary, and a rate only for a sweep the server gave a full summary for.
 */
function sentences(i: RunPanelInput): Sentences {
  const early = earlyResult(i);
  if (early) return early;
  const base = modeLines(i, isStoppedEarly(i));
  const excluded = i.excluded ? excludedText(i.excluded) : undefined;
  return {
    shows: base.shows,
    doesNotShow: only([
      ...base.doesNotShow,
      excluded,
      i.unverifiedWorkerData ? w.UNVERIFIED_NOT : undefined,
      noFailureConfirmed(i) ? w.NOT_CONFIRMED_NOT : undefined,
    ]),
  };
}

/**
 * The same sentences in the order of the page. The answer names a failure first, with its seed, whatever else the run is; then what the
 * counts say. A sentence that the answer has is not repeated under the line that opens.
 */
export function runPanelModel(i: RunPanelInput): RunPanelModel {
  const { shows, doesNotShow } = sentences(i);
  const isKnown = FINISHED_STATES.has(i.state) || Object.hasOwn(CUT_OFF, i.state) || isLive(i);
  const failed = isKnown ? failedFirst(i) : undefined;
  const isCutOff = Object.hasOwn(CUT_OFF, i.state);
  const counts = isCutOff ? shows.slice(0, 2) : shows.filter((l) => l !== failed).slice(0, 1);
  const answer = [...new Set(only([failed, ...counts, isKnown && !isLive(i) ? unclearLine(i) : undefined]))];
  // Which trials are in no rate explains the counts, and is no limit to begin with.
  const notes = only([i.sweep && w.notInAnyRate(i.sweep), i.excluded && excludedText(i.excluded)]);
  const isOpen = (l: string, at: number): boolean => (at === 0 && !notes.includes(l)) || l === w.UNVERIFIED_NOT;
  const open = doesNotShow.filter((l, at) => isOpen(l, at) && l !== w.NOT_CONFIRMED_NOT);
  // That nothing is confirmed says more to a reader than why no rate is given.
  const limits = !isKnown || !noFailureConfirmed(i) ? open : open[0] === w.SWEEP_NO_SUMMARY_NOT ? [w.NOT_CONFIRMED_NOT, ...open] : [...open, w.NOT_CONFIRMED_NOT];
  const isSaid = (l: string): boolean => answer.includes(l) || (failed !== undefined && i.firstFailingSeed != null && l === w.firstFailingSeed(i.firstFailingSeed));
  return { answer, limits, shows: shows.filter((l) => !isSaid(l)), doesNotShow: doesNotShow.filter((l) => !limits.includes(l) && !answer.includes(l)) };
}
