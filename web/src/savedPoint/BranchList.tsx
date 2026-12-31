import { Link } from '../components/Layout';
import { runPath, trialPath } from '../router';
import { GuestText } from '../components/GuestText';
import { byPoint, type Branch, type BranchPoint } from './branches';
import * as w from './branchWording';

function lineOf(b: Branch): string | undefined {
  return b.line ?? ('after_line' in b.at ? b.at.after_line.text : undefined);
}

/** Where a branch starts: the count, the output line right before it, and the trial. */
export function BranchPlace({ branch }: { branch: Branch }) {
  const line = lineOf(branch);
  const trial = trialPath(branch.from_run, branch.trial);
  return (
    <>
      <strong>{w.pointName(branch.at, branch.branches)}</strong>
      {line !== undefined && (
        <span className="branch-line">
          {branch.branches === null ? ': ' : ', right after the output line '}
          <code>
            <GuestText text={line} />
          </code>
        </span>
      )}{' '}
      <span className="muted">
        {'in '}
        {trial === undefined ? w.fromTrial(branch) : <Link to={trial}>{w.fromTrial(branch)}</Link>}
      </span>
    </>
  );
}

function tone(b: Branch): string {
  if ((b.violations ?? 0) > 0) return 'fail';
  return b.checked === false || b.state === 'error' ? 'gap' : 'none';
}

function Result({ branch: b }: { branch: Branch }) {
  return (
    <div className={`branch-run branch-${tone(b)}`}>
      <span className="branch-result">{w.branchResult(b)}</span> <span className="muted">{w.seedRange(b)}</span>{' '}
      <Link to={runPath(b.run_id)}>
        {w.OPEN_BRANCH}
        <span className="sr-only">{` ${b.run_id}`}</span>
      </Link>
      {b.error !== null && b.checked === false && <p className="muted branch-error">{b.error}</p>}
    </div>
  );
}

function Points({ points, label }: { points: readonly BranchPoint[]; label: string }) {
  return (
    <ul className="branch-list" role="list" aria-label={label}>
      {points.map(({ key, branches }) => (
        <li key={key} className="branch">
          <span className="point-dot" aria-hidden="true" />
          <div className="branch-text">
            <p>
              <BranchPlace branch={branches[0]} />
            </p>
            {branches.map((b) => (
              <Result key={b.run_id} branch={b} />
            ))}
          </div>
        </li>
      ))}
    </ul>
  );
}

/** Points shown before the older ones are folded away. */
const OPEN_POINTS = 10;

/** The points inside a run's trials, the one branched from last first, each with the runs that start there. */
export function BranchList({ branches, total }: { branches: readonly Branch[]; total: number }) {
  if (branches.length === 0) return <p className="muted">{w.BRANCHES_NONE}</p>;
  const points = byPoint(branches);
  const older = points.slice(OPEN_POINTS);
  return (
    <>
      <Points points={points.slice(0, OPEN_POINTS)} label={w.BRANCHES_LIST_LABEL} />
      {older.length > 0 && (
        <details>
          <summary>{w.olderPoints(older.length)}</summary>
          <Points points={older} label={w.OLDER_POINTS_LABEL} />
        </details>
      )}
      {total > branches.length && <p className="muted">{w.moreBranches(branches.length, total)}</p>}
    </>
  );
}
