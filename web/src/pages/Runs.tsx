import { useCallback, useEffect, useState } from 'react';
import { LoadFailed, Loading } from '../components/Notices';
import { RunsTable } from '../components/RunsTable';
import { UpdatedAt } from '../components/UpdatedAt';
import { RunFilterBar } from '../lists/FilterBars';
import { hasRunFilters, runFiltersFromSearch, runFiltersToSearch, type RunFilters } from '../lists/filters';
import { runsPage } from '../lists/listApi';
import { loadMoreRuns } from '../lists/listWording';
import { LoadMore } from '../lists/LoadMore';
import { useListPages } from '../lists/useListPages';
import { useAddressFilters } from '../lists/useAddressFilters';
import type { Run } from '../types';

/** Runs asked for per request; the server allows up to 500. */
const PAGE_SIZE = 50;
const POLL_MS = 2000;

const runId = (run: Run): string => run.id;

/**
 * The runs the filters let through, newest first. The newest page is loaded again every two seconds so a run's state
 * stays current; older pages are added by asking for them. A change of filters mounts this again (it is given the
 * filters as its key), which starts a new list.
 */
function RunsList({ filters, onNothing }: { filters: RunFilters; onNothing: (nothing: boolean) => void }) {
  const loadPage = useCallback(
    (cursor: string | undefined, signal: AbortSignal) => runsPage({ ...filters, cursor, limit: PAGE_SIZE }, signal),
    [filters],
  );
  const list = useListPages({ loadPage, id: runId, intervalMs: POLL_MS, rowsLeave: filters.state !== undefined });
  const rows = list.rows;
  // With nothing stored there is nothing to filter, so the page leaves the filters out.
  const nothing = rows?.length === 0 && !list.hasMore && !hasRunFilters(filters);
  useEffect(() => onNothing(nothing), [nothing, onNothing]);
  return (
    <>
      {list.error && <LoadFailed what="runs" message={list.error} network={list.networkError} />}
      <UpdatedAt at={list.updatedAt} />
      {rows === undefined && list.error === undefined && <Loading what="runs" />}
      {rows !== undefined && <RunsTable runs={rows} filtered={hasRunFilters(filters)} />}
      {rows !== undefined && (
        <LoadMore
          label={loadMoreRuns(rows.length)}
          what="runs"
          shown={rows.length}
          hasMore={list.hasMore}
          loading={list.loadingMore}
          endReached={list.endReached}
          onLoadMore={list.loadMore}
          error={list.moreError}
          moreLoads={list.moreLoads}
        />
      )}
    </>
  );
}

export function Runs() {
  // The address mirrors the filters, so a view can be shared or reloaded.
  const [filters, setFilters] = useAddressFilters<RunFilters>(runFiltersFromSearch, runFiltersToSearch);
  const [nothing, setNothing] = useState(false);
  const search = runFiltersToSearch(filters);
  return (
    <>
      <h1>Runs</h1>
      {!nothing && <RunFilterBar filters={filters} onChange={setFilters} />}
      <RunsList key={search} filters={filters} onNothing={setNothing} />
    </>
  );
}
