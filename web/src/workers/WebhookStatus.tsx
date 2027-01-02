import { api } from '../api';
import { LoadFailed } from '../components/Notices';
import { TimeStamp } from '../components/TimeStamp';
import { Link } from '../components/Layout';
import { usePolling } from '../usePolling';
import { attemptsMade, MESSAGES_HEADING, MESSAGES_OFF, messagesLine, messagesTo, NOT_DELIVERED, SINCE_START } from './webhookWording';

const POLL_MS = 10_000;

/** Whether the server sends a message when a run ends, and the ones that did not arrive. Only an admin may ask. */
export function WebhookStatus() {
  const status = usePolling(api.webhook, POLL_MS);
  const s = status.data;
  // A server from before this setting has nothing to say about it.
  if (status.notFound) return null;
  return (
    <section>
      <h2>{MESSAGES_HEADING}</h2>
      {status.error && <LoadFailed what="the messages" message={status.error} network={status.networkError} />}
      {s !== undefined && !s.on && <p className="muted">{MESSAGES_OFF}</p>}
      {s?.on && (
        <>
          <p>{messagesTo(s.runs, s.to)}</p>
          <p>{messagesLine(s)}</p>
          {s.failures.length > 0 && (
            <>
              <h3>{NOT_DELIVERED}</h3>
              <ul className="worker-list">
                {s.failures.map((f) => (
                  <li key={`${f.run_id}-${f.at}`}>
                    <Link to={`/runs/${f.run_id}`}>{f.run_id}</Link>
                    {`: ${f.reason} (${attemptsMade(f.attempts)}), `}
                    <TimeStamp ms={f.at} />
                  </li>
                ))}
              </ul>
            </>
          )}
          <p className="muted">{SINCE_START}</p>
        </>
      )}
    </section>
  );
}
