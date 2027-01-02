import { GuestText } from '../components/GuestText';
import { RerunsMark } from '../components/RerunsMark';
import { Link } from '../components/Layout';
import { RecordLink } from '../components/RecordLink';
import { StatusBadge } from '../components/StatusBadge';
import { TimeStamp } from '../components/TimeStamp';
import { failureText } from '../failureText';
import { failurePath, runPath } from '../router';
import { TraceGlance } from '../seeds/Trace';
import type { FailureSummary, Run, Worker } from '../types';
import './overview.css';
import { newestFailures } from './overviewModel';
import {
  ALL_FAILURES_LINK,
  ALL_RUNS_LINK,
  ALL_WORKERS_LINK,
  ATTENTION_FAILURES_HEADING,
  ATTENTION_RUNS_HEADING,
  NO_OTHER_RECENT_RUNS,
  NO_RECENT_RUNS,
  OTHER_RECENT_RUNS_HEADING,
  NO_WORKERS,
  RECENT_RUNS_HEADING,
  WORKERS_NOTE,
  WORKER_LAST_SEEN,
  workersRegistered,
} from './overviewWording';

const ERROR_CHARS = 140;
const MESSAGE_CHARS = 140;

function RunBadge({ run }: { run: Run }) {
  return <StatusBadge kind="run" state={run.state} trials={run.trials} />;
}

/** Failed or errored runs: each links to its page and shows the state as the server sent it, and the run's error text if any. */
export function AttentionRuns({ runs }: { runs: readonly Run[] }) {
  return (
    <>
      <h3>{ATTENTION_RUNS_HEADING}</h3>
      <ul className="overview-list">
        {runs.map((r) => (
          <li key={r.id}>
            <div className="overview-row">
              <RecordLink to={runPath(r.id)} target={r.target} id={r.id} />{' '}
              <span><RunBadge run={r} /></span>{' '}
              <span><TimeStamp ms={r.created_at} /></span>
            </div>
            {r.error !== null && r.error !== '' && (
              <div className="overview-detail">
                <GuestText text={r.error} max={ERROR_CHARS} expandable={false} />
              </div>
            )}
            <TraceGlance runId={r.id} trials={r.trials} />
          </li>
        ))}
      </ul>
    </>
  );
}

/** The newest failures from `GET /api/failures`. That list has no confirmation status, so none is shown. */
export function AttentionFailures({ failures, limit }: { failures: readonly FailureSummary[]; limit: number }) {
  return (
    <>
      <h3>{ATTENTION_FAILURES_HEADING}</h3>
      <ul className="overview-list">
        {newestFailures(failures, limit).map((f) => {
            const to = failurePath(f.id);
            return (
              <li key={f.id}>
                <div className="overview-row">
                  <RecordLink to={to} target={f.target} id={f.id} />{' '}
                  <span className="overview-message"><GuestText text={failureText(f.message).what} max={MESSAGE_CHARS} expandable={false} /><RerunsMark message={f.message} /></span>{' '}
                  <span><TimeStamp ms={f.created_at} /></span>
                </div>
              </li>
            );
          })}
      </ul>
      <p>
        <Link to="/failures?view=records">{ALL_FAILURES_LINK}</Link>
      </p>
    </>
  );
}

/** The newest runs. `rest` says that some of the newest are listed above on the page and left out here. */
export function RecentRuns({ runs, rest = false }: { runs: readonly Run[]; rest?: boolean }) {
  return (
    <>
      <h2 id="overview-recent">{rest ? OTHER_RECENT_RUNS_HEADING : RECENT_RUNS_HEADING}</h2>
      {runs.length === 0 ? (
        <p className="muted">{rest ? NO_OTHER_RECENT_RUNS : NO_RECENT_RUNS}</p>
      ) : (
        <table className="runs">
          <thead>
            <tr>
              <th>Run</th>
              <th>State</th>
              <th>Started</th>
            </tr>
          </thead>
          <tbody>
            {runs.map((r) => (
              <tr key={r.id}>
                <td>
                  <RecordLink to={runPath(r.id)} target={r.target} id={r.id} />
                </td>
                <td>
                  <RunBadge run={r} />
                </td>
                <td>
                  <TimeStamp ms={r.created_at} />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <p>
        <Link to="/runs">{ALL_RUNS_LINK}</Link>
      </p>
    </>
  );
}

/** A count of the workers the server lists and when one was last heard from. It says nothing about what they are doing. */
export function WorkersSummary({ workers }: { workers: readonly Worker[] }) {
  const latest = workers.reduce<number | undefined>((best, w) => (best === undefined || w.last_seen > best ? w.last_seen : best), undefined);
  return (
    <>
      {workers.length === 0 ? (
        <p className="muted">{NO_WORKERS}</p>
      ) : (
        <p>
          {workersRegistered(workers.length)}
          {latest !== undefined && (
            <>
              . {WORKER_LAST_SEEN}: <TimeStamp ms={latest} />
            </>
          )}
        </p>
      )}
      <p className="muted">{WORKERS_NOTE}</p>
      <p>
        <Link to="/workers">{ALL_WORKERS_LINK}</Link>
      </p>
    </>
  );
}
