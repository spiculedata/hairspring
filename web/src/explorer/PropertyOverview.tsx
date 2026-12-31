import type { PropertyPage, PropertyQuery, PropertyRow, RunHeader } from '../types';
import { loadMore, NO_FIGURES, NO_FIGURES_YET, NOTHING_REPORTED, propertiesTitle } from '../wording';
import { PropertyFilters } from './PropertyFilters';
import { PropertyTable } from './PropertyTable';
import { RunSummary } from './RunSummary';
import { UnmetSection } from './UnmetSection';

interface ViewProps {
  /** The first page, which carries the header, claim and counts. */
  page: PropertyPage;
  /** Every row loaded so far, across pages. */
  rows: readonly PropertyRow[];
  query: PropertyQuery;
  onQuery: (next: PropertyQuery) => void;
  /** Absent when there is no further page. */
  onLoadMore: (() => void) | undefined;
  loadingMore: boolean;
}

/** Whether no figures means that no trial reported a property: only when the data of every trial is there and whole. */
function reportedNothing(h: RunHeader): boolean {
  const whole = h.completion.kind === 'complete' && h.trials_judged > 0 && h.workers_contributing > 0 && !h.ingest_incomplete;
  return whole && h.excluded.report_missing === 0 && h.excluded.degraded === 0;
}

/** The run overview as a pure function of its data, so it renders the same on the server for tests. */
export function PropertyOverviewView({ page, rows, query, onQuery, onLoadMore, loadingMore }: ViewProps) {
  const allProperties = Object.values(page.counts_by_status).reduce<number>((sum, n) => sum + (n ?? 0), 0);
  const nothing = reportedNothing(page.header);
  const noFigures = page.header.completion.kind === 'running' ? NO_FIGURES_YET : NO_FIGURES;
  return (
    <section aria-labelledby="properties-title">
      <RunSummary page={page} />
      <h2 id="properties-title">{allProperties > 0 || nothing ? propertiesTitle(allProperties) : 'Properties'}</h2>
      {allProperties === 0 ? (
        <p className="muted">{nothing ? NOTHING_REPORTED : noFigures}</p>
      ) : (
        <>
          <PropertyFilters query={query} onQuery={onQuery} />
          <PropertyTable properties={rows} total={page.total} runId={page.run_id} />
        </>
      )}
      {onLoadMore && (
        <p>
          <button type="button" className="secondary" onClick={onLoadMore} disabled={loadingMore}>
            {loadMore(rows.length, page.total)}
          </button>
        </p>
      )}
      <UnmetSection rows={rows} unmetTotal={page.counts_by_status.unmet ?? 0} header={page.header} />
    </section>
  );
}
