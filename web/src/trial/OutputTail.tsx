import { useEffect, useRef } from 'react';
import { GuestText } from '../components/GuestText';
import { lineNotKept, OUTPUT_HOW, OUTPUT_ORDER_NOTE, outputOmitted, outputTrimmed } from '../wording';
import { OUTPUT_LINE_CHARS, OUTPUT_MAX_CHARS, prepareAt, prepareTail, type PreparedTail } from './output';
import type { StreamName } from './types';

const ERROR_CHARS = 300;

export type TailState =
  | { status: 'loading' }
  | { status: 'absent' }
  | { status: 'error'; error: string }
  | { status: 'ready'; text: string };

interface Props {
  stream: StreamName;
  state: TailState;
  /** Bytes the capture cut from the middle of the stream (its head and tail halves were kept). */
  omittedBytes: number;
  /** Indexes (into the lines shown) of the lines the reader's search matched. */
  hits: ReadonlySet<number>;
  /** Show only the matched lines, each keeping its own number. */
  onlyHits: boolean;
  /** The line the page was opened at, by its number in the kept text. */
  target?: number;
  onDownload: (stream: StreamName) => void;
  /** Scroll the box to its end when it is first shown. */
  atEnd?: boolean;
}

/** The part of a stream's text that is shown: around the line the page was opened at, or else its end. */
export function shownPart(text: string, target: number | undefined): PreparedTail {
  return target === undefined ? prepareTail(text) : prepareAt(text, target);
}

type BodyProps = Pick<Props, 'stream' | 'state' | 'hits' | 'onlyHits' | 'target' | 'atEnd'>;

function Lines({ stream, tail, hits, onlyHits, target, atEnd }: Omit<BodyProps, 'state'> & { tail: PreparedTail }) {
  const box = useRef<HTMLPreElement>(null);
  const line = useRef<HTMLSpanElement>(null);
  // Opened at a line: bring it into view, and put the keyboard in the box that scrolls it.
  useEffect(() => {
    if (target === undefined || line.current === null) return;
    line.current.scrollIntoView?.({ block: 'center' });
    box.current?.focus({ preventScroll: true });
  }, [target, stream]);
  const wasAtEnd = useRef(false);
  // Only the box scrolls, and only the first time: a reader who comes back to it finds it where it was left.
  useEffect(() => {
    if (atEnd !== true || target !== undefined || box.current === null || wasAtEnd.current) return;
    wasAtEnd.current = true;
    box.current.scrollTop = box.current.scrollHeight;
  }, [atEnd, target, stream]);
  return (
    <pre ref={box} className="output-tail" tabIndex={0} role="group" aria-label={`${stream} tail`}>
      {tail.lines.map((text, i) => {
        const number = tail.firstLine + i;
        const isTarget = number === target;
        return onlyHits && !hits.has(i) ? null : (
          <span key={i} ref={isTarget ? line : undefined} aria-current={isTarget ? 'location' : undefined} className={hits.has(i) || isTarget ? 'out-line out-hit' : 'out-line'}>
            <span className="ln" aria-hidden="true">
              {number}
            </span>
            {/* The line the page was opened at is shown whole: what the link is about can be anywhere in it. */}
            <GuestText text={text} max={isTarget ? OUTPUT_MAX_CHARS : OUTPUT_LINE_CHARS} expandable={false} />
            {'\n'}
          </span>
        );
      })}
    </pre>
  );
}

function Body({ state, target, ...rest }: BodyProps) {
  if (state.status === 'loading') return <p className="muted">Loading output…</p>;
  if (state.status === 'absent') return <p className="muted">Nothing was kept for this stream.</p>;
  if (state.status === 'error') {
    return (
      <p className="error" role="alert">
        Output could not be loaded: <GuestText text={state.error} max={ERROR_CHARS} expandable={false} />
      </p>
    );
  }
  const tail = shownPart(state.text, target);
  if (tail.lines.length === 0 && tail.charsDropped === 0) return <p className="muted">This stream was empty.</p>;
  const isTrimmed = tail.charsDropped > 0 || tail.linesDropped > 0 || tail.linesAfter > 0;
  const isMissing = target !== undefined && target >= tail.firstLine + tail.lines.length;
  return (
    <>
      {isMissing && <p role="alert">{lineNotKept(target)}</p>}
      {isTrimmed && <p className="muted">{outputTrimmed(tail.charsDropped, tail.linesDropped, tail.linesAfter)}</p>}
      <Lines tail={tail} target={target} {...rest} />
    </>
  );
}

/** One kept output stream: escaped text only, bounded, with what was cut said aloud and a download for the rest. */
export function OutputPanel({ stream, state, omittedBytes, hits, onlyHits, target, onDownload, atEnd }: Props) {
  return (
    <div className="output-stream">
      <details>
        <summary>{OUTPUT_HOW}</summary>
        <p className="muted">{`${stream} (escaped, 64 KiB kept at most). ${OUTPUT_ORDER_NOTE}`}</p>
      </details>
      {omittedBytes > 0 && <p className="muted">{outputOmitted(omittedBytes)}.</p>}
      <Body stream={stream} state={state} hits={hits} onlyHits={onlyHits} target={target} atEnd={atEnd} />
      <button type="button" className="secondary" onClick={() => onDownload(stream)}>
        {`Download ${stream}`}
      </button>
    </div>
  );
}
