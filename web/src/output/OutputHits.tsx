import { GuestText } from '../components/GuestText';
import { Link } from '../components/Layout';
import { outputLinePath } from '../router';
import { classMark } from '../wording';
import type { HitsSoFar } from './model';
import { ORDER_NOTE, hitsShown, outcomeLabel, timesInLine } from './outputWording';
import type { OutputContextLine, OutputHit } from './types';

/** The server already bounds each piece; this only keeps a wrong answer from filling the page. */
const PIECE_CHARS = 4000;
const CUT = '…';

const Text = ({ text }: { text: string }) => <GuestText text={text} max={PIECE_CHARS} expandable={false} />;

function ContextLine({ line }: { line: OutputContextLine }) {
  return (
    <span className="out-line">
      <span className="ln">{line.line}</span>
      <Text text={line.text} />
      {line.cut && CUT}
      {'\n'}
    </span>
  );
}

function Hit({ runId, hit }: { runId: string; hit: OutputHit }) {
  const g = hit.guest;
  const place = `Seed ${hit.seed}, trial ${hit.seq}, ${hit.stream} line ${hit.line}`;
  const to = outputLinePath(runId, hit.seq, hit.stream, hit.line, hit.service);
  return (
    <div className="output-hit">
      <p>
        {to === undefined ? place : <Link to={to}>{place}</Link>}{' '}
        {g.service !== undefined && (
          <>
            service <Text text={g.service} />{' '}
          </>
        )}
        <span className={`class-${hit.class}`}>{`${classMark(hit.class)} ${outcomeLabel(hit.class)}`}</span>
        <span className="muted">{timesInLine(hit.matches)}</span>
      </p>
      <pre className="output-tail">
        {g.context_before.map((l) => (
          <ContextLine key={l.line} line={l} />
        ))}
        <span className="out-line out-hit">
          <span className="ln">{hit.line}</span>
          {g.before_cut && CUT}
          <Text text={g.before} />
          <strong>
            <Text text={g.matched} />
          </strong>
          <Text text={g.after} />
          {g.after_cut && CUT}
          {'\n'}
        </span>
        {g.context_after.map((l) => (
          <ContextLine key={l.line} line={l} />
        ))}
      </pre>
    </div>
  );
}

interface Props {
  runId: string;
  hits: HitsSoFar;
  busy: boolean;
  onMore: () => void;
}

/** The lines that have the text, each with the lines around it and a link to its place in the trial's output. */
export function OutputHits({ runId, hits, busy, onMore }: Props) {
  const more = hits.cursor !== undefined;
  return (
    <section aria-labelledby="output-lines-title">
      <h3 id="output-lines-title">Lines</h3>
      <p>{hitsShown(hits.hits.length, more)}</p>
      <p className="muted">{ORDER_NOTE}</p>
      {hits.hits.map((h) => (
        <Hit key={`${h.seq}-${h.service ?? 0}-${h.stream}-${h.line}`} runId={runId} hit={h} />
      ))}
      {more && (
        <p>
          <button type="button" className="secondary" aria-disabled={busy} aria-busy={busy} onClick={onMore}>
            {busy ? 'Loading more lines…' : 'Load more lines'}
          </button>
        </p>
      )}
    </section>
  );
}
