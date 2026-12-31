import { GuestText } from '../components/GuestText';
import { Link } from '../components/Layout';
import { LoadFailed, Loading } from '../components/Notices';
import { ScrollRegion } from '../components/ScrollRegion';
import { trialPath } from '../router';
import { seedsApi } from '../seeds/api';
import { trialApi } from '../trial/api';
import type { TrialDetailResponse } from '../trial/types';
import type { Run } from '../types';
import { usePolling } from '../usePolling';
import { serviceFacts, trialToShow, type ServiceFact } from './model';
import * as w from './servicesWording';

const NAME_CHARS = 128;
const ROWS_READ = 100;
const POLL_MS = 30_000;
const TABLE_MAX_HEIGHT = 640;
const TERMINAL: ReadonlySet<string> = new Set(['passed', 'inconclusive', 'failed', 'error', 'cancelled']);

/** The trial of the run that says most about its services. */
async function shownTrial(runId: string): Promise<{ readonly detail?: TrialDetailResponse }> {
  const { trials } = await seedsApi.trials(runId, {}, { limit: ROWS_READ });
  const row = trialToShow(trials);
  return row === undefined ? {} : { detail: await trialApi.detail(runId, row.seq) };
}

function Row({ fact: f }: { fact: ServiceFact }) {
  return (
    <tr>
      <td>
        <strong>
          <GuestText text={f.name} max={NAME_CHARS} expandable={false} />
        </strong>
        {f.isTest && <div className="muted">{w.RUNS_TEST}</div>}
      </td>
      <td>{w.doneTo(f.faults)}</td>
      <td>{w.endText(f.end)}</td>
    </tr>
  );
}

/** The services of a target, as one stored trial of its newest run left them. The section names that trial. */
export function ServicesSection({ run }: { run: Run }) {
  const { data, error, networkError } = usePolling(() => shownTrial(run.id), POLL_MS, () => TERMINAL.has(run.state));
  const facts = data?.detail === undefined ? [] : serviceFacts(data.detail);
  const seq = data?.detail?.trial.seq;
  const to = seq === undefined ? undefined : trialPath(run.id, seq);
  return (
    <section aria-labelledby="services-title">
      <h2 id="services-title">{w.TITLE}</h2>
      {data === undefined && (error === undefined ? <Loading what="the services" /> : <LoadFailed what="the services" message={error} network={networkError} />)}
      {data !== undefined && facts.length === 0 && <p className="muted">{w.NOTHING_KEPT}</p>}
      {facts.length > 0 && (
        <>
          <p className="muted">
            {'As they were in '}
            {to === undefined ? `trial ${seq}` : <Link to={to}>{`trial ${seq}`}</Link>}
            {' of the newest run.'}
          </p>
          <ScrollRegion label={w.TABLE_LABEL} hint={w.TABLE_HINT} maxHeight={TABLE_MAX_HEIGHT}>
            <table>
              <thead>
                <tr>
                  <th scope="col">Service</th>
                  <th scope="col">Faults in this trial</th>
                  <th scope="col">Ended with</th>
                </tr>
              </thead>
              <tbody>
                {facts.map((f) => (
                  <Row key={f.name} fact={f} />
                ))}
              </tbody>
            </table>
          </ScrollRegion>
        </>
      )}
    </section>
  );
}
