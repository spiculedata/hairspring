import { useId, useState, type FormEvent } from 'react';
import { LoadFailed, Loading } from '../components/Notices';
import { Link } from '../components/Layout';
import { StatusBadge } from '../components/StatusBadge';
import { TimeStamp } from '../components/TimeStamp';
import { runsPage } from '../lists/listApi';
import '../lists/lists.css';
import { comparePath, isRunId, navigate } from '../router';
import type { Run } from '../types';
import { usePolling } from '../usePolling';
import * as w from './compareWording';

const OTHERS_LIMIT = 50;
const OTHERS_POLL_MS = 10_000;

function RunIdField({ label, value, problem, onChange }: { label: string; value: string; problem: boolean; onChange: (v: string) => void }) {
  const id = useId();
  return (
    <div className="filter-field">
      <label htmlFor={id}>{label}</label>
      <input id={id} value={value} spellCheck={false} autoComplete="off" aria-invalid={problem} aria-describedby={problem ? `${id}-problem` : undefined} onChange={(e) => onChange(e.target.value)} />
      {problem && (
        <span id={`${id}-problem`} className="error filter-problem">
          {w.RUN_ID_PROBLEM}
        </span>
      )}
    </div>
  );
}

/** Two boxes for run ids. An id is checked when the form is sent, so a half-typed one is not called wrong. */
export function ChooseRuns({ a = '', b = '' }: { a?: string; b?: string }) {
  const [ids, setIds] = useState({ a, b });
  const [checked, setChecked] = useState(false);
  const [first, second] = [ids.a.trim(), ids.b.trim()];
  const submit = (e: FormEvent) => {
    e.preventDefault();
    setChecked(true);
    if (isRunId(first) && isRunId(second)) navigate(comparePath(first, second));
  };
  return (
    <form className="card inline list-filters" onSubmit={submit} noValidate>
      <RunIdField label="Run A" value={ids.a} problem={checked && !isRunId(first)} onChange={(v) => setIds({ ...ids, a: v })} />
      <RunIdField label="Run B" value={ids.b} problem={checked && !isRunId(second)} onChange={(v) => setIds({ ...ids, b: v })} />
      <div className="filter-actions">
        <button type="submit">{w.CHOOSE_BUTTON}</button>
      </div>
    </form>
  );
}

/** The newest runs of the same target as `run`, each a link that fills the empty side. */
export function OtherRuns({ run, side }: { run: Run; side: w.SideName }) {
  const list = usePolling(() => runsPage({ target: run.target, limit: OTHERS_LIMIT }), OTHERS_POLL_MS);
  const others = list.data?.items.filter((r) => r.id !== run.id);
  if (others === undefined) return list.error ? <LoadFailed what="other runs" message={list.error} network={list.networkError} /> : <Loading what="other runs" />;
  return (
    <section>
      <h2>{w.chooseTitle(run.target)}</h2>
      <p className="muted">{others.length === 0 ? w.NO_OTHER_RUNS : w.OTHERS_NOTE}</p>
      {others.length > 0 && (
        <table className="runs" aria-label={w.chooseTitle(run.target)}>
          <thead>
            <tr>
              <th scope="col">Compare with</th>
              <th scope="col">State</th>
              <th scope="col">Started</th>
            </tr>
          </thead>
          <tbody>
            {others.map((r) => (
              <tr key={r.id}>
                <td>
                  <Link to={side === 'A' ? comparePath(r.id, run.id) : comparePath(run.id, r.id)}>{r.id}</Link>
                </td>
                <td>
                  <StatusBadge kind="run" state={r.state} trials={r.trials} />
                </td>
                <td>
                  <TimeStamp ms={r.created_at} />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}
