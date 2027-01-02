import { Crumbs } from '../components/Crumbs';
import { ErrorBoundary } from '../components/ErrorBoundary';
import { Loading, LoadFailed, NotFound } from '../components/Notices';
import { Case } from '../failure/Case';
import { useStoredFailure } from '../failure/useCase';
import { useReportMissing } from '../PageStatus';
import { runPath } from '../router';
import { usePolling } from '../usePolling';
import { trialApi } from './api';
import { useTrialDetail } from './useTrial';

const LOOKUP_RETRY_MS = 30_000;

function Loaded({ runId, seq }: { runId: string; seq: number }) {
  const detail = useTrialDetail(runId, seq);
  const failure = useStoredFailure(detail.data?.failure_id ?? undefined);
  useReportMissing(detail.notFound);
  if (detail.notFound) return <NotFound what="trial" />;
  if (detail.error && !detail.data) return <LoadFailed what="this trial" message={detail.error} network={detail.networkError} />;
  if (!detail.data) return <Loading what="trial" title="Trial" />;
  return <Case runId={runId} under="runs" trial={{ status: 'ready', data: detail.data }} failure={failure} />;
}

/** The page of one trial of a run, by sequence number, with its stored failure when it has one. */
export function TrialPage({ runId, seq }: { runId: string; seq: number }) {
  return (
    <ErrorBoundary label="Trial page">
      <Loaded runId={runId} seq={seq} />
    </ErrorBoundary>
  );
}

/** The page of the trial that ran a seed: the seed is looked up once, then the trial page is shown. */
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
