import { useEffect, useState } from 'react';
import { Crumbs } from '../components/Crumbs';
import { ErrorBoundary } from '../components/ErrorBoundary';
import { ErrorLine } from '../components/ErrorLine';
import { Loading, LoadFailed, NotFound } from '../components/Notices';
import { EarlierExperiments, useEarlierExperiments } from '../experiments/EarlierExperiments';
import { ExperimentsPanel } from '../experiments/ExperimentsPanel';
import { execAccess } from '../me';
import { useMe } from '../meStore';
import { useReportMissing, useReportSubject } from '../PageStatus';
import { outputLineFromSearch, runPath, useSearch } from '../router';
import { usePolling } from '../usePolling';
import { Trace } from '../seeds/Trace';
import { useStrip } from '../seeds/useStrip';
import { canLeaveOut } from '../timeline/model';
import { useTogether } from '../together/useTogether';
import { trialApi } from './api';
import { FailingNeighbours } from './FailingNeighbours';
import { TrialActions } from './TrialActions';
import { outputPart } from './outputPart';
import { isApart, TrialView } from './TrialView';
import { downloadOutput, useOutputTails, useRun, useRunContext, useTrialDetail } from './useTrial';
import type { StreamName } from './types';

const LOOKUP_RETRY_MS = 30_000;

function Loaded({ runId, seq }: { runId: string; seq: number }) {
  const detail = useTrialDetail(runId, seq);
  const context = useRunContext(runId);
  const run = useRun(runId);
  const target = run.data?.target;
  const targetLookup = { ...run, data: target };
  const strip = useStrip(runId, false);
  const search = useSearch();
  const line = outputLineFromSearch(search);
  const [service, setService] = useState(line?.service ?? 0);
  // A link to a line of another service shows that service.
  useEffect(() => setService(outputLineFromSearch(search)?.service ?? 0), [search]);
  const part = detail.data === undefined ? undefined : outputPart(detail.data, service);
  const together = useTogether(runId, seq, detail.data);
  const tails = useOutputTails(runId, seq, isApart(together) ? (part?.output_streams ?? []) : [], service);
  const execLimits = execAccess(useMe());
  const earlier = useEarlierExperiments(runId, seq);
  const [downloadError, setDownloadError] = useState<string>();
  useReportMissing(detail.notFound);
  useReportSubject(target);

  if (detail.notFound) return <NotFound what="trial" />;
  if (detail.error && !detail.data) return <LoadFailed what="this trial" message={detail.error} network={detail.networkError} />;
  if (!detail.data) return <Loading what="trial" title="Trial" />;
  const onDownload = (stream: StreamName, of = service) => {
    setDownloadError(undefined);
    downloadOutput(runId, seq, stream, of).catch((e: unknown) => setDownloadError(e instanceof Error ? e.message : String(e)));
  };
  return (
    <>
      <TrialView
        detail={detail.data}
        target={target}
        run={run.data}
        context={context}
        tails={tails}
        onDownload={onDownload}
        line={line}
        service={service}
        onService={setService}
        together={together}
        experiments={(execLimits && <ExperimentsPanel key={`${runId}:${seq}`} runId={runId} trial={seq} limits={execLimits} target={targetLookup} hasServices={detail.data.output_services !== undefined} guest={detail.data.guest} />) ?? (earlier && <EarlierExperiments key={`${runId}:${seq}`} {...earlier} />)}
        actions={
          <>
            <Trace runId={runId} model={strip} here={seq} />
            <FailingNeighbours runId={runId} codes={strip.strip.codes} seq={seq} />
            <TrialActions runId={runId} trial={detail.data.trial} failureId={detail.data.failure_id} context={context} target={target} hadFaults={canLeaveOut(detail.data.guest.faults)} />
          </>
        }
      />
      {downloadError !== undefined && <ErrorLine message={downloadError} />}
    </>
  );
}

/** The failure page for one trial of a run, by sequence number. */
export function TrialPage({ runId, seq }: { runId: string; seq: number }) {
  return (
    <ErrorBoundary label="Failure page">
      <Loaded runId={runId} seq={seq} />
    </ErrorBoundary>
  );
}

/** The failure page for the trial that ran a seed: the seed is looked up once, then the trial page is shown. */
export function SeedPage({ runId, seed }: { runId: string; seed: string }) {
  const lookup = usePolling(() => trialApi.seqOfSeed(runId, seed).then((seq) => ({ seq })), LOOKUP_RETRY_MS, () => true);
  useReportMissing(lookup.notFound);
  if (lookup.notFound) return <NotFound what="run" />;
  if (lookup.error && !lookup.data) return <LoadFailed what="this seed" message={lookup.error} network={lookup.networkError} />;
  if (!lookup.data) return <Loading what="seed" title="Trial" />;
  if (lookup.data.seq === undefined) {
    return (
      <>
        <Crumbs trail={[{ label: 'Runs', to: '/runs' }, { label: 'Run', to: runPath(runId) }, { label: `Seed ${seed}` }]} />
        <h1>No stored trial</h1>
        <p className="muted">This run has no stored trial for that seed. Trial rows are kept for recent runs only.</p>
      </>
    );
  }
  return <TrialPage runId={runId} seq={lookup.data.seq} />;
}
