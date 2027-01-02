import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import type { OutputLine } from '../router';
import { isQuotedIn } from '../together/named';
import { findLines } from './output';
import { OutputPanel, shownPart, type TailState } from './OutputTail';
import { matchText } from '../wording';
import type { StreamName } from './types';

interface Props {
  /** The streams to offer, in tab order. */
  streams: readonly StreamName[];
  tails: Partial<Record<StreamName, TailState>>;
  omittedBytes: Record<StreamName, number>;
  /** The line the page was opened at: its stream is shown first, and the line is marked and brought into view. */
  target?: OutputLine;
  onDownload: (stream: StreamName) => void;
  /** Show the end of each stream first: a failed trial says there what went wrong. */
  atEnd?: boolean;
  /** What failed: until the reader chooses, the stream with the line that it quotes is shown. */
  message?: string;
}

const NO_HITS: ReadonlySet<number> = new Set();

/** The tab a key moves to, or undefined for a key that does not move between tabs. */
function targetIndex(key: string, from: number, count: number): number | undefined {
  if (key === 'ArrowRight') return (from + 1) % count;
  if (key === 'ArrowLeft') return (from - 1 + count) % count;
  if (key === 'Home') return 0;
  if (key === 'End') return count - 1;
  return undefined;
}

function hitsFor(state: TailState | undefined, query: string, line: number | undefined): ReadonlySet<number> {
  if (state?.status !== 'ready' || query === '') return NO_HITS;
  return new Set(findLines(shownPart(state.text, line).lines, query));
}

/**
 * The output of a trial: one stream at a time with a switch between them, numbered lines, and a find box that marks the
 * lines it matches. Every panel stays in the page and the others are hidden, so nothing about a stream is lost by
 * looking at the other. The find text is only ever compared with the lines, never shown as markup.
 */
export function OutputViewer({ streams, tails, omittedBytes, target, onDownload, atEnd = false, message }: Props) {
  const [active, setActive] = useState<StreamName>(target?.stream ?? streams[0] ?? 'stdout');
  const lineOf = (s: StreamName) => (target?.stream === s ? target.line : undefined);
  const opened = target?.stream;
  useEffect(() => {
    if (opened !== undefined) setActive(opened);
  }, [opened, target?.line]);
  const hasChosen = useRef(false);
  const choose = (s: StreamName) => {
    hasChosen.current = true;
    setActive(s);
  };
  const quoting = message === undefined || opened !== undefined ? undefined : streams.find((s) => tails[s]?.status === 'ready' && isQuotedIn(tails[s].text, message));
  useEffect(() => {
    if (quoting !== undefined && !hasChosen.current) setActive(quoting);
  }, [quoting]);
  const [query, setQuery] = useState('');
  const [onlyHits, setOnlyHits] = useState(false);
  const base = useId();
  const tabRefs = useRef(new Map<StreamName, HTMLButtonElement>());
  const onTabKey = (e: KeyboardEvent<HTMLButtonElement>, index: number) => {
    const next = targetIndex(e.key, index, streams.length);
    if (next === undefined) return;
    e.preventDefault();
    const stream = streams[next];
    choose(stream);
    tabRefs.current.get(stream)?.focus();
  };
  const hitSets = useMemo(() => new Map(streams.map((s) => [s, hitsFor(tails[s], query, target?.stream === s ? target.line : undefined)])), [streams, tails, query, target?.stream, target?.line]);
  const activeHits = hitSets.get(active) ?? NO_HITS;
  return (
    <div className="output-viewer">
      <div className="output-tools">
        <div role="tablist" aria-label="Output stream" className="output-tabs">
          {streams.map((s, index) => (
            <button key={s} ref={(el) => { if (el) tabRefs.current.set(s, el); else tabRefs.current.delete(s); }} tabIndex={s === active ? 0 : -1} onKeyDown={(e) => onTabKey(e, index)} type="button" role="tab" id={`${base}-tab-${s}`} aria-selected={s === active} aria-controls={`${base}-panel-${s}`} className={s === active ? 'tab tab-on' : 'tab'} onClick={() => choose(s)}>
              {s}
            </button>
          ))}
        </div>
        <input type="search" aria-label="Find in output" placeholder="Find in output" value={query} onChange={(e) => setQuery(e.target.value)} />
        <label className="inline-check">
          <input type="checkbox" checked={onlyHits} onChange={(e) => setOnlyHits(e.target.checked)} />
          Only matching lines
        </label>
        {query !== '' && (
          <span className="muted" role="status">
            {matchText(activeHits.size)}
          </span>
        )}
      </div>
      {streams.map((s) => (
        <div key={s} role="tabpanel" id={`${base}-panel-${s}`} aria-labelledby={`${base}-tab-${s}`} hidden={s !== active}>
          <OutputPanel stream={s} state={tails[s] ?? { status: 'absent' }} omittedBytes={omittedBytes[s]} hits={hitSets.get(s) ?? NO_HITS} onlyHits={onlyHits} target={lineOf(s)} onDownload={onDownload} atEnd={atEnd && s === active} />
        </div>
      ))}
    </div>
  );
}
