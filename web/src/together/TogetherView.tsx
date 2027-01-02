import { useEffect, useMemo, useRef, useState } from 'react';
import { GuestText } from '../components/GuestText';
import { Link } from '../components/Layout';
import { runPath, type OutputLine } from '../router';
import { branchResult, OPEN_BRANCH } from '../savedPoint/branchWording';
import type { BranchPoint } from '../savedPoint/branches';
import { seconds, stepOf } from '../timeline/model';
import { eventName, faultCell, isExitCode, lostText, ownDetail } from '../timeline/timelineWording';
import type { TrialEvent } from '../timeline/types';
import { OUTPUT_LINE_CHARS, OUTPUT_MAX_CHARS } from '../trial/output';
import { nameOf } from '../trial/ServicePicker';
import type { StreamName } from '../trial/types';
import { matchText, outputOmitted, TEST_SERVICE } from '../wording';
import { around, filterRows, holds, isAt, quotedLine, stretchesOf, type LineRow, type Service, type Stretch } from './model';
import './together.css';
import * as w from './togetherWording';
import type { Together } from './useTogether';

const NAME_CHARS = 128;
const DETAIL_CHARS = 200;
const STREAMS: readonly StreamName[] = ['stdout', 'stderr'];

const Name = ({ text }: { text: string }) => <GuestText text={text} max={NAME_CHARS} expandable={false} />;

/** What the rail beside an event is drawn as: done by a fault, or ended by itself. */
const markOf = (e: TrialEvent): string => (stepOf(e) !== undefined ? ' tg-fault' : e.kind === 'end' ? ' tg-ended' : '');

function EventRow({ event: e }: { event: TrialEvent }) {
  const fault = faultCell(e);
  const detail = ownDetail(e);
  return (
    <p className={`tg-event${markOf(e)}`}>
      <span className="tg-time">{seconds(e.at_ns)}</span>
      <span>
        {e.service !== undefined && (
          <>
            <strong>
              <Name text={e.service} />
            </strong>
            {': '}
          </>
        )}
        {eventName(e) ?? <Name text={e.kind} />}
        {e.network !== undefined && (
          <>
            {', network '}
            <Name text={e.network} />
          </>
        )}
        {detail !== undefined && (
          <>
            {isExitCode(e) ? ', exit code ' : ', '}
            <GuestText text={detail} max={DETAIL_CHARS} expandable={false} />
          </>
        )}
        {fault !== '' && `. ${fault}`}
      </span>
    </p>
  );
}

function MomentRow({ point }: { point: BranchPoint }) {
  return (
    <li className="tg-moment">
      <strong>{w.MOMENT}</strong>
      {point.branches.map((b) => (
        <span key={b.run_id}>
          {branchResult(b)}{' '}
          <Link to={runPath(b.run_id)}>
            {OPEN_BRANCH}
            <span className="sr-only">{` ${b.run_id}`}</span>
          </Link>
        </span>
      ))}
    </li>
  );
}

interface LineProps {
  row: LineRow;
  /** The line above is of the same stream, so a narrow screen does not say its name again. */
  isSame: boolean;
  isHit: boolean;
  isTarget: boolean;
  /** The message of the failure quotes this line. */
  isNamed: boolean;
  target: React.RefObject<HTMLLIElement | null>;
}

function Line({ row: r, isSame, isHit, isTarget, isNamed, target }: LineProps) {
  const names = [r.isNote ? 'tg-note' : '', isHit || isTarget ? 'out-hit' : '', isNamed ? 'tg-named' : ''].filter((n) => n !== '').join(' ');
  return (
    <li ref={isTarget || isNamed ? target : undefined} aria-current={isTarget ? 'location' : undefined} className={`tg-line ${names}`}>
      <span className={isSame ? 'tg-who tg-same' : 'tg-who'}>
        <Name text={r.service.name} />
        {r.stream === 'stderr' && <span className="tg-stream"> stderr</span>}
      </span>
      <span className="ln" aria-hidden="true">
        {r.number}
      </span>
      <span className="tg-text">
        <GuestText text={r.text} max={isTarget ? OUTPUT_MAX_CHARS : OUTPUT_LINE_CHARS} expandable={false} />
        {isNamed && <span className="tg-named-note"> {w.NAMED}</span>}
      </span>
    </li>
  );
}

