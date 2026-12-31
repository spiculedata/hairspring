import { useMemo } from 'react';
import { useSharesStart } from '../abilities';
import { Link } from '../components/Layout';
import { Loading, LoadFailed } from '../components/Notices';
import { trialPath } from '../router';
import { seedsPath } from '../seeds/filters';
import { UNKNOWN_CODE, type StripCode } from '../seeds/strip';
import { useSeedTrials } from '../seeds/useSeedTrials';
import { useStrip } from '../seeds/useStrip';
import type { TrialVerdict } from '../trial/types';
import { codeMark } from '../wording';
import { linesOf, MAX_SINGLE_LINES, type PointLine } from './pointModel';
import * as w from './pointWording';
import './savedPoint.css';

const NO_FILTERS = {};

/** The explorer's filter that lists a group's seeds. A group with no exact filter has no link. */
const GROUP_FILTER: Partial<Record<StripCode, TrialVerdict>> = { v: 'violation', x: 'infra', u: 'unusable', e: 'pass' };

function linePath(runId: string, line: PointLine): string | undefined {
  if (line.code === UNKNOWN_CODE) return undefined;
  if (line.kind === 'seed') return trialPath(runId, line.seq);
  const verdict = GROUP_FILTER[line.code];
  // The seeds before a "more" group have lines of their own, so its list starts after them.
  return verdict && seedsPath(runId, { verdict, ...(line.more && { from: line.first }) });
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

/** Other words for the point itself, for a run whose seeds do not start from the ordinary one. */
export interface PointRoot {
  readonly name?: string;
  readonly detail?: string;
  readonly caption?: string;
}

/** The drawing of a run that has results. Only here are the trials asked for, and only to name the lines by seed. */
function PointTree({ runId, live, codes, root }: { runId: string; live: boolean; codes: string; root: PointRoot | undefined }) {
  // Without the rows the lines are named by trial, so a failure to load them is not worth an alert.
  const { rows } = useSeedTrials(runId, NO_FILTERS, live);
  const lines = useMemo(() => linesOf(codes, new Map(rows.map((r) => [r.seq, r.seed]))), [codes, rows]);
  const grouped = codes.length > MAX_SINGLE_LINES;
  return (
    <>
      <p>{root?.caption ?? w.POINT_CAPTION}</p>
      {grouped && <p className="muted">{lines.some((l) => l.kind === 'seed') ? `${w.POINT_GROUPED} ${w.POINT_FIRST_FAILURES}` : w.POINT_GROUPED}</p>}
      <div className="point-graph">
        <p className="point-root">
          <span className="point-dot" aria-hidden="true" />
          <span>
            <strong>{root?.name ?? w.POINT_NAME}</strong> <span className="muted">{root?.detail ?? w.POINT_DETAIL}</span>
          </span>
        </p>
        {/* The role is stated because Safari drops it from a list that is drawn without markers. */}
        <ul className="point-lines" role="list" aria-label={w.POINT_LIST_LABEL}>
          {lines.map((line) => (
            <Line key={line.kind === 'seed' ? `s${line.seq}` : `g${line.code}`} runId={runId} line={line} />
          ))}
        </ul>
      </div>
      {codes.includes('x') && <p className="muted">{w.POINT_INFRA_NOTE}</p>}
      {codes.includes('e') && <p className="muted">{w.POINT_EXCLUDED_NOTE}</p>}
    </>
  );
}

/** Loads the run's results. Its own component, so a backend with no saved point sends no request. */
function PointGraph({ runId, live, root }: { runId: string; live: boolean; root: PointRoot | undefined }) {
  const { strip, loading, error } = useStrip(runId, live);
  if (strip.codes.length === 0) {
    if (error !== undefined) return <LoadFailed what="the run's seeds" message={error} />;
    if (loading) return <Loading what="seeds" />;
    return <p className="muted">{live ? w.POINT_WAITING : w.POINT_NONE_STORED}</p>;
  }
  return (
    <>
      {error !== undefined && <LoadFailed what="the newest seeds" message={error} />}
      <PointTree runId={runId} live={live} codes={strip.codes} root={root} />
      {strip.truncated && <p className="muted">{w.pointTruncated(strip.codes.length)}</p>}
    </>
  );
}

/**
 * The run page's picture of what its seeds start from: one saved point and a line for each seed. Only for a backend that the
 * server says starts them so; for any other the section is left out.
 */
export function SavedPointPanel({ runId, backend, live, root }: { runId: string; backend: string; live: boolean; root?: PointRoot }) {
  if (!useSharesStart(backend)) return null;
  return (
    <section className="saved-point" aria-labelledby="saved-point-title">
      <h2 id="saved-point-title">{w.POINT_TITLE}</h2>
      <PointGraph runId={runId} live={live} root={root} />
    </section>
  );
}
