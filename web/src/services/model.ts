/** What one stored trial says about each of its services. No words and no React. */
import { ownEnds, timelineOf } from '../timeline/model';
import type { TrialEvents } from '../timeline/types';
import type { TrialDetailResponse, TrialRow } from '../trial/types';

export interface ServiceFact {
  readonly name: string;
  /** The first event of a trial is the start of its test. */
  readonly isTest: boolean;
  /** The planned faults that were carried out on it, by their kinds, in order. */
  readonly faults: readonly string[];
  /** How it ended by itself, as its events say: a code, `ended` without one, `none` when no event says so, or not known. */
  readonly end: { readonly kind: 'code'; readonly code: string } | { readonly kind: 'ended' | 'none' | 'unknown' };
}

function endOf(name: string, events: TrialEvents | undefined): ServiceFact['end'] {
  if (events === undefined || events.lost > 0) return { kind: 'unknown' };
  const ends = ownEnds(events);
  if (!ends.has(name)) return { kind: 'none' };
  const code = ends.get(name);
  return code === undefined ? { kind: 'ended' } : { kind: 'code', code };
}

export function serviceFacts(detail: TrialDetailResponse): ServiceFact[] {
  const { events, faults } = detail.guest;
  const printed = detail.output_services ?? [];
  const list = events?.list ?? [];
  const test = list[0]?.kind === 'start' ? list[0].service : undefined;
  const lanes = timelineOf(events ?? { list: [], lost: 0 }, faults, printed.map((s) => s.guest.name)).lanes;
  return lanes.map(({ service: name, faults: done }) => ({
    name,
    isTest: name === test,
    faults: done.map((f) => f.kind),
    end: endOf(name, events),
  }));
}

/** The trial to show: the first that failed, else the last, of those that kept something. */
export function trialToShow(rows: readonly TrialRow[]): TrialRow | undefined {
  const kept = rows.filter((r) => r.has_output || r.has_detail);
  return kept.find((r) => r.verdict === 'violation') ?? kept.at(-1);
}
