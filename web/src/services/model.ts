/** What one stored trial says about each of its services. No words and no React. */
import { timelineOf } from '../timeline/model';
import type { ServiceEnd } from '../timeline/types';
import type { TrialDetailResponse, TrialRow } from '../trial/types';

export interface ServiceFact {
  readonly name: string;
  /** The first event of a trial is the start of its test. */
  readonly isTest: boolean;
  /** The planned faults that were carried out on it, by their kinds, in order. */
  readonly faults: readonly string[];
  /** How it ended before the machine stopped; undefined is "not known", never "still running". */
  readonly end?: ServiceEnd;
}

export function serviceFacts(detail: TrialDetailResponse): ServiceFact[] {
  const { events, faults, ends } = detail.guest;
  const printed = detail.output_services ?? [];
  const list = events?.list ?? [];
  const test = list[0]?.kind === 'start' ? list[0].service : undefined;
  const lanes = timelineOf(events ?? { list: [], lost: 0 }, faults, printed.map((s) => s.guest.name)).lanes;
  const names = [...new Set([...lanes.map((l) => l.service), ...(ends ?? []).map((e) => e.name)])];
  return names.map((name) => ({
    name,
    isTest: name === test,
    faults: lanes.find((l) => l.service === name)?.faults.map((f) => f.kind) ?? [],
    end: ends?.find((e) => e.name === name),
  }));
}

/** The trial to show: the first that failed, else the last, of those that kept something. */
export function trialToShow(rows: readonly TrialRow[]): TrialRow | undefined {
  const kept = rows.filter((r) => r.has_output || r.has_detail);
  return kept.find((r) => r.verdict === 'violation') ?? kept.at(-1);
}
