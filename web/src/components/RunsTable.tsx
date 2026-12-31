import { RUNS_FILTERED_EMPTY } from '../lists/listWording';
import type { Run } from '../types';
import { runPath, START_PATH } from '../router';
import { StatusBadge } from './StatusBadge';
import { Link } from './Layout';
import { RecordLink } from './RecordLink';
import { TimeStamp } from './TimeStamp';
import { plural } from '../wording';

/**
 * The runs list. The Trials and Steps columns are optional: the stylesheet drops them on a phone. `filtered` says the list is narrowed
 * by filters, so an empty list means nothing matched and not that no run was ever started.
 */
export function RunsTable({ runs, filtered = false }: { runs: readonly Run[]; filtered?: boolean }) {
  return (
    <table className="runs">
      <thead>
        <tr>
          <th>Run</th>
          <th>State</th>
          <th className="num opt">Trials</th>
          <th className="num opt">Steps</th>
          <th>Started</th>
        </tr>
      </thead>
      <tbody>
        {runs.map((r) => (
          <tr key={r.id}>
            <td>
              <RecordLink to={runPath(r.id)} target={r.target} id={r.id} />
              <span className="muted steps-note">{plural(r.steps, 'step', 'steps')}</span>
            </td>
            <td>
              <StatusBadge kind="run" state={r.state} trials={r.trials} />
            </td>
            <td className="num opt">{r.trials.toLocaleString()}</td>
            <td className="num opt">{r.steps.toLocaleString()}</td>
            <td>
              <TimeStamp ms={r.created_at} />
            </td>
          </tr>
        ))}
        {runs.length === 0 && (
          <tr>
            <td colSpan={5} className="muted">
              {filtered ? (
                RUNS_FILTERED_EMPTY
              ) : (
                <>
                  No runs yet. <Link to={START_PATH}>Start a run</Link>, or use <code>hairspring test</code>.
                </>
              )}
            </td>
          </tr>
        )}
      </tbody>
    </table>
  );
}
