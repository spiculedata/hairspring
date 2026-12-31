import type { PropertyPage } from '../types';
import { runPath } from '../router';
import { seedsPath } from '../seeds/filters';

export type RunTabId = 'properties' | 'seeds' | 'output' | 'failures' | 'activity';

export const RUN_TABS: readonly { id: RunTabId; label: string }[] = [
  { id: 'properties', label: 'Properties' },
  { id: 'seeds', label: 'Seeds and trials' },
  { id: 'output', label: 'Output' },
  { id: 'failures', label: 'Failures' },
  { id: 'activity', label: 'Activity' },
];

export const DEFAULT_RUN_TAB: RunTabId = 'properties';

/** The tab a run page's query string names (`?tab=failures`), if it names one. */
export function namedRunTab(search: string): RunTabId | undefined {
  const named = new URLSearchParams(search).get('tab');
  return RUN_TABS.find((t) => t.id === named)?.id;
}

/** The tab to show: the named one, else the first. */
export function runTabFromSearch(search: string, first: RunTabId = DEFAULT_RUN_TAB): RunTabId {
  return namedRunTab(search) ?? first;
}

/** The tabs with `first` in front and the others in their usual order. */
export function runTabsFrom(first: RunTabId): typeof RUN_TABS {
  return [...RUN_TABS.filter((t) => t.id === first), ...RUN_TABS.filter((t) => t.id !== first)];
}

/** The query string that selects `tab`: empty for the first tab, so the plain run address keeps working. */
export function runTabSearch(tab: RunTabId, first: RunTabId = DEFAULT_RUN_TAB): string {
  return tab === first ? '' : `?tab=${tab}`;
}

/** The address of a tab. The seeds have an address of their own, which also holds their filters. */
export function runTabPath(runId: string, tab: RunTabId, first: RunTabId = DEFAULT_RUN_TAB): string {
  return (tab === 'seeds' ? seedsPath(runId, {}) : undefined) ?? `${runPath(runId)}${runTabSearch(tab, first)}`;
}

/** A failed run without a single property opens on its failures: its Properties tab has nothing to look at. */
export function firstRunTab({ failed, page }: { failed: boolean; page: Pick<PropertyPage, 'counts_by_status'> | undefined }): RunTabId {
  const none = page !== undefined && Object.values(page.counts_by_status).every((n) => !n);
  return failed && none ? 'failures' : DEFAULT_RUN_TAB;
}
