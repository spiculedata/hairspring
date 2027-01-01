/** The services of a Compose project that an experiment can be made in, and what the stored trial says of each. No words and no React. */
import { atTheEnd, timelineOf } from '../timeline/model';
import type { FaultPlan, TrialEvents } from '../timeline/types';
import type { Target } from '../types';

export interface ProjectService {
  readonly name: string;
  /** Its end is the end of the trial. */
  readonly isTest: boolean;
  /** Another service waits until it has done its work, so it had ended before the first moment of every trial. */
  readonly isJob: boolean;
}

/** What `guest` of a trial says of its services, as far as it is needed here. `ends` is checked when it is read. */
export interface TrialEnds {
  readonly ends?: unknown;
  readonly events?: TrialEvents;
  readonly faults?: FaultPlan;
}

export type ServiceEnd = { readonly code: number } | { readonly signal: number };

/**
 * `before`: it had ended before any moment that can be chosen. `during`: it ended by itself at a time that the trial does not set beside
 * a line or a count. `killed`: by a fault that does not start it again, also at such a time. `none`: nothing says that it ended.
 */
export type Standing = { readonly kind: 'before' | 'during'; readonly end: ServiceEnd } | { readonly kind: 'test' | 'killed' | 'none' };

export interface ServiceChoice {
  readonly name: string;
  readonly standing: Standing;
}

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null;
const listOf = (v: unknown): Record<string, unknown>[] => (Array.isArray(v) ? v.filter(isObject) : []);

/** In the project's order; none when the server does not list them. */
export function servicesOf(target: Target | undefined): ProjectService[] {
  const all = listOf(target?.services);
  const waitedFor = all.flatMap((s) => listOf(s.after)).filter((a) => a.until === 'completed');
  const jobs = new Set(waitedFor.map((a) => a.service));
  return all.flatMap(({ name, test }) => (typeof name === 'string' && name !== '' ? [{ name, isTest: test === true, isJob: jobs.has(name) }] : []));
}

function endsOf(ends: unknown): ReadonlyMap<unknown, ServiceEnd> {
  return new Map(
    listOf(ends).flatMap(({ name, code, signal }): [unknown, ServiceEnd][] => {
      if (typeof code === 'number') return [[name, { code }]];
      return typeof signal === 'number' ? [[name, { signal }]] : [];
    }),
  );
}

export function choicesOf(services: readonly ProjectService[], trial: TrialEnds): ServiceChoice[] {
  const ends = endsOf(trial.ends);
  const killed = trial.events === undefined ? [] : atTheEnd(timelineOf(trial.events, trial.faults, [])).killed.map((f) => f.service);
  const standingOf = ({ name, isTest, isJob }: ProjectService): Standing => {
    if (isTest) return { kind: 'test' };
    const end = ends.get(name);
    if (end !== undefined) return { kind: isJob ? 'before' : 'during', end };
    return { kind: killed.includes(name) ? 'killed' : 'none' };
  };
  return services.map((s) => ({ name: s.name, standing: standingOf(s) }));
}
