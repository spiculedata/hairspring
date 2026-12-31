/** Every phrase the time line writes itself. Text of the program is never in here. */
import { formatCount, plural } from '../wording';
import { atTheEnd, seconds, stepOf, type Timeline } from './model';
import type { PlannedFault, TrialEvent } from './types';

export const TITLE = 'What happened, in guest time';
export const NOT_KEPT = 'This trial had faults, but its events were not kept, so there is nothing to draw.';
export const KEY = 'A gap is a service that was stopped, paused or cut off. A dashed line is one whose network was slowed or lost packets. In the shaded time no fault begins.';
export const OUTPUT_HAS_NO_TIME = 'Output lines have no time of their own, so they are not in the time line. Each service is in the order it was recorded.';
export const TABLE_LABEL = 'Events of the trial';
export const TABLE_HINT = 'Scroll to see more of the table.';

const DONE: Readonly<Record<string, string>> = {
  kill: 'killed', restart: 'restarted', pause: 'paused', cut: 'cut off', delay: 'slowed', loss: 'losing packets', stop: 'stopped',
};
/** What a fault of this kind does to its service; undefined for a kind this page does not know. */
export const faultDone = (kind: string): string | undefined => DONE[kind];

/** A network fault leaves the service running, so its line is dashed; the others leave a gap. */
export const isSlowed = (kind: string): boolean => kind === 'delay' || kind === 'loss';

const EVENTS: Readonly<Record<string, string>> = {
  start: 'Started', stop: 'Stopped', end: 'Ended by itself', healthy: 'Ready again', unhealthy: 'Did not get ready again', cut: 'Cut off', heal: 'Connected again',
  pause: 'Paused', resume: 'Goes on', delay: 'Network slowed', loss: 'Network loses packets', quiet: 'The test asked for no faults', go: 'Faults may begin',
  over: 'No more faults', branch: 'Another seed from here', helper: 'A helper ran',
};

/** The event in words; undefined for a kind this page does not know, whose own word is then shown. */
export function eventName(e: TrialEvent): string | undefined {
  if (e.kind === 'delay' && stepOf(e) === 'ends') return 'Network no longer slowed';
  if (e.kind === 'loss' && stepOf(e) === 'ends') return 'Network loses nothing again';
  if (stepOf(e) === 'skipped') return 'Left out: the service had already ended';
  return EVENTS[e.kind];
}

export function faultCell(e: TrialEvent): string {
  const step = stepOf(e);
  return step === undefined ? '' : `Fault ${e.fault} ${step === 'skipped' ? 'was left out' : step}`;
}

/** How strong a planned fault was, for the kinds whose unit this page knows. */
export function strengthText({ kind, amount }: PlannedFault): string | undefined {
  if (amount === undefined) return undefined;
  if (kind === 'delay') return `${(amount / 1000).toFixed(3)} ms late`;
  return kind === 'loss' ? `${(amount / 10).toFixed(1)}% dropped` : undefined;
}

/** The detail when it says more than the fault's step does. */
export const ownDetail = (e: TrialEvent): string | undefined => (stepOf(e) === undefined ? e.detail : undefined);
export const isExitCode = (e: TrialEvent): boolean => (e.kind === 'end' || e.kind === 'unhealthy') && /^-?\d{1,10}$/.test(e.detail ?? '');

export function carriedOutText(t: Timeline): string {
  if (t.planned === undefined) return `${plural(t.carriedOut, 'fault', 'faults')} carried out.`;
  if (t.planned === 0) return 'No faults were planned for this trial.';
  const verb = t.carriedOut === 1 || t.planned === 1 ? 'was' : 'were';
  return `${formatCount(t.carriedOut)} of ${plural(t.planned, 'planned fault', 'planned faults')} ${verb} carried out.`;
}

/** Whether a fault was going on at the end, as far as the events say. */
export function endText(t: Timeline, lost: number): string | undefined {
  if (t.carriedOut === 0 || lost > 0) return undefined;
  const { active, killed, since } = atTheEnd(t);
  if (active.length > 0) {
    const names = active.map((f) => f.number).join(', ');
    return active.length === 1 ? `No event says that fault ${names} ended.` : `No event says that faults ${names} ended.`;
  }
  if (killed.length > 0) {
    const names = killed.map((f) => f.number).join(', ');
    return killed.length === 1 ? `Fault ${names} was a kill, so its service stayed away.` : `Faults ${names} were kills, so their services stayed away.`;
  }
  return since === undefined ? undefined : `No fault was going on at the last event; the last one had ended ${seconds(since)} before.`;
}

/** Said of a planned fault without an event: why is not known, so nothing more is said. */
export const notMetText = (f: PlannedFault): string => `No event tells of fault ${f.number}, planned for ${seconds(f.start_ns)}.`;

export const lostText = (lost: number): string => `${plural(lost, 'later event was', 'later events were')} not kept, so the end of the trial is not shown.`;
export const tableSummary = (n: number): string => (n === 1 ? 'The one event' : `All ${formatCount(n)} events in order`);
export const keptSummary = (n: number): string => `The first ${formatCount(n)} events in order`;

export const WITHOUT_FAULTS = 'Run again without the faults';
export const WITHOUT_FAULTS_STARTING = 'Starting…';
export const WITHOUT_FAULTS_NOTE = 'The same seed, with nothing done to the services. If it fails, the failure does not need a fault. If it does not, that is one seed, and no proof of the cause.';