function StretchPart({ stretch: s, query, line, named, target }: { stretch: Stretch; query: string; line: OutputLine | undefined; named: LineRow | undefined; target: LineProps['target'] }) {
  return (
    <>
      {s.lines.length > 0 && (
        <div className={s.unordered === undefined ? 'tg-stretch' : 'tg-stretch tg-unordered'}>
          <p className="tg-by">{w.stretchText(s)}</p>
          <ol role="list">
            {s.lines.map((r, i) => {
              if (r.type === 'moment') return <MomentRow key={`m${r.point.key}`} point={r.point} />;
              if (r.type === 'lost') return <li key="lost" className="note">{lostText(r.count)}</li>;
              const above = s.lines[i - 1];
              const isSame = above?.type === 'line' && above.service.number === r.service.number && above.stream === r.stream;
              return <Line key={`${r.service.number}${r.stream}${r.number}`} row={r} isSame={isSame} isHit={holds(r, query)} isTarget={isAt(r, line)} isNamed={r === named} target={target} />;
            })}
          </ol>
        </div>
      )}
      {s.next !== undefined && <EventRow event={s.next} />}
    </>
  );
}

const optionName = (s: Service): string => {
  const name = nameOf({ guest: { name: s.name } });
  return s.number !== 0 ? name : s.name === TEST_SERVICE ? TEST_SERVICE : `${name} (${TEST_SERVICE.toLowerCase()})`;
};

function Omitted({ services, stream }: { services: readonly Service[]; stream: StreamName | undefined }) {
  const cuts = services.flatMap((s) => STREAMS.filter((name) => stream === undefined || stream === name).map((name) => ({ service: s, name, bytes: s.omitted?.[name] ?? 0 })));
  return cuts
    .filter((c) => c.bytes > 0)
    .map(({ service, name, bytes }) => (
      <p key={`${service.number}${name}`} className="muted">
        <Name text={service.name} />
        {` ${name}: ${outputOmitted(bytes)}.`}
      </p>
    ));
}

export interface TogetherViewProps {
  together: Extract<Together, { status: 'ready' }>;
  /** The line the address names. */
  line?: OutputLine;
  /** How the test itself ended: no event tells of it. */
  exitCode: number | null;
  signal: number | null;
  /** What failed, when the trial did: the list opens at the line it quotes, or at its end. */
  message?: string;
  onDownload: (stream: StreamName, service: number) => void;
}

/**
 * What all services of a trial wrote, with the events of the trial between the lines. It claims no more of the order than the record shows: each
 * part between two events says by when its lines had been written, and whether the order of its lines is certain.
 */
