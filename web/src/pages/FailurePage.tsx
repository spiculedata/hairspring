import { useState } from 'react';
import { useRefusals } from '../abilities';
import { api } from '../api';
import { useReportMissing } from '../PageStatus';
import { FailureConfirmation } from '../components/FailureConfirmation';
import { Link } from '../components/Layout';
import { Loading, LoadFailed, NotFound } from '../components/Notices';
import { ReplayVerdict } from '../components/ReplayVerdict';
import type { ReplayResult } from '../types';
import { usePolling } from '../usePolling';
import { FailureActions } from './FailureActions';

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
  const [open, setOpen] = useState<number>();
  useReportMissing(detail.notFound);
  const refusals = useRefusals(detail.data?.record.target, detail.data?.bundle);

  if (detail.notFound) return <NotFound what="failure" />;
  if (detail.error) return <LoadFailed what="this failure" message={detail.error} network={detail.networkError} retries={false} />;
  if (!detail.data) return <Loading what="failure" />;
  const { record, steps, bundle } = detail.data;
  const ranNothing = replay?.ran === false;
  const stepsToShow = ranNothing ? steps : (replay?.steps ?? steps);

  return (
    <>
      <p>
        <Link to={`/runs/${record.run_id}`}>← Run</Link>
      </p>
      <h1>{record.target}: shortest failing steps</h1>
      <p>{record.message}</p>
      <FailureActions record={record} bundle={bundle} />
      <div className="row">
        {refusals.replay === undefined && (
          <button
            onClick={async () => {
              try {
                setReplayError(undefined);
                setReplay(await api.replay(bundle));
              } catch (e) {
                setReplayError(e instanceof Error ? e.message : String(e));
              }
            }}
          >
            Replay
          </button>
        )}
        <button onClick={() => download(`${record.target}-${record.bundle_hash.slice(0, 8)}.hairspring`, bundle)}>Download bundle</button>
      </div>
      {refusals.replay !== undefined && <p className="muted">{refusals.replay}</p>}
      {replayError && <p className="error" role="alert">{replayError}</p>}
      {replay && ranNothing && (
        <p role="status">
          Nothing was run: the bundle was recorded on another backend than this target's. This does not show the bug is fixed.
        </p>
      )}
      {replay && !ranNothing && replay.other_failure !== undefined && (
        <p role="status">
          Failed on replay, but not as recorded: {replay.other_failure}. This is not the recorded failure, and it does not show the bug is fixed.
        </p>
      )}
      {replay && !ranNothing && replay.other_failure === undefined && replay.inconclusive !== undefined && (
        <p role="status">The replay shows nothing either way: {replay.inconclusive}</p>
      )}
      {replay && !ranNothing && replay.other_failure === undefined && replay.inconclusive === undefined && <ReplayVerdict failedAgain={replay.reproduced} />}
      <FailureConfirmation failureId={id} refusal={refusals.confirm} wallSecs={refusals.confirmWallSecs} />
      <ol className="timeline">
        {stepsToShow.map((s) => (
          <li key={s.index}>
            <button className="linklike" aria-expanded={open === s.index} onClick={() => setOpen(open === s.index ? undefined : s.index)}>
              <span className="step-n">{s.index + 1}</span> {s.label}
            </button>
            {open === s.index && <pre className="state">{s.state}</pre>}
          </li>
        ))}
      </ol>
      <h2>Bundle</h2>
      <pre className="log" tabIndex={0} role="group" aria-label="Bundle text">{bundle}</pre>
    </>
  );
}
