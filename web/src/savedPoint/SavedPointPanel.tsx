import { useMemo } from 'react';
import { Link } from '../components/Layout';
import { Loading, LoadFailed } from '../components/Notices';
import { trialPath } from '../router';
import { seedsPath } from '../seeds/filters';
import type { StripCode } from '../seeds/strip';
import { useSeedTrials } from '../seeds/useSeedTrials';
import { useStrip } from '../seeds/useStrip';
import type { TrialVerdict } from '../trial/types';
import { codeMark } from '../wording';
import { hasSharedPoint, linesOf, MAX_SINGLE_LINES, type PointLine } from './pointModel';
import * as w from './pointWording';
import './savedPoint.css';

const NO_FILTERS = {};

/** The explorer's filter that lists a group's seeds. A group with no exact filter has no link. */
const GROUP_FILTER: Partial<Record<StripCode, TrialVerdict>> = { v: 'violation', x: 'infra', u: 'unusable', e: 'pass' };

function linePath(runId: string, line: PointLine): string | undefined {
  if (line.kind === 'seed') return trialPath(runId, line.seq);
  const verdict = GROUP_FILTER[line.code];
  return verdict && seedsPath(runId, { verdict });
}

function Line({ runId, line }: { runId: string; line: PointLine }) {
  const to = linePath(runId, line);
  const name = w.lineName(line);
  return (
    <li className={`point-line point-line-${line.kind} point-code-${line.code === '-' ? 'none' : line.code}`}>
      <span className="point-end" aria-hidden="true">{codeMark(line.code)}</span>
      <span className="point-text">
        {line.kind === 'seed' && to !== undefined ? <Link to={to}>{name}</Link> : name}{' '}
        <span className="point-result">{w.resultLabel(line.code)}</span>
        {line.kind === 'group' && to !== undefined && (
          <>
            {' '}
            <Link to={to}>
              {w.POINT_SHOW}
              <span className="sr-only">{`: ${name}, ${w.resultLabel(line.code)}`}</span>
            </Link>
          </>
        )}
      </span>
    </li>
  );
}

/** Loads the run's results and draws them. Its own component, so a backend with no saved point sends no request. */
function PointGraph({ runId, live }: { runId: string; live: boolean }) {
  const { strip, loading, error } = useStrip(runId, live);
  // Only for the seeds' names: without them the lines are named by trial, so a failure here is not worth an alert.
  const { rows } = useSeedTrials(runId, NO_FILTERS, live);
  const lines = useMemo(() => linesOf(strip.codes, new Map(rows.map((r) => [r.seq, r.seed]))), [strip.codes, rows]);

  if (lines.length === 0) {
    if (error !== undefined) return <LoadFailed what="the run's seeds" message={error} />;
    if (loading) return <Loading what="seeds" />;
    return <p className="muted">{live ? w.POINT_WAITING : w.POINT_NONE_JUDGED}</p>;
  }
  return (
    <>
      {error !== undefined && <LoadFailed what="the newest seeds" message={error} />}
      <p>{w.POINT_CAPTION}</p>
      {strip.codes.length > MAX_SINGLE_LINES && <p className="muted">{w.POINT_GROUPED}</p>}
      <div className="point-graph">
        <p className="point-root">
          <span className="point-dot" aria-hidden="true" />
          <span>
            <strong>{w.POINT_NAME}</strong> <span className="muted">{w.POINT_DETAIL}</span>
          </span>
        </p>
        <ul className="point-lines" aria-label={w.POINT_LIST_LABEL}>
          {lines.map((line) => (
            <Line key={line.kind === 'seed' ? `s${line.seq}` : `g${line.code}`} runId={runId} line={line} />
          ))}
        </ul>
      </div>
      {strip.codes.includes('e') && <p className="muted">{w.POINT_EXCLUDED_NOTE}</p>}
      {strip.truncated && <p className="muted">{w.pointTruncated(strip.codes.length)}</p>}
    </>
  );
}

/** The run page's picture of what its seeds start from: one saved point and a line for each seed, or why there is none. */
export function SavedPointPanel({ runId, backend, live }: { runId: string; backend: string; live: boolean }) {
  return (
    <section className="saved-point" aria-labelledby="saved-point-title">
      <h2 id="saved-point-title">{w.POINT_TITLE}</h2>
      {hasSharedPoint(backend) ? (
        <PointGraph runId={runId} live={live} />
      ) : (
        <p className="muted">{w.noTree(backend)}</p>
      )}
    </section>
  );
}
