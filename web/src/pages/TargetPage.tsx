import { abilitiesText, kindText, limitsText, machineLines } from '../abilities';
import { api } from '../api';
import { Crumbs } from '../components/Crumbs';
import { Link } from '../components/Layout';
import { Loading, LoadFailed, NotFound } from '../components/Notices';
import { RunsTable } from '../components/RunsTable';
import { Term } from '../glossary/Term';
import { runFiltersToSearch } from '../lists/filters';
import { runsPage } from '../lists/listApi';
import { useReportMissing } from '../PageStatus';
import { startPath, TARGETS_PATH } from '../router';
import { ServicesSection } from '../services/ServicesSection';
import { faultKindsText } from '../services/servicesWording';
import { SEVERAL_SERVICES, type Target } from '../types';
import { usePolling } from '../usePolling';

const RUNS_SHOWN = 5;
const POLL_MS = 10_000;

function Facts({ target: t }: { target: Target }) {
  const abilities = abilitiesText(t.capabilities);
  const faults = faultKindsText(t.faults);
  return (
    <dl className="facts">
      <dt><Term term="kind">Kind</Term></dt>
      <dd>{kindText(t.kind)}</dd>
      {t.backend !== undefined && (
        <>
          <dt><Term term="backend">Backend</Term></dt>
          <dd>{t.backend}</dd>
        </>
      )}
      {abilities !== '' && (
        <>
          <dt>What the backend can do</dt>
          <dd>{abilities}</dd>
        </>
      )}
      {t.dhyve !== undefined && (
        <>
          <dt>Machine</dt>
          <dd>{machineLines(t.dhyve).join('; ')}</dd>
        </>
      )}
      {faults !== undefined && (
        <>
          <dt>Faults</dt>
          <dd>{faults}</dd>
        </>
      )}
      {t.budget !== undefined && (
        <>
          <dt>Limits of one run</dt>
          <dd>{limitsText(t)}</dd>
        </>
      )}
    </dl>
  );
}

function Loaded({ target }: { target: Target }) {
  const runs = usePolling(() => runsPage({ target: target.name, limit: RUNS_SHOWN }), POLL_MS);
  const rows = runs.data?.items;
  return (
    <>
      <Crumbs trail={[{ label: 'Targets', to: TARGETS_PATH }, { label: target.name }]} />
      <h1>{target.name}</h1>
      {target.description !== '' && <p>{target.description}</p>}
      <div className="actions">
        <Link className="button" to={startPath(target.name)}>Run this target</Link>
      </div>
      <Facts target={target} />
      {target.kind === SEVERAL_SERVICES && rows?.[0] !== undefined && <ServicesSection key={rows[0].id} run={rows[0]} />}
      <h2>Newest runs</h2>
      {runs.error !== undefined && <LoadFailed what="the runs of this target" message={runs.error} network={runs.networkError} />}
      {rows === undefined && runs.error === undefined && <Loading what="runs" />}
      {rows?.length === 0 && <p className="muted">This target has not been run yet.</p>}
      {rows !== undefined && rows.length > 0 && (
        <>
          <RunsTable runs={rows} />
          <p>
            <Link to={`/runs${runFiltersToSearch({ target: target.name })}`}>All runs of this target</Link>
          </p>
        </>
      )}
    </>
  );
}

/** One target: what it is, what its runs can do and, for a project of several services, those. */
export function TargetPage({ name }: { name: string }) {
  const targets = usePolling(api.targets, 60_000);
  const target = targets.data?.find((t) => t.name === name);
  const missing = targets.data !== undefined && target === undefined;
  useReportMissing(missing);
  if (missing) return <NotFound what="target" />;
  if (target !== undefined) return <Loaded target={target} />;
  return targets.error === undefined ? <Loading what="target" title="Target" /> : <LoadFailed what="this target" message={targets.error} network={targets.networkError} />;
}
