/** Every phrase the time line writes itself. Text of the program is never in here. */
import { formatCount, plural } from '../wording';
import { atTheEnd, seconds, stepOf, type Away, type Became, type Timeline } from './model';
import type { FaultPlan, PlannedFault, PlannedSeeds, TrialEvent } from './types';

export const TITLE = 'What happened, in guest time';
export const NOT_KEPT = 'This trial had faults, but its events were not kept, so there is nothing to draw.';
export const KEY = 'A gap is a service that was stopped, paused or cut off. A dashed line is one whose network was slowed or lost packets, that could not reach another group of services, or whose clock was wrong. In the shaded time no fault begins.';
export const OUTPUT_HAS_NO_TIME = 'Output lines have no time of their own, so they are not in the time line. Each service is in the order it was recorded.';
export const PLAN_LABEL = 'Planned faults';
export const MACHINE = 'whole machine';
export const NONE = '–';
export const TABLE_LABEL = 'Events of the trial';
export const TABLE_HINT = 'Scroll to see more of the table.';

const DONE: Readonly<Record<string, string>> = {
  kill: 'killed', restart: 'restarted', pause: 'paused', cut: 'cut off', delay: 'slowed', loss: 'losing packets', stop: 'stopped', clock: 'clock wrong',
  partition: 'kept apart',
};
/** What a fault of this kind does to its service; undefined for a kind this page does not know. */
export const faultDone = (kind: string): string | undefined => DONE[kind];

const PLANNED: Readonly<Record<string, string>> = {
  kill: 'kill a service', restart: 'restart a service', pause: 'pause a service', cut: 'cut a network link', delay: 'slow a network link', loss: 'lose packets',
  clock: 'set the clock wrong', partition: 'split the services into two groups',
};
/** What a fault of this kind is meant to do; undefined for a kind this page does not know. */
export const faultPlanned = (kind: string): string | undefined => PLANNED[kind];

/** The service goes on under a slowed, lossy or split network and a wrong clock, so its line is dashed; the others leave a gap. */
export const isSlowed = (kind: string): boolean => kind === 'delay' || kind === 'loss' || kind === 'clock' || kind === 'partition';

const EVENTS: Readonly<Record<string, string>> = {
  start: 'Started', stop: 'Stopped', end: 'Ended by itself', healthy: 'Ready again', unhealthy: 'Did not get ready again', cut: 'Cut off', heal: 'Connected again',
  pause: 'Paused', resume: 'Goes on', delay: 'Network slowed', loss: 'Network loses packets', quiet: 'The test asked for no faults', go: 'Faults may begin',
  over: 'No more faults', branch: 'Another seed from here', helper: 'A helper ran', clock: 'Clock set wrong',
  partition: 'Services split into two groups',
};

/** The event in words; undefined for a kind this page does not know, whose own word is then shown. */
export function eventName(e: TrialEvent): string | undefined {
  if (e.kind === 'delay' && stepOf(e) === 'ends') return 'Network no longer slowed';
  if (e.kind === 'loss' && stepOf(e) === 'ends') return 'Network loses nothing again';
  if (e.kind === 'clock' && stepOf(e) === 'ends') return 'Clock set right again';
  if (e.kind === 'partition' && stepOf(e) === 'ends') return 'Services together again';
  if (stepOf(e) === 'skipped') return 'Left out: the service had already ended';
  return EVENTS[e.kind];
}

export function faultCell(e: TrialEvent): string {
  const step = stepOf(e);
  return step === undefined ? '' : `Fault ${e.fault} ${step === 'skipped' ? 'was left out' : step}`;
}

/** How strong a fault was planned to be, for the kinds whose unit this page knows. */
export function strengthText({ kind, amount }: PlannedFault): string | undefined {
  if (amount === undefined) return undefined;
  if (kind === 'delay') return `${(amount / 1000).toFixed(3)} ms late`;
  if (kind === 'loss') return `${(amount / 10).toFixed(1)}% dropped`;
  return kind === 'clock' ? `${(Math.abs(amount) / 1000).toFixed(3)} s ${amount < 0 ? 'back' : 'ahead'}` : undefined;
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

export function windowText(plan: FaultPlan): string {
  const when =
    plan.start === 'asked'
      ? `Faults can happen for ${seconds(plan.window_ns)} from the moment the test asks for them, and planned times count from then.`
      : `Faults can happen in the first ${seconds(plan.window_ns)} of the test.`;
  return plan.seeds === undefined ? `${when} The same seed always plans the same faults.` : `${when} ${seedsText(plan.seeds)}`;
}

/** Whose faults a trial had that went on from a point of another. */
function seedsText({ first, taken }: PlannedSeeds): string {
  const parts = taken.map(({ seed, at }) => {
    if (at === '-') return `Seed ${seed} took over before that time began, so all faults are its own from there.`;
    if (at === 'end') return `Seed ${seed} took over after the test had ended, so none of its faults came.`;
    return `Seed ${seed} took over at ${seconds(Number(at))}: what had begun went on to its end, and every later fault is its own.`;
  });
  return [`This trial went on from a point of another, which started with seed ${first}.`, ...parts].join(' ');
}

export const NEVER_ASKED = 'This trial had no faults. They wait until the test asks for them, and it never did.';

const MOST_QUIET = 10;
/** The times in which the test wanted no faults, and what they do to the plan. `lost` is how many events were not kept. */
export function quietText(times: readonly Away[], lost: number): string {
  const last = lost > 0 ? 'a time that was not kept' : 'the end of the trial';
  const shown = times.slice(0, MOST_QUIET).map((t) => `${seconds(t.from)} to ${t.to === undefined ? last : seconds(t.to)}`);
  const more = times.length > MOST_QUIET ? `, and ${formatCount(times.length - MOST_QUIET)} more` : '';
  return `The test asked for a time without faults: ${shown.join(', ')}${more}. Planned times do not count that time, so later faults came that much later.`;
}

const BECAME: Readonly<Record<Exclude<Became['kind'], 'over' | 'early'>, string>> = {
  unkept: 'Not known: no events were kept',
  lost: 'Not known: later events were not kept',
  skipped: 'Left out: the service had already ended',
  unmet: 'No event of it: the trial is taken to have ended by then',
  unasked: 'Never came: the test did not ask for faults',
  killed: 'Not started again',
  on: 'Still on when the trial ended',
};
export function becameText(b: Became): string {
  if (b.kind === 'over') return `Over at ${seconds(b.at)}`;
  return b.kind === 'early' ? `Ended early at ${seconds(b.at)}: the test asked for quiet` : BECAME[b.kind];
}

export const lostText = (lost: number): string => `${plural(lost, 'later event was', 'later events were')} not kept, so the end of the trial is not shown.`;
export const tableSummary = (n: number): string => (n === 1 ? 'The one event' : `All ${formatCount(n)} events in order`);
export const planSummary = (n: number): string => (n === 1 ? 'The planned fault and what became of it' : `The ${formatCount(n)} planned faults and what became of them`);
export const keptSummary = (n: number): string => `The first ${formatCount(n)} events in order`;

export const WITHOUT_FAULTS = 'Run again without the faults';
export const WITHOUT_FAULTS_STARTING = 'Starting…';
export const WITHOUT_FAULTS_NOTE = 'The same seed, with nothing done to the services. If it fails, the failure does not need a fault. If it does not, that is one seed, and no proof of the cause.';
