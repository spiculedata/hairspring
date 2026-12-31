import { useCallback, useEffect, useState } from 'react';
import { api } from '../api';
import { ErrorBoundary } from '../components/ErrorBoundary';
import { replaceAddress } from '../router';
import { usePolling } from '../usePolling';
import { filtersFromSearch, propertyOf, seedsPath, type SeedFilters } from './filters';
import { SeedExplorerView, type SeedContext } from './SeedExplorerView';
import { usePropertyLabel, usePropertySearch } from './useProperties';
import { useSeedTrials } from './useSeedTrials';
import type { StripModel } from './useStrip';

const RUN_POLL_MS = 2000;

function useRunHeader(runId: string, live: boolean): SeedContext | undefined {
  const page = usePolling(() => api.properties(runId, { limit: 1 }), RUN_POLL_MS, () => !live);
  const header = page.data?.header;
  return header === undefined
    ? undefined
    : { stoppedAtFirstFailure: header.stopped_at_first_failure, completionLabel: header.completion_label, excluded: header.excluded };
}

interface Props {
  readonly runId: string;
  readonly live: boolean;
  readonly firstFailingSeed: string | null | undefined;
  /** The run's strip, which the run page has loaded already. */
  readonly strip: StripModel;
}

function Loaded({ runId, live, firstFailingSeed, strip }: Props) {
  const context = useRunHeader(runId, live);
  const [filters, setFilters] = useState<SeedFilters>(() => filtersFromSearch(window.location.search));
  const [fpText, setFpText] = useState(filters.fp ?? '');
  const [searchText, setSearchText] = useState('');
  const trials = useSeedTrials(runId, filters, live);
  const search = usePropertySearch(runId, searchText);
  const propertyLabel = usePropertyLabel(runId, propertyOf(filters)?.idx);

  // The address mirrors the filters, so a view can be shared or reloaded. It is rewritten in place, not pushed, and is
  // the explorer's own address also when the tab was opened as `?tab=seeds`.
  useEffect(() => {
    const path = seedsPath(runId, filters);
    if (path !== undefined) replaceAddress(path);
  }, [runId, filters]);

  const onOpen = useCallback((trial: number) => setFilters((f) => ({ ...f, from: trial })), []);
  return (
    <SeedExplorerView
      runId={runId}
      context={context}
      firstFailingSeed={firstFailingSeed}
      live={live}
      strip={strip}
      filters={filters}
      trials={trials}
      filterBar={{ propertyLabel, search, fpText, onSearch: setSearchText, onFpText: setFpText }}
      onFilters={setFilters}
      onOpen={onOpen}
      onLoadMore={trials.loadMore}
    />
  );
}

/** The seed explorer of one run, which the run page shows in its Seeds tab: strip of judged trials, filters, and a windowed table. */
export function SeedExplorer(props: Props) {
  return (
    <ErrorBoundary label="Seed explorer">
      <Loaded {...props} />
    </ErrorBoundary>
  );
}
