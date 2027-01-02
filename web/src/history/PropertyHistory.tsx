import { GuestText } from '../components/GuestText';
import { Link } from '../components/Layout';
import { Loading, LoadFailed } from '../components/Notices';
import { ScrollRegion } from '../components/ScrollRegion';
import { StatusBadge } from '../components/StatusBadge';
import { absoluteTime } from '../format';
import { runPath } from '../router';
import { runStateEntry } from '../statusMap';
import { usePolling } from '../usePolling';
import { formatCount, plural, rateParts, rateText } from '../wording';
import { historyApi, type HistoryCell, type HistoryRun, type TargetHistory } from './api';
import './history.css';

/** Only after a failure: once it is there, it is not asked for again. */
const RETRY_MS = 10_000;
const MAX_HEIGHT = 560;
const ID_CHARS = 96;
const TITLE = 'Properties over its runs';
const NOTE =
  'Each column is a finished run, the newest first. Runs can have had another program, other settings or other seeds, and one without a violation does not show that a property holds. "Not listed" means that the run did not report the property, which is not a pass.';
const NONE = 'None of its finished runs recorded a property.';

const stateText = (state: string): string => {
  const { label } = runStateEntry(state);
  return label === 'Unknown' ? state : label;
};

function RunHead({ run }: { run: HistoryRun }) {
  return (
    <th scope="col">
      <Link to={runPath(run.run_id)}>{absoluteTime(run.created_at)}</Link>
      <span className="history-run">
        {stateText(run.state)}
        {run.apart && ', without faults or from a point of a trial'}
      </span>
      <span className="history-run">
        {plural(run.trials, 'seed', 'seeds')}
        {run.inconclusive > 0 && `, ${formatCount(run.inconclusive)} without a clear result`}
      </span>
    </th>
  );
}

function Cell({ cell, run }: { cell: HistoryCell | null; run: HistoryRun }) {
  if (cell === null) return <td className="muted">{run.properties_recorded ? 'not listed' : 'not recorded'}</td>;
  return (
    <td>
      <StatusBadge kind="property" status={cell.status} />
      <span className="history-rate" title={rateText(cell.rate)}>
        {rateParts(cell.rate).figure}
      </span>
    </td>
  );
}

function Table({ history: h }: { history: TargetHistory }) {
  return (
    <ScrollRegion label={TITLE} hint="Scroll sideways for the older runs." maxHeight={MAX_HEIGHT}>
      <table className="history" aria-label={TITLE}>
        <thead>
          <tr>
            <th scope="col">Property</th>
            {h.runs.map((r) => (
              <RunHead key={r.run_id} run={r} />
            ))}
          </tr>
        </thead>
        <tbody>
          {h.properties.map((p) => (
            <tr key={p.guest.id}>
              <th scope="row">
                <GuestText text={p.guest.id} max={ID_CHARS} expandable={false} />
              </th>
              {h.runs.map((r, i) => (
                <Cell key={r.run_id} cell={p.cells[i]} run={r} />
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </ScrollRegion>
  );
}

export function HistoryView({ history: h }: { history: TargetHistory }) {
  if (h.runs.length === 0) return null;
  const isEmpty = h.properties.length === 0;
  return (
    <section>
      <h2>{TITLE}</h2>
      <p className="muted">{isEmpty ? NONE : NOTE}</p>
      {!isEmpty && <Table history={h} />}
      {h.total > h.properties.length && (
        <p className="muted">{`The first ${formatCount(h.properties.length)} of ${formatCount(h.total)} properties, those that failed in any of these runs come first.`}</p>
      )}
      {h.more_runs && !isEmpty && <p className="muted">There may be older runs that are not in this table.</p>}
    </section>
  );
}

/** The properties of a target over its newest finished runs, loaded once: the page gives it a new key when a run ends. */
export function PropertyHistory({ target }: { target: string }) {
  const { data, error, notFound, networkError } = usePolling(() => historyApi.history(target), RETRY_MS, () => true);
  if (notFound) return null;
  if (data !== undefined) return <HistoryView history={data} />;
  return error === undefined ? <Loading what="the properties over its runs" /> : <LoadFailed what="the properties over its runs" message={error} network={networkError} />;
}
