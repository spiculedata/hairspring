import { RUNS_FILTERED_EMPTY } from '../lists/listWording';
import type { Run } from '../types';
import { runPath, START_PATH } from '../router';
import { StatusBadge } from './StatusBadge';
import { Link } from './Layout';
import { RecordLink } from './RecordLink';
import { BranchSign } from '../runRequest/BranchSign';
import { TimeStamp } from './TimeStamp';
import { SIMULATION_BACKEND } from '../startRunWording';
import { NO_VALUE, plural } from '../wording';

/** Only a simulation has steps of its own; for every other backend they are the trials again. */
const hasSteps = (r: Run): boolean => r.backend === SIMULATION_BACKEND;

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
              <BranchSign run={r} />
              <span className="muted steps-note">{hasSteps(r) ? plural(r.steps, 'step', 'steps') : plural(r.trials, 'trial', 'trials')}</span>
            </td>
            <td>
              <StatusBadge kind="run" state={r.state} trials={r.trials} />
            </td>
            <td className="num opt">{r.trials.toLocaleString()}</td>
            <td className="num opt">{hasSteps(r) ? r.steps.toLocaleString() : NO_VALUE}</td>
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
