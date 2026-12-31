import { GuestText } from '../components/GuestText';
import { Link } from '../components/Layout';
import { runPath, trialPath } from '../router';
import { byPoint, byTrial, isGoingOn, type Branch, type BranchPoint } from './branches';
import * as w from './branchWording';

function lineOf(b: Branch): string | undefined {
  return b.line ?? ('after_line' in b.at ? b.at.after_line.text : undefined);
}

function TrialName({ branch }: { branch: Branch }) {
  const to = trialPath(branch.from_run, branch.trial);
  return to === undefined ? <>{w.fromTrial(branch)}</> : <Link to={to}>{w.fromTrial(branch)}</Link>;
}

/** A point by the output line right before it, and its exact place. */
function PointName({ branch }: { branch: Branch }) {
  const line = lineOf(branch);
  const place = w.placeOf(branch.at, branch.branches);
  return (
    <>
      <strong>{line === undefined ? w.CHOSEN_MOMENT : w.AFTER_LINE}</strong>
      {line !== undefined && (
        <>
          {' '}
          <code>
            <GuestText text={line} />
          </code>
        </>
      )}
      {place !== undefined && <span className="muted">{` (${place})`}</span>}
    </>
  );
}

/** Where a branch starts: the point and the trial it is in. */
export function BranchPlace({ branch }: { branch: Branch }) {
  return (
    <>
      <PointName branch={branch} />
      {' in '}
      <TrialName branch={branch} />
    </>
  );
}

/** The mark and the class of the line, as the seeds of a run are drawn. */
function drawn(b: Branch): { readonly mark: string; readonly code: string } {
  if ((b.violations ?? 0) > 0) return { mark: '×', code: 'v' };
  const isUnchecked = b.checked !== true && b.state !== 'cancelled' && !isGoingOn(b);
  return isUnchecked || b.state === 'error' ? { mark: '!', code: 'x' } : { mark: '–', code: 'none' };
}

function Result({ branch: b }: { branch: Branch }) {
  const { mark, code } = drawn(b);
  return (
    <li className={`point-line point-code-${code}`}>
      <span className="point-end" aria-hidden="true">
        {mark}
      </span>
      <span className="point-text">
        <span className="point-result">{w.branchResult(b)}</span> <span className="muted">{w.seedRange(b)}</span>{' '}
        <Link to={runPath(b.run_id)}>
          {w.OPEN_BRANCH}
          <span className="sr-only">{` ${b.run_id}`}</span>
        </Link>
        {b.error !== null && b.checked === false && <span className="muted branch-error">{b.error}</span>}
      </span>
    </li>
  );
}

function Point({ point }: { point: BranchPoint }) {
  return (
    <li>
      <p className="point-root">
        <span className="point-dot" aria-hidden="true" />
        <span className="point-text">
          <PointName branch={point.branches[0]} />
        </span>
      </p>
      <ul className="point-lines" role="list">
        {point.branches.map((b) => (
          <Result key={b.run_id} branch={b} />
        ))}
      </ul>
    </li>
  );
}

function Trials({ points, label }: { points: readonly BranchPoint[]; label: string }) {
  return (
    <ul className="branch-list" role="list" aria-label={label}>
      {byTrial(points).map((t) => (
        <li key={t.key} className="branch-trial">
          <h3>
            <TrialName branch={t.points[0].branches[0]} />
          </h3>
          <ul className="branch-points" role="list">
            {t.points.map((p) => (
              <Point key={p.key} point={p} />
            ))}
          </ul>
        </li>
      ))}
    </ul>
  );
}

/** Points shown before the older ones are folded away. */
const OPEN_POINTS = 10;

/** The points inside a run's trials, by trial, the one branched from last first, each with the runs that start there. */
export function BranchList({ branches, total }: { branches: readonly Branch[]; total: number }) {
  if (branches.length === 0) return <p className="muted">{w.BRANCHES_NONE}</p>;
  const points = byPoint(branches);
  const older = points.slice(OPEN_POINTS);
  return (
    <>
      <Trials points={points.slice(0, OPEN_POINTS)} label={w.BRANCHES_LIST_LABEL} />
      {older.length > 0 && (
        <details>
          <summary>{w.olderPoints(older.length)}</summary>
          <Trials points={older} label={w.OLDER_POINTS_LABEL} />
        </details>
      )}
      {total > branches.length && <p className="muted">{w.moreBranches(branches.length, total)}</p>}
    </>
  );
}
