import { failureText } from '../failureText';
import { failurePath, runPath, trialPath } from '../router';
import type { FailureSummary } from '../types';
import { formatCount } from '../wording';
import { ScrollRegion } from './ScrollRegion';
import { GuestText } from './GuestText';
import { RerunsMark } from './RerunsMark';
import { Link } from './Layout';
import { RecordLink } from './RecordLink';
import { StatusBadge } from './StatusBadge';
import { TimeStamp } from './TimeStamp';

const MESSAGE_CHARS = 140;
/** No height limit: the region is there for sideways scrolling on a narrow screen, not to scroll the list. */
const NO_HEIGHT_LIMIT = 100_000;
const SCROLL_HINT = 'Scroll sideways to see more of the table.';
const RUN_ID_PLAIN = /^[A-Za-z0-9_-]{1,64}$/;

/** The failures newest first, as a new array; failures made at the same time keep the order the server sent them in. */
export function newestFirst(failures: readonly FailureSummary[]): FailureSummary[] {
  return failures
    .map((f, i) => ({ f, i }))
    .sort((a, b) => b.f.created_at - a.f.created_at || a.i - b.i)
    .map(({ f }) => f);
}

/** Says that the failure's run started from a point of another run's trial, which an ordinary run does not. */
export function BranchOf({ branch }: { branch: NonNullable<FailureSummary['branch']> }) {
  const to = trialPath(branch.run_id, branch.trial);
  const words = `trial ${branch.trial} of ${branch.run_id}`;
  return <div className="muted">Started from a point of {to === undefined ? words : <Link to={to}>{words}</Link>}</div>;
}

/**
 * Failures across runs, from `GET /api/failures`. That list carries no confirmation status and no occurrence count,
 * except that a list filtered by state carries each failure's finding, and then a State column shows it in the
 * confirmation words. Otherwise each row says what the server says (which run, which target, the message, the step
 * counts and when it was stored) and links to the run and to the failure's own page. The message is from the program
 * under test.
 */
export function FailuresTable({ failures }: { failures: readonly FailureSummary[] }) {
  const showState = failures.some((f) => f.finding !== undefined);
  return (
    <ScrollRegion label="Failures" hint={SCROLL_HINT} maxHeight={NO_HEIGHT_LIMIT}>
      <table className="runs failures">
        <thead>
          <tr>
            <th>Failure</th>
            {showState && <th>State</th>}
            <th>Message</th>
            <th>Run</th>
            <th className="num opt">Original steps</th>
            <th className="num opt">Shortest steps</th>
            <th>Recorded</th>
          </tr>
        </thead>
        <tbody>
          {newestFirst(failures).map((f) => {
            const to = failurePath(f.id);
            return (
              <tr key={f.id}>
                <td><RecordLink to={to} target={f.target} id={f.id} /></td>
                {showState && <td>{f.finding === undefined ? null : <StatusBadge kind="finding" status={f.finding.status} />}</td>}
                <td className="failure-message">
                  <GuestText text={failureText(f.message).what} max={MESSAGE_CHARS} expandable={false} />
                  <RerunsMark message={f.message} />
                </td>
                <td>
                  {RUN_ID_PLAIN.test(f.run_id) ? <Link to={runPath(f.run_id)}><code className="record-id">{f.run_id}</code></Link> : f.run_id}
                  {f.branch !== undefined && <BranchOf branch={f.branch} />}
                </td>
                <td className="num opt">{formatCount(f.original_len)}</td>
                <td className="num opt">{formatCount(f.shrunk_len)}</td>
                <td>
                  <TimeStamp ms={f.created_at} />
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </ScrollRegion>
  );
}
