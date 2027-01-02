import { useCallback, useEffect, useState } from 'react';
import { FailuresTable } from '../components/FailuresTable';
import { Link } from '../components/Layout';
import { Loading, LoadFailed } from '../components/Notices';
import { UpdatedAt } from '../components/UpdatedAt';
import { FailureFilterBar, ProblemFilterBar } from '../lists/FilterBars';
import { failureFiltersFromSearch, failureFiltersToSearch, hasFailureFilters, runFiltersFromSearch, runFiltersToSearch, type FailureFilters } from '../lists/filters';
import { failuresPage, type FailureScope } from '../lists/listApi';
import { FAILURES_FILTERED_EMPTY, FAILURES_NONE_READ_YET, loadMoreFailures, propertyFilterCutShort } from '../lists/listWording';
import { LoadMore } from '../lists/LoadMore';
import { useListPages } from '../lists/useListPages';
import { useAddressFilters } from '../lists/useAddressFilters';
import { ProblemsList } from '../problems/ProblemsList';
import { PROBLEMS, RECORDS, VIEWS_LABEL } from '../problems/problemsWording';
import { START_PATH, useSearch } from '../router';
import type { FailureSummary } from '../types';
import { NO_FAILURES_YET } from '../wording';

/** Failures asked for per request; the server allows up to 500. */
const PAGE_SIZE = 50;
const POLL_MS = 5000;
const RECORDS_SEARCH = '?view=records';

const failureId = (failure: FailureSummary): string => failure.id;

/**
 * The failures the filters let through, newest first. It shows only what `GET /api/failures` sends. The newest page is
 * loaded again every five seconds; older pages are added by asking for them. A change of filters mounts this again.
 */
function FailuresList({ filters, onNothing }: { filters: FailureFilters; onNothing: (nothing: boolean) => void }) {
  // The scope of the newest page: whether a property filter left older runs out.
  const [scope, setScope] = useState<FailureScope | undefined>(undefined);
  const loadPage = useCallback(
    async (cursor: string | undefined, signal: AbortSignal) => {
      const page = await failuresPage({ ...filters, cursor, limit: PAGE_SIZE }, signal);
      if (cursor === undefined) setScope(page.scope);
      return page;
    },
    [filters],
  );
  const list = useListPages({ loadPage, id: failureId, intervalMs: POLL_MS, rowsLeave: filters.status !== undefined });
  const rows = list.rows;
  // With nothing stored there is nothing to filter, so the page leaves the filters out.
  const nothing = rows?.length === 0 && !list.hasMore && !hasFailureFilters(filters);
  useEffect(() => onNothing(nothing), [nothing, onNothing]);
  const filtered = hasFailureFilters(filters);
  return (
    <>
      {list.error && <LoadFailed what="failures" message={list.error} network={list.networkError} />}
      <UpdatedAt at={list.updatedAt} />
      {scope?.cutShort && <p className="muted">{propertyFilterCutShort(scope.recentRuns)}</p>}
      {rows === undefined && list.error === undefined && <Loading what="failures" />}
      {rows?.length === 0 && !list.hasMore && <p className="muted">{filtered ? FAILURES_FILTERED_EMPTY : <>{NO_FAILURES_YET} <Link to={START_PATH}>Start a run</Link></>}</p>}
      {rows?.length === 0 && list.hasMore && <p className="muted">{FAILURES_NONE_READ_YET}</p>}
      {rows !== undefined && rows.length > 0 && <FailuresTable failures={rows} />}
      {rows !== undefined && (
        <LoadMore
          label={loadMoreFailures(rows.length)}
          what="failures"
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

/** The address of the stored failures: a filter says it by itself. */
const recordsSearch = (f: FailureFilters): string => (hasFailureFilters(f) ? failureFiltersToSearch(f) : RECORDS_SEARCH);

/** A link with one of the filters is a link to the stored failures, also when its value is no good. */
function isRecords(search: string): boolean {
  const p = new URLSearchParams(search);
  return p.get('view') === 'records' || ['run', 'property', 'status'].some((key) => p.has(key));
}

/** Every stored failure by itself, as the runs recorded them. */
function Records() {
  // The address mirrors the filters, so a view can be shared or reloaded.
  const [filters, setFilters] = useAddressFilters<FailureFilters>(failureFiltersFromSearch, recordsSearch);
  const [nothing, setNothing] = useState(false);
  return (
    <>
      {!nothing && <FailureFilterBar filters={filters} onChange={setFilters} />}
      <FailuresList key={failureFiltersToSearch(filters)} filters={filters} onNothing={setNothing} />
    </>
  );
}

const targetFromSearch = (search: string): { target?: string } => ({ target: runFiltersFromSearch(search).target });

function Problems() {
  const [{ target }, setFilter] = useAddressFilters(targetFromSearch, runFiltersToSearch);
  return (
    <>
      <ProblemFilterBar target={target} onChange={(next) => setFilter({ target: next })} />
      <ProblemsList key={target ?? ''} target={target} />
    </>
  );
}

/** What failed, in two lists: each thing that failed once over all runs, and every stored failure. */
export function FailuresPage() {
  const records = isRecords(useSearch());
  return (
    <>
      <h1>Failures</h1>
      <nav className="page-views" aria-label={VIEWS_LABEL}>
        <Link to="/failures" current={!records}>{PROBLEMS}</Link>
        <Link to={`/failures${RECORDS_SEARCH}`} current={records}>{RECORDS}</Link>
      </nav>
      {records ? <Records /> : <Problems />}
    </>
  );
}
