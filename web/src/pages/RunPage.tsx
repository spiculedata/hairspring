import { useState } from 'react';
import { api } from '../api';
import { ActivityLog } from '../components/ActivityLog';
import { ErrorBoundary } from '../components/ErrorBoundary';
import { GuestText } from '../components/GuestText';
import { RerunsMark } from '../components/RerunsMark';
import { Link } from '../components/Layout';
import { Loading, LoadFailed, NotFound } from '../components/Notices';
import { Tabs } from '../components/Tabs';
import { CoveragePanel } from '../coverage/CoveragePanel';
import { FirstFailingSeed } from '../explorer/FirstFailingSeed';
import { PropertyOverviewPanel } from '../explorer/PropertyOverviewPanel';
import { usePropertyOverview } from '../explorer/usePropertyOverview';
import { OutputSearchPanel } from '../output/OutputSearchPanel';
import { failureText, headline } from '../failureText';
import { useReportMissing, useReportSubject } from '../PageStatus';
import { navigate, useSearch } from '../router';
import { RunPanel } from '../runPanel/RunPanel';
import { RunPointsPanel } from '../savedPoint/RunPointsPanel';
import { SeedExplorer } from '../seeds/SeedExplorer';
import { Trace } from '../seeds/Trace';
import { useStrip } from '../seeds/useStrip';
import { usePolling } from '../usePolling';
import { WaysOfFailing } from '../ways/WaysOfFailing';
import { SOME_STORED, STORED_FAILURES } from '../ways/waysWording';
import { isFramed, isStepwise } from '../failure/steps';
import { noFailuresText, plural } from '../wording';
import { RunHeader, RunNextSteps } from './RunHeader';
import { firstRunTab, namedRunTab, runTabFromSearch, runTabPath, runTabsFrom, type RunTabId } from './runTabs';
import { useRunActivity } from './useRunActivity';

const TERMINAL = new Set(['passed', 'inconclusive', 'failed', 'error', 'cancelled']);
const FAILED_CODE = 'v';
const MESSAGE_CHARS = 300;

/**
 * One run. What it is, how it stands and what to do next stay above the tabs; the tabs are the ways to look into it.
 * `seeds` is set when the address is the seed explorer's own (`/runs/<id>/seeds`), which is the Seeds tab.
 */
