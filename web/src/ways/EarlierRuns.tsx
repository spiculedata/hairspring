import { useId } from 'react';
import { GuestText } from '../components/GuestText';
import { Link } from '../components/Layout';
import { Loading, LoadFailed } from '../components/Notices';
import { StatusBadge } from '../components/StatusBadge';
import { TimeStamp } from '../components/TimeStamp';
import { runsPage } from '../lists/listApi';
import { comparePath, runPath, trialPath } from '../router';
import type { Run } from '../types';
import { usePolling } from '../usePolling';
import type { ComparedRun, EarlierWays, NotSeen } from './earlierApi';
import { GuestNames } from './EarlierMark';
import * as w from './earlierWording';
import type { EarlierModel } from './useEarlier';
import { moreInCommon } from './waysWording';

const TEXT_CHARS = 400;
const PAGE = 100;
/** Pages that are read to find this run among the runs of its target. */
const MAX_PAGES = 5;
const CHOICES = 50;
/** Only after a failure: once it is there, the list is not asked for again. */
const RETRY_MS = 10_000;
const ENDED = new Set(['passed', 'inconclusive', 'failed', 'error', 'cancelled']);

/** The finished runs of the target just before this one. None when this one is too far back to be met. */
export async function earlierRuns(runId: string, target: string): Promise<Run[]> {
  let cursor: string | undefined;
  let before: Run[] | undefined;
  for (let page = 0; page < MAX_PAGES; page += 1) {
    const { items, nextCursor } = await runsPage({ target, limit: PAGE, cursor });
    const at = items.findIndex((r) => r.id === runId);
    if (before !== undefined) before = [...before, ...items];
    else if (at >= 0) before = items.slice(at + 1);
    cursor = nextCursor;
    if (cursor === undefined || (before !== undefined && before.length >= CHOICES)) break;
  }
  return (before ?? []).filter((r) => ENDED.has(r.state)).slice(0, CHOICES);
}

function ChooseRun({ runId, target, model }: { runId: string; target: string; model: EarlierModel }) {
  const id = useId();
  const runs = usePolling(() => earlierRuns(runId, target), RETRY_MS, () => true).data ?? [];
  if (runs.length === 0) return null;
  return (
    <div className="earlier-choose">
      <label htmlFor={id}>{w.CHOOSE_LABEL}</label>
      <select id={id} value={model.chosen ?? ''} onChange={(e) => model.choose(e.target.value === '' ? undefined : e.target.value)}>
        <option value="">{w.NEWEST_OPTION}</option>
        {runs.map((r) => (
          <option key={r.id} value={r.id}>
            {w.runOption(r)}
          </option>
        ))}
      </select>
    </div>
  );
}

function Side({ name, run }: { name: string; run: ComparedRun }) {
  return (
    <>
      <dt>{name}</dt>
      <dd>
        <Link to={runPath(run.run_id)}>{run.run_id}</Link> <StatusBadge kind="run" state={run.state} trials={run.trials} /> <TimeStamp ms={run.created_at} />
        <div>{w.ranText(run)}</div>
      </dd>
    </>
  );
}

function NotSeenItem({ way, run, finished }: { way: NotSeen; run: string; finished: boolean }) {
  const [title, ...others] = way.guest.failed;
  const trial = trialPath(run, way.first_seq);
  const unnamed = way.failed_in_all - way.guest.failed.length;
  const unknown = w.unknownHereText(way);
  return (
    <li className="way way-not-seen">
      <h4>
        <GuestText text={title} max={TEXT_CHARS} expandable={false} />
      </h4>
      <p>
        <StatusBadge kind="notSeen" here={way.here} /> {unknown}
      </p>
      <p>{w.ranHereText(way, finished)}</p>
      <p>{w.thereText(way)}</p>
      <GuestNames lead="In the same trials:" names={others} />
      {unnamed > 0 && <p className="muted">{moreInCommon(unnamed)}</p>}
      <GuestNames lead={w.NOT_HERE} names={way.guest.not_here} />
      {way.here === 'part' && way.guest.not_here.length === 0 && <p className="muted">{w.PART_UNNAMED}</p>}
      {trial !== undefined && (
        <p>
          <Link to={trial}>{w.OPEN_THERE}</Link>
        </p>
      )}
    </li>
  );
}

function Notes({ of }: { of: readonly string[] }) {
  if (of.length === 0) return null;
  return (
    <ul className="notes">
      {of.map((t) => (
        <li key={t}>{t}</li>
      ))}
    </ul>
  );
}

function Compared({ e, compared }: { e: EarlierWays; compared: ComparedRun }) {
  return (
    <>
      <dl className="facts">
        <Side name="This run" run={e.run} />
        <Side name="Compared with" run={compared} />
      </dl>
      <Notes of={[...w.alikeText(e), ...w.earlierNotes(e)]} />
      {!e.finished && <p className="note">{w.NOT_FINISHED}</p>}
      <h3>{w.notSeenTitle(e)}</h3>
      {e.not_seen.length === 0 ? (
        <p className="muted">{w.nothingMissing(compared)}</p>
      ) : (
        <>
          <p>{w.NOT_FIXED}</p>
          <ol className="ways">
            {e.not_seen.map((n) => (
              <NotSeenItem key={n.way} way={n} run={compared.run_id} finished={e.finished} />
            ))}
          </ol>
        </>
      )}
      <p>
        <Link to={comparePath(e.run.run_id, compared.run_id)}>Compare the two runs in full</Link>
      </p>
    </>
  );
}

function Answer({ e }: { e: EarlierWays }) {
  if (e.earlier.runs === 0) return <p className="muted">{w.NO_EARLIER}</p>;
  if (e.compared !== null) return <Compared e={e} compared={e.compared} />;
  return (
    <>
      <p className="muted">{w.NONE_WITH_RESULT}</p>
      <Notes of={w.earlierNotes(e)} />
    </>
  );
}

/** Said to a reader who cannot see what a choice changed; nothing before the first choice. */
function statusOf(model: EarlierModel): string {
  if (!model.hasChosen) return '';
  if (model.refused) return w.REFUSED;
  return model.data === undefined ? '' : w.comparedStatus(model.data);
}

/** This run beside an earlier one of its target: what they had in common, and the ways of failing that were not seen now. */
export function EarlierRuns({ runId, target, model }: { runId: string; target: string; model: EarlierModel }) {
  if (model.notFound) return null;
  return (
    <section aria-labelledby="earlier-title" className="earlier">
      <h2 id="earlier-title">{w.EARLIER_TITLE}</h2>
      <p role="status" className="sr-only">
        {statusOf(model)}
      </p>
      <ChooseRun runId={runId} target={target} model={model} />
      {model.error !== undefined && <LoadFailed what="the earlier runs" message={model.error} network={model.networkError} />}
      {model.refused && <p className="note">{w.REFUSED}</p>}
      {model.data === undefined && model.error === undefined && !model.refused && <Loading what="the earlier runs" />}
      {model.data !== undefined && <Answer e={model.data} />}
    </section>
  );
}
