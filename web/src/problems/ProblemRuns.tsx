import { useCallback } from 'react';
import { LoadFailed, Loading } from '../components/Notices';
import { Link } from '../components/Layout';
import { StatusBadge } from '../components/StatusBadge';
import { BranchOf } from '../components/FailuresTable';
import { TimeStamp } from '../components/TimeStamp';
import { LoadMore } from '../lists/LoadMore';
import { useListPages } from '../lists/useListPages';
import { failurePath, runPath, trialPath } from '../router';
import { problemRuns, type Problem, type ProblemRun } from './problemsApi';
import * as w from './problemsWording';

/** Examples do not change under a reader often: the runs of a problem are read again once a minute. */
const POLL_MS = 60_000;

const idOf = (r: ProblemRun): string => r.run_id;

function Example({ run }: { run: ProblemRun }) {
  const trial = run.first_seq === null ? undefined : trialPath(run.run_id, run.first_seq);
  return (
    <li>
      <p>
        <Link to={runPath(run.run_id)}>{run.run_id}</Link> <StatusBadge kind="run" state={run.state} /> <TimeStamp ms={run.created_at} />
      </p>
      {run.branch !== undefined && <BranchOf branch={run.branch} />}
      <p>
        {w.runText(run)} {trial !== undefined && <Link to={trial}>Open the first trial</Link>}
      </p>
      {run.failures.map((f) => {
        const to = failurePath(f.id);
        return (
          <p key={f.id}>
            Stored failure {to === undefined ? f.id : <Link to={to}>{f.id}</Link>} <StatusBadge kind="finding" status={f.state} />
          </p>
        );
      })}
    </li>
  );
}

/** The runs that have a problem, the newest first. */
export function ProblemRuns({ problem }: { problem: Problem }) {
  const loadPage = useCallback((cursor: string | undefined, signal: AbortSignal) => problemRuns(problem, cursor, signal), [problem]);
  const list = useListPages({ loadPage, id: idOf, intervalMs: POLL_MS });
  const rows = list.rows;
  return (
    <section aria-label={w.runsLabel(problem)}>
      {list.error !== undefined && <LoadFailed what="runs" message={list.error} network={list.networkError} />}
      {rows === undefined && list.error === undefined && <Loading what="runs" />}
      {rows !== undefined && (
        <>
          <ul className="problem-runs">
            {rows.map((r) => (
              <Example key={r.run_id} run={r} />
            ))}
          </ul>
          <LoadMore
            label="Show older runs"
            what="runs"
            shown={rows.length}
            hasMore={list.hasMore}
            loading={list.loadingMore}
            endReached={list.endReached}
            onLoadMore={list.loadMore}
            error={list.moreError}
            moreLoads={list.moreLoads}
          />
        </>
      )}
    </section>
  );
}