export function RunPage({ id, seeds = false }: { id: string; seeds?: boolean }) {
  const detail = usePolling(() => api.run(id), 1000, (d) => TERMINAL.has(d.run.state));
  const [cancelMsg, setCancelMsg] = useState<string>();
  const run = detail.data?.run;
  const live = run === undefined || !TERMINAL.has(run.state);
  const properties = usePropertyOverview(id, live);
  const activity = useRunActivity(id, live);
  const strip = useStrip(id, live);
  const search = useSearch();
  useReportMissing(detail.notFound);
  useReportSubject(run?.target);

  if (detail.notFound) return <NotFound what="run" />;
  if (detail.error && !run) return <LoadFailed what="this run" message={detail.error} network={detail.networkError} />;
  if (!run) return <Loading what="run" title="Run" />;

  const failures = detail.data?.failures ?? [];
  const first = firstRunTab({ failed: run.state === 'failed', page: properties.page });
  const tab = seeds ? 'seeds' : runTabFromSearch(search, first);
  // Which tab comes first is known once the properties have loaded. Until then nothing is shown that would jump away.
  const undecided = run.state === 'failed' && !seeds && namedRunTab(search) === undefined && properties.page === undefined && properties.error === undefined;
  const firstFailingSeed = detail.data?.properties?.first_failing_seed;
  const failedTrials = [...strip.strip.codes].filter((c) => c === FAILED_CODE).length;
  const firstFailing = strip.strip.codes.indexOf(FAILED_CODE);
  const cancel = async () => {
    try {
      const r = await api.cancel(run.id);
      setCancelMsg(r.cancelled ? 'Cancelled' : 'Already finished');
      detail.reload();
    } catch (e) {
      setCancelMsg(e instanceof Error ? e.message : String(e));
    }
  };
  return (
    <>
      <RunHeader
        run={run}
        completion={properties.page?.header.completion}
        inputId={activity.inputId}
        setUp={live && run.trials === 0 ? activity.setUp : undefined}
        updatedAt={detail.updatedAt}
        starts={activity.starts}
      />
      {run.error && <p className="error" role="alert">{run.error}</p>}
      {detail.data && (
        <ErrorBoundary label="What this run shows" onRetry={detail.reload}>
          <RunPanel detail={detail.data} page={properties.page} />
        </ErrorBoundary>
      )}
      <RunNextSteps run={run} failures={failures} firstFailing={firstFailing < 0 ? undefined : firstFailing} onCancel={live ? cancel : undefined} />
      {cancelMsg && <p className="muted" role="status">{cancelMsg}</p>}
      {tab !== 'seeds' && (
        <ErrorBoundary label="Trials at a glance" onRetry={strip.reload}>
          <Trace runId={run.id} model={strip} />
        </ErrorBoundary>
      )}
      {undecided ? <Loading what="what this run recorded" /> : <Tabs
        label="Run sections"
        idPrefix="run"
        tabs={runTabsFrom(first).map((t) => (t.id === 'failures' ? { ...t, count: failures.length } : t))}
        selected={tab}
        // The open tab may have put more into the address, such as the filters of the seeds: pressing it again keeps that.
        onSelect={(next: string) => next !== tab && navigate(runTabPath(run.id, next as RunTabId, first))}
      >
        {tab === 'properties' && (
          <>
            <ErrorBoundary label="Property table" onRetry={properties.reload}>
              <PropertyOverviewPanel model={properties} />
            </ErrorBoundary>
            <ErrorBoundary label="Coverage chart">
              <CoveragePanel runId={run.id} live={live} />
            </ErrorBoundary>
          </>
        )}
        {tab === 'seeds' && (
          <>
            <SeedExplorer key={search} runId={run.id} live={live} firstFailingSeed={firstFailingSeed} strip={strip} />
            <ErrorBoundary label="Saved point">
              <RunPointsPanel runId={run.id} backend={run.backend} live={live} />
            </ErrorBoundary>
          </>
        )}
        {tab === 'output' && (
          <ErrorBoundary label="Output search">
            <OutputSearchPanel runId={run.id} />
          </ErrorBoundary>
        )}
        {tab === 'failures' && (
          <>
            {failures.length === 0 && <h2>Failures</h2>}
            {failures.length === 0 && <p className="muted">{noFailuresText({ live, headline: properties.page?.headline })}</p>}
            <FirstFailingSeed runId={run.id} seed={firstFailingSeed} />
            {(failures.length > 0 || run.state === 'failed') && (
              <ErrorBoundary label="Ways of failing">
                <WaysOfFailing runId={run.id} live={live} />
              </ErrorBoundary>
            )}
            {failures.length > 0 && <h2>{STORED_FAILURES}</h2>}
            {failures.length > 0 && failedTrials > failures.length && <p className="muted">{SOME_STORED}</p>}
            <ul className="stored-failures">
              {failures.map((f) => (
                <li key={f.id}>
                  <Link to={`/failures/${f.id}`}>{f.seed !== undefined && `Seed ${f.seed}: `}<GuestText text={headline(failureText(f.message, isFramed(run.backend)).what)} max={MESSAGE_CHARS} expandable={false} /></Link><RerunsMark message={f.message} isFramed={isFramed(run.backend)} /> <code className="record-id">{f.id}</code>
                  {f.shrunk_len > 0 && isStepwise(run.backend) && <span className="muted"> ({plural(f.shrunk_len, 'step', 'steps')})</span>}
                </li>
              ))}
            </ul>
          </>
        )}
        {tab === 'activity' && (
          <section>
            <h2>Activity</h2>
            <ActivityLog lines={activity.lines} />
          </section>
        )}
      </Tabs>}
    </>
  );
}
