import type { ServiceEnd } from '../timeline/types';
import { endOf, faultDone } from '../timeline/timelineWording';
import { formatCount } from '../wording';

export const TITLE = 'Services';
export const NOTHING_KEPT = 'The newest run kept nothing of its services: its trials stored no output. A trial that failed does.';
export const RUNS_TEST = 'runs the test';
export const END_NOT_KNOWN = 'not known to have ended';
export const NO_FAULT = 'none';
export const TABLE_LABEL = 'Services of the trial';
export const TABLE_HINT = 'Scroll to see more of the table.';

const KINDS: Readonly<Record<string, string>> = {
  kill: 'kill a service', restart: 'restart a service', pause: 'pause a service', cut: 'cut a network link', delay: 'slow a network link', loss: 'lose packets',
};

/** The faults a target's runs can have, in words; undefined when it has none. */
export function faultKindsText(kinds: readonly string[] | undefined): string | undefined {
  return kinds === undefined || kinds.length === 0 ? undefined : kinds.map((k) => KINDS[k] ?? k).join(', ');
}

/** What was done to a service, with a count when it was done more than once. */
export function doneTo(faults: readonly string[]): string {
  const counts = new Map<string, number>();
  for (const f of faults) counts.set(f, (counts.get(f) ?? 0) + 1);
  return counts.size === 0 ? NO_FAULT : [...counts].map(([k, n]) => `${faultDone(k) ?? k}${n > 1 ? ` ${formatCount(n)} times` : ''}`).join(', ');
}

export const endText = (end: ServiceEnd | undefined): string => (end === undefined ? END_NOT_KNOWN : endOf(end));
