import { GuestText } from '../components/GuestText';
import { Link } from '../components/Layout';
import { Loading, LoadFailed } from '../components/Notices';
import { outputLinePath, trialPath } from '../router';
import { usePolling } from '../usePolling';
import { waysApi, type RunWays, type Way, type WayLine } from './api';
import type { EarlierWays } from './earlierApi';
import { EarlierMark } from './EarlierMark';
import { EarlierRuns } from './EarlierRuns';
import { useEarlier } from './useEarlier';
import './ways.css';
import * as w from './waysWording';

/** One answer can take the server seconds, so a run that is going is not asked about often. */
const REFRESH_MS = 30_000;
const TEXT_CHARS = 400;

const Text = ({ text }: { text: string }) => <GuestText text={text} max={TEXT_CHARS} expandable={false} />;

function NewLine({ runId, line, of }: { runId: string; line: WayLine; of: number }) {
  const to = outputLinePath(runId, line.first_seq, line.stream, line.line, line.service_number ?? undefined);
  return (
    <li>
      <code>
        <Text text={line.text} />
      </code>{' '}
      <span className="muted">{w.inTrials(line.trials, of)}</span> {to !== undefined && <Link to={to}>{`See it in trial ${line.first_seq}`}</Link>}
    </li>
  );
}

function WayItem({ runId, way, open, earlier }: { runId: string; way: Way; open: boolean; earlier?: EarlierWays }) {
  const [title, ...others] = way.guest.failed;
  const unnamed = way.failed_in_all - way.guest.failed.length;
  const trial = trialPath(runId, way.first_seq);
  return (
    <li className="way">
      <h3>
        <Text text={title} />
      </h3>
      {earlier !== undefined && <EarlierMark way={way.way} earlier={earlier} />}
      <p>{w.seedsOf(way)}</p>
      {way.guest.example !== title && (
        <p>
          For example: <Text text={way.guest.example} />
        </p>
      )}
      {/#/.test(title) && !/#/.test(way.guest.example) && <p className="muted">{w.NUMBER_NOTE}</p>}
      {others.map((o) => (
        <p key={o}>
          In the same trials: <Text text={o} />
        </p>
      ))}
      {unnamed > 0 && <p className="muted">{w.moreInCommon(unnamed)}</p>}
      {trial !== undefined && (
        <p>
          <Link className="button secondary" to={trial}>{w.OPEN_FIRST}</Link>
        </p>
      )}
      {way.guest.new_lines.length > 0 && (
        <details open={open}>
          <summary>{w.LINES_SUMMARY}</summary>
          <ul>
            {way.guest.new_lines.map((l) => (
              <NewLine key={`${l.first_seq}-${l.service_number ?? 0}-${l.stream}-${l.line}`} runId={runId} line={l} of={way.outputs_read} />
            ))}
          </ul>
          <p className="muted">{w.LINES_HINT}</p>
        </details>
      )}
      {way.run_again !== null && (
        <details>
          <summary>{w.AGAIN_SUMMARY}</summary>
          <pre className="log log-wrap">{way.run_again}</pre>
        </details>
      )}
    </li>
  );
}

/** Each way the run's trials failed, once, as a pure function of the answer. */
export function WaysView({ runId, ways, earlier }: { runId: string; ways: RunWays; earlier?: EarlierWays }) {
  if (ways.groups.length === 0) return null;
  return (
    <section aria-labelledby="ways-title">
      <h2 id="ways-title">{w.waysTitle(ways)}</h2>
      <p>{w.NOT_ONE_BUG}</p>
      <p className="muted">{w.comparedWith(ways)}</p>
      {!ways.finished && <p className="note">{w.STILL_RUNNING}</p>}
      {w.leftOut(ways).length > 0 && (
        <ul className="notes">
          {w.leftOut(ways).map((s) => (
            <li key={s}>{s}</li>
          ))}
        </ul>
      )}
      <ol className="ways">
        {ways.groups.map((g, i) => (
          <WayItem key={`${g.first_seq}-${g.guest.failed[0]}`} runId={runId} way={g} open={i === 0} earlier={earlier} />
        ))}
      </ol>
      {ways.no_command !== null && <p className="muted">{ways.no_command}</p>}
    </section>
  );
}

/** The ways with what the earlier runs say of them. It asks for that only once the ways are there: both take the server time. */
function BesideEarlier({ runId, ways, live }: { runId: string; ways: RunWays; live: boolean }) {
  const model = useEarlier(runId, live);
  return (
    <>
      <WaysView runId={runId} ways={ways} earlier={model.marks} />
      <EarlierRuns runId={runId} target={ways.target} model={model} />
    </>
  );
}

/** Loads and shows them. A server without this answer, and a run whose trials were not stored, leave the section out. */
export function WaysOfFailing({ runId, live }: { runId: string; live: boolean }) {
  const { data, error, notFound, networkError } = usePolling(() => waysApi.ways(runId), REFRESH_MS, () => !live);
  if (notFound) return null;
  if (data === undefined) return error === undefined ? <Loading what="the ways of failing" /> : <LoadFailed what="the ways of failing" message={error} network={networkError} />;
  return <BesideEarlier runId={runId} ways={data} live={live} />;
}
