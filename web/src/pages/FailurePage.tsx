import { api } from '../api';
import { ErrorBoundary } from '../components/ErrorBoundary';
import { Loading, LoadFailed, NotFound } from '../components/Notices';
import { Case } from '../failure/Case';
import { useSeqOfSeed, useTrialOf } from '../failure/useCase';
import { useReportMissing } from '../PageStatus';
import type { FailureDetail } from '../types';
import { usePolling } from '../usePolling';

const ONCE_MS = 3_600_000;

/** The trial is found by the seed of the failure. A run that kept no such trial leaves the page with what the failure has. */
function WithTrial({ failure }: { failure: FailureDetail }) {
  const { run_id: runId } = failure.record;
  const trial = useTrialOf(runId, useSeqOfSeed(runId, failure.seed));
  return <Case runId={runId} under="failures" trial={trial} failure={{ status: 'ready', data: failure }} />;
}

function Loaded({ id }: { id: string }) {
  const detail = usePolling(() => api.failure(id), ONCE_MS, () => true);
  useReportMissing(detail.notFound);
  if (detail.notFound) return <NotFound what="failure" />;
  if (detail.error) return <LoadFailed what="this failure" message={detail.error} network={detail.networkError} retries={false} />;
  if (!detail.data) return <Loading what="failure" title="Failure" />;
  return <WithTrial failure={detail.data} />;
}

/** The page of one stored failure: what its trial recorded, and beside it replay, confirmation and bundle. */
export function FailurePage({ id }: { id: string }) {
  return (
    <ErrorBoundary label="Failure page">
      <Loaded id={id} />
    </ErrorBoundary>
  );
}
