import { useState } from 'react';
import { useRefusals } from '../abilities';
import { api } from '../api';
import { useReportMissing } from '../PageStatus';
import { Crumbs } from '../components/Crumbs';
import { FailureConfirmation } from '../components/FailureConfirmation';
import { Loading, LoadFailed, NotFound } from '../components/Notices';
import { ReplayVerdict } from '../components/ReplayVerdict';
import type { ReplayResult } from '../types';
import { Term } from '../glossary/Term';
import { runPath } from '../router';
import { usePolling } from '../usePolling';
import { FailureActions } from './FailureActions';
import { FailureSteps } from './FailureSteps';

const BUNDLE_NOTE = 'What is needed to run this failing trial again, and what it was made from. You do not have to read it: Download bundle saves it, to keep or to give to somebody else.';

function download(name: string, text: string) {
  const url = URL.createObjectURL(new Blob([text], { type: 'text/plain' }));
  const a = document.createElement('a');
  a.href = url;
  a.download = name;
  a.click();
  URL.revokeObjectURL(url);
}

export function FailurePage({ id }: { id: string }) {
  const detail = usePolling(() => api.failure(id), 3_600_000, () => true);
  const [replay, setReplay] = useState<ReplayResult>();
  const [replayError, setReplayError] = useState<string>();
  useReportMissing(detail.notFound);
  const refusals = useRefusals(detail.data?.record.target, detail.data?.bundle);

  if (detail.notFound) return <NotFound what="failure" />;
  if (detail.error) return <LoadFailed what="this failure" message={detail.error} network={detail.networkError} retries={false} />;
  if (!detail.data) return <Loading what="failure" title="Failure" />;
  const { record, steps, bundle } = detail.data;
  const ranNothing = replay?.ran === false;
  const stepsToShow = ranNothing ? steps : (replay?.steps ?? steps);

  // The dhyve backend stores a failing seed without steps.
  const hasSteps = record.shrunk_len > 0 || stepsToShow.length > 0;

  const runReplay = async () => {
    try {
      setReplayError(undefined);
      setReplay(await api.replay(bundle));
    } catch (e) {
      setReplayError(e instanceof Error ? e.message : String(e));
    }
  };
  return (
    <>
      <Crumbs trail={[{ label: 'Runs', to: '/runs' }, { label: record.target, to: runPath(record.run_id) }, { label: 'Failure' }]} />
      <h1>{record.target}: {hasSteps ? 'shortest failing steps' : 'a stored failure'}</h1>
      <p>{record.message}</p>
      <div className="actions">
        {refusals.replay === undefined && <button onClick={runReplay}>Replay</button>}
        <button className="secondary" onClick={() => download(`${record.target}-${record.bundle_hash.slice(0, 8)}.hairspring`, bundle)}>
          Download bundle
        </button>
        <FailureActions record={record} bundle={bundle} />
      </div>
      {refusals.replay !== undefined && <p className="muted">{refusals.replay}</p>}
      {replayError && <p className="error" role="alert">{replayError}</p>}
      {replay && ranNothing && (
        <p role="status">
          Nothing was run: the bundle was recorded on another backend than this target's. This does not show the bug is fixed.
        </p>
      )}
      {replay && !ranNothing && <ReplayVerdict replay={replay} />}
      {hasSteps && <FailureSteps steps={stepsToShow} />}
      <FailureConfirmation failureId={id} refusal={refusals.confirm} wallSecs={refusals.confirmWallSecs} />
      <Term term="bundle" heading={{ id: 'bundle-heading' }}>Bundle</Term>
      <p className="muted">{BUNDLE_NOTE}</p>
      <pre className="log log-wrap" tabIndex={0} role="group" aria-label="Bundle text">{bundle}</pre>
    </>
  );
}
