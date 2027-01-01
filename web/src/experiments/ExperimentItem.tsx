import { useEffect, useRef, useState } from 'react';
import { ApiError } from '../api';
import { ErrorLine } from '../components/ErrorLine';
import { GuestText } from '../components/GuestText';
import { StatusBadge } from '../components/StatusBadge';
import { TimeStamp } from '../components/TimeStamp';
import { saveBlob } from '../saveBlob';
import { AFTER_LINE, placeOf } from '../savedPoint/branchWording';
import { usePolling } from '../usePolling';
import { endOf, experimentsApi, reached, type Experiment, type ExperimentAnswer } from './experimentsApi';
import * as w from './experimentWording';

const POLL_MS = 1000;
const LINES_AT_ONCE = 500;

function Moment({ experiment }: { experiment: Experiment }) {
  const { at } = experiment.request;
  const place = placeOf(at, reached(experiment));
  if ('branches' in at) return <>{place}</>;
  return (
    <>
      {AFTER_LINE} “<GuestText text={at.after_line.text} />”
      {place !== undefined && ` (${place})`}
    </>
  );
}

/** What was asked for, word by word: a list shows where each argument begins, which a joined line would hide. */
function AskedFor({ request }: { request: Experiment['request'] }) {
  if ('copy' in request) return <code><GuestText text={request.copy} /></code>;
  return (
    <ol className="experiment-words">
      {request.command.map((word, i) => (
        <li key={i}><code><GuestText text={word} /></code></li>
      ))}
    </ol>
  );
}

function End({ experiment }: { experiment: Experiment }) {
  if (experiment.state === 'running') return <>{w.RUNNING}</>;
  if (experiment.end === null) return <>{w.INTERRUPTED}</>;
  const end = endOf(experiment.end);
  if (end.kind === 'unknown') return <>{w.UNKNOWN_END}</>;
  if (end.kind !== 'done') return <>{end.kind === 'error' ? w.ENDED_IN_ERROR : w.NOT_DONE} <GuestText text={end.why} /></>;
  if (!('copy' in experiment.request)) return <>{w.commandEnd(end)}</>;
  return (
    <>
      {w.fileEnd(end)}
      {end.sha256 !== undefined && <> SHA-256 <code className="experiment-hash"><GuestText text={end.sha256} /></code></>}
    </>
  );
}

function Lines({ lines }: { lines: NonNullable<ExperimentAnswer['answer']>['lines'] }) {
  const [shown, setShown] = useState(LINES_AT_ONCE);
  if (lines.length === 0) return <p className="muted">{w.NO_OUTPUT}</p>;
  return (
    <>
      <p className="muted">{w.UNTRUSTED}</p>
      <pre className="experiment-output" tabIndex={0} role="group" aria-label="Output of the command">
        {lines.slice(0, shown).map((line, i) => (
          <span key={i} className={`experiment-line experiment-${line.stream}`}>
            <span className="experiment-stream">{w.STREAM_WORDS[line.stream]}</span>
            <span className="experiment-text">
              <GuestText text={line.text} />
              {'\n'}
            </span>
          </span>
        ))}
      </pre>
      {lines.length > shown && (
        <p className="row">
          <span className="muted">{w.linesShown(shown, lines.length)}</span>
          <button type="button" className="secondary" onClick={() => setShown((n) => n + LINES_AT_ONCE)}>{w.MORE_LINES}</button>
        </p>
      )}
    </>
  );
}

function SaveFile({ id }: { id: string }) {
  const [error, setError] = useState<string>();
  const [isGone, setGone] = useState(false);
  const save = () => {
    setError(undefined);
    experimentsApi
      .file(id)
      .then((bytes) => saveBlob(bytes, `experiment-${id}.bin`))
      .catch((e: unknown) => (e instanceof ApiError && e.status === 404 ? setGone(true) : setError(e instanceof Error ? e.message : String(e))));
  };
  if (isGone) return <p className="note" role="status">{w.GONE}</p>;
  return (
    <>
      <button type="button" className="secondary" onClick={save}>{w.SAVE_FILE}</button>
      {error !== undefined && <ErrorLine message={error} />}
    </>
  );
}

/** Asks for one experiment until it has ended, then shows what it answered while the server still keeps that. */
function Answer({ id, onRecord }: { id: string; onRecord: (e: Experiment) => void }) {
  const got = usePolling(() => experimentsApi.get(id), POLL_MS, (a) => a.experiment.state !== 'running');
  const { data } = got;
  useEffect(() => {
    if (data !== undefined) onRecord(data.experiment);
  }, [data, onRecord]);
  if (data === undefined) return got.error === undefined ? <p className="muted">{w.ASKING_ANSWER}</p> : <ErrorLine message={got.error} />;
  if (data.experiment.state === 'running') return got.error === undefined ? null : <ErrorLine message={got.error} />;
  // Why there is none is in the record too, unless the record could not be written.
  if (data.error !== undefined) return data.experiment.end === null ? <ErrorLine message={data.error} /> : null;
  const { end, request } = data.experiment;
  if (end === null || endOf(end).kind !== 'done') return null;
  if (data.answer === undefined) return <p className="note">{w.GONE}</p>;
  return 'copy' in request ? <SaveFile id={id} /> : <Lines lines={data.answer.lines} />;
}

interface Props {
  /** The record as the list has it. */
  readonly listed: Experiment;
  /** The reader has just started it. */
  readonly isNew: boolean;
  readonly onEnded: () => void;
}

export function ExperimentItem({ listed, isNew, onEnded }: Props) {
  const [latest, setLatest] = useState<Experiment>();
  const [isOpen, setOpen] = useState(isNew || listed.state === 'running');
  const wasRunning = useRef(listed.state === 'running');
  const experiment = latest ?? listed;
  const { state, request, end } = experiment;
  const isCopy = 'copy' in request;
  useEffect(() => {
    if (wasRunning.current && state !== 'running') {
      wasRunning.current = false;
      onEnded();
    }
  }, [state, onEnded]);
  const hasAnswer = state === 'ended' && end !== null && endOf(end).kind === 'done';
  return (
    <li className="experiment">
      <div className="experiment-head">
        <StatusBadge kind="experiment" />
        <span className="experiment-state">{w.STATE_WORDS[state]}</span>
        <span className="muted"><TimeStamp ms={experiment.started_at} /></span>
      </div>
      <dl>
        <div><dt>{isCopy ? w.FILE_TITLE : w.COMMAND_TITLE}</dt><dd><AskedFor request={request} /></dd></div>
        {request.service !== undefined && <div><dt>{w.SERVICE_TITLE}</dt><dd><GuestText text={request.service} /></dd></div>}
        <div><dt>Moment</dt><dd><Moment experiment={experiment} /></dd></div>
        <div><dt>Asked by</dt><dd><GuestText text={experiment.who} /></dd></div>
        <div><dt>{state === 'running' ? w.NOW : w.HOW_ENDED}</dt><dd><span role={isOpen ? 'status' : undefined}><End experiment={experiment} /></span></dd></div>
      </dl>
      {isOpen && <Answer id={listed.id} onRecord={setLatest} />}
      {hasAnswer && (
        <button type="button" className="linklike experiment-toggle" aria-expanded={isOpen} onClick={() => setOpen(!isOpen)}>
          {isOpen ? w.HIDE_ANSWER : isCopy ? w.SHOW_FILE : w.SHOW_ANSWER}
        </button>
      )}
    </li>
  );
}
