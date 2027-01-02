import { useState } from 'react';
import { useRefusals } from '../abilities';
import { api } from '../api';
import { useReportMissing, useReportSubject } from '../PageStatus';
import { Crumbs } from '../components/Crumbs';
import { GuestText } from '../components/GuestText';
import { FailureConfirmation } from '../components/FailureConfirmation';
import { Loading, LoadFailed, NotFound } from '../components/Notices';
import { ReplayVerdict } from '../components/ReplayVerdict';
import { OtherMachineNote, ReplayAnyway } from '../replay/ReplayAnyway';
import { useReplay } from '../replay/useReplay';
import { Term } from '../glossary/Term';
import { runPath } from '../router';
import { usePolling } from '../usePolling';
import { failureText } from '../failureText';
import { FailureActions } from './FailureActions';
import { FailureSteps } from './FailureSteps';

const BUNDLE_NOTE = 'What is needed to run this failing trial again, and what it was made from. You do not have to read it: Download bundle saves it, to keep or to give to somebody else.';

const MESSAGE_CHARS = 2000;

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
  const replaying = useReplay(detail.data?.bundle);
  const { result: replay, error: replayError, machineChanged } = replaying;
  const [finding, setFinding] = useState<string>();
  useReportMissing(detail.notFound);
  useReportSubject(detail.data?.record.target);
  const refusals = useRefusals(detail.data?.record.target, detail.data?.bundle);

  if (detail.notFound) return <NotFound what="failure" />;
  if (detail.error) return <LoadFailed what="this failure" message={detail.error} network={detail.networkError} retries={false} />;
  if (!detail.data) return <Loading what="failure" title="Failure" />;
  const { record, steps, bundle, seed } = detail.data;
  const message = failureText(record.message);
  const ranNothing = replay?.ran === false;
  const stepsToShow = ranNothing ? steps : (replay?.steps ?? steps);

  // The dhyve backend stores a failing seed without steps.
  const hasSteps = record.shrunk_len > 0 || stepsToShow.length > 0;

  return (
    <>
      <Crumbs trail={[{ label: 'Failures', to: '/failures' }, { label: `Run of ${record.target}`, to: runPath(record.run_id) }, { label: 'Failure' }]} />
      <h1>{record.target}: {hasSteps ? 'shortest failing steps' : 'a stored failure'}</h1>
      <p><GuestText text={message.what} max={MESSAGE_CHARS} /></p>
      {message.how !== undefined && <p className="muted"><GuestText text={message.how} max={MESSAGE_CHARS} /></p>}
      <div className="actions">
        {refusals.replay === undefined && (
          <button ref={replaying.button} aria-disabled={replaying.going !== undefined} onClick={() => void replaying.run()}>
            {replaying.going === 'replay' ? 'Replaying…' : 'Replay'}
          </button>
        )}
        <button className="secondary" onClick={() => download(`${record.target}-${record.bundle_hash.slice(0, 8)}.hairspring`, bundle)}>
          Download bundle
        </button>
        <FailureActions record={record} seed={seed} finding={finding} bundle={bundle} />
      </div>
      {refusals.replay !== undefined && <p className="muted">{refusals.replay}</p>}
      {replaying.going !== undefined && <p className="muted" role="status">The server is replaying the failure.</p>}
      {replayError && <p className="error" role="alert">{replayError}</p>}
      {machineChanged !== undefined && <ReplayAnyway reason={machineChanged} pending={replaying.going === 'anyway'} onReplay={() => void replaying.runAnyway()} />}
      {replay && ranNothing && (
        <p role="status">
          Nothing was run: the bundle was recorded on another backend than this target's. This does not show the bug is fixed.
        </p>
      )}
      {replay && !ranNothing && <ReplayVerdict replay={replay} />}
      {replay && !ranNothing && <OtherMachineNote replay={replay} />}
      {hasSteps && <FailureSteps steps={stepsToShow} />}
      <FailureConfirmation failureId={id} refusal={refusals.confirm} wallSecs={refusals.confirmWallSecs} onFinding={setFinding} />
      <Term term="bundle" heading={{ id: 'bundle-heading' }}>Bundle</Term>
      <p className="muted">{BUNDLE_NOTE}</p>
      <pre className="log log-wrap" tabIndex={0} role="group" aria-label="Bundle text">{bundle}</pre>
    </>
  );
}