export function TogetherView({ together, line, exitCode, signal, message, onDownload }: TogetherViewProps) {
  const { rows, services, unplaced, momentsFailed } = together;
  const [chosen, setChosen] = useState<number>();
  const [stream, setStream] = useState<StreamName>();
  const [query, setQuery] = useState('');
  const [onlyHits, setOnlyHits] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const target = useRef<HTMLLIElement>(null);
  // A link to a line shows it whatever was chosen before.
  useEffect(() => {
    if (line === undefined) return;
    setChosen(undefined);
    setStream(undefined);
    setOnlyHits(false);
  }, [line?.service, line?.stream, line?.line]);
  useEffect(() => {
    if (target.current === null) return;
    if (line === undefined) return;
    target.current.scrollIntoView?.({ block: 'center' });
    box.current?.focus({ preventScroll: true });
  }, [line?.service, line?.stream, line?.line]);
  const named = useMemo(() => (message === undefined || line !== undefined ? undefined : quotedLine(rows, message)), [rows, message, line === undefined]);
  // Only the list scrolls: the page, and the keyboard, stay where the reader is.
  useEffect(() => {
    if (message === undefined || line !== undefined || box.current === null) return;
    const at = target.current;
    box.current.scrollTop = at === null ? box.current.scrollHeight : at.offsetTop - box.current.clientHeight / 2;
  }, [named, message, line === undefined]);
  const service = services.find((s) => s.number === chosen);
  const kept = useMemo(() => filterRows(rows, { service, stream, only: onlyHits ? query : '' }), [rows, service, stream, onlyHits, query]);
  const shown = useMemo(() => around(kept, line), [kept, line?.service, line?.stream, line?.line]);
  const stretches = useMemo(() => stretchesOf(shown.rows), [shown]);
  const hits = useMemo(() => kept.filter((r) => holds(r, query)).length, [kept, query]);
  const isMissing = line !== undefined && !rows.some((r) => isAt(r, line));
  const asked = services.find((s) => s.number === (line?.service ?? 0));
  const end = shown.later === 0 && (service === undefined || service.number === 0) ? w.endOfTest(exitCode, signal) : undefined;
  return (
    <div className="together">
      <details className="tg-how">
        <summary>{w.ORDER_SUMMARY}</summary>
        <p>{w.ORDER_NOTE}</p>
      </details>
      {isMissing && (
        <p role="alert">
          {asked === undefined ? w.NO_SUCH_SERVICE : <Name text={asked.name} />}
          {asked !== undefined && w.noSuchLine(line.stream, line.line)}
        </p>
      )}
      {unplaced.line > 0 && <p className="muted">{w.unplacedText(unplaced.line)}</p>}
      {unplaced.beside > 0 && <p className="muted">{w.besideText(unplaced.beside)}</p>}
      {momentsFailed && <p className="muted">{w.MOMENTS_NOT_LOADED}</p>}
      <div className="output-tools">
        <label>
          Service
          <select value={chosen ?? ''} onChange={(e) => setChosen(e.target.value === '' ? undefined : Number(e.target.value))}>
            <option value="">{w.ALL_SERVICES}</option>
            {services.map((s) => (
              <option key={s.number} value={s.number}>
                {optionName(s)}
              </option>
            ))}
          </select>
        </label>
        <label>
          Stream
          <select value={stream ?? ''} onChange={(e) => setStream(STREAMS.find((s) => s === e.target.value))}>
            <option value="">{w.BOTH_STREAMS}</option>
            {STREAMS.map((s) => (
              <option key={s}>{s}</option>
            ))}
          </select>
        </label>
        <input type="search" aria-label="Find in output" placeholder="Find in output" value={query} onChange={(e) => setQuery(e.target.value)} />
        <label className="inline-check">
          <input type="checkbox" checked={onlyHits} onChange={(e) => setOnlyHits(e.target.checked)} />
          Only matching lines
        </label>
        {query !== '' && (
          <span className="muted" role="status">
            {matchText(hits)}
          </span>
        )}
      </div>
      <Omitted services={service === undefined ? services : [service]} stream={stream} />
      {shown.earlier + shown.later > 0 && <p className="muted">{w.trimmedText(shown.earlier, shown.later)}</p>}
      {shown.rows.length === 0 ? (
        <p className="muted">{w.NOTHING}</p>
      ) : (
        <div ref={box} className="tg-box" role="region" aria-label={w.LIST_LABEL} tabIndex={0}>
          {stretches.map((s) => (
            <StretchPart key={s.key} stretch={s} query={query} line={line} named={named} target={target} />
          ))}
          {end !== undefined && <p className={`tg-event${exitCode === 0 ? '' : ' tg-ended'}`}>{end}</p>}
        </div>
      )}
      {service === undefined ? (
        <p className="muted">{w.DOWNLOAD_HINT}</p>
      ) : (
        <p className="row">
          {STREAMS.map((s) => (
            <button key={s} type="button" className="secondary" onClick={() => onDownload(s, service.number)}>
              {`Download ${s}`}
            </button>
          ))}
        </p>
      )}
    </div>
  );
}
