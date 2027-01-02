import { Fragment, useCallback, useId, useState } from 'react';
import { GuestText } from '../components/GuestText';
import { Link } from '../components/Layout';
import { LoadFailed, Loading } from '../components/Notices';
import { ScrollRegion } from '../components/ScrollRegion';
import { StatusBadge } from '../components/StatusBadge';
import { TimeStamp } from '../components/TimeStamp';
import { UpdatedAt } from '../components/UpdatedAt';
import { LoadMore } from '../lists/LoadMore';
import { useListPages } from '../lists/useListPages';
import { runPath, START_PATH } from '../router';
import { formatCount } from '../wording';
import { ProblemRuns } from './ProblemRuns';
import { problemsPage, type Problem, type ProblemsPage, type SeenIn } from './problemsApi';
import * as w from './problemsWording';

const POLL_MS = 15_000;
/** While the server still has runs to look at. */
const GO_ON_MS = 3_000;
const NAME_CHARS = 300;
const NO_HEIGHT_LIMIT = 100_000;
const SCROLL_HINT = 'Scroll sideways to see more of the table.';
const COLUMNS = 6;

const idOf = (p: Problem): string => `${p.problem} ${p.target}`;

function Seen({ at }: { at: SeenIn }) {
  return (
    <>
      <TimeStamp ms={at.created_at} />
      <div>
        <Link to={runPath(at.run_id)}>
          <code className="record-id">{at.run_id}</code>
        </Link>
      </div>
    </>
  );
}

const Note = ({ text }: { text: string }) => (text === '' ? null : <div className="muted">{text}</div>);

function Row({ problem: p }: { problem: Problem }) {
  const [isOpen, setOpen] = useState(false);
  const runsId = useId();
  const nameId = useId();
  const buttonId = useId();
  return (
    <>
      <tr>
        <td className="failure-message">
          <div id={nameId}>
            <GuestText text={p.guest.failed} max={NAME_CHARS} expandable={false} />
          </div>
          <div className="muted">{p.target}</div>
          {!p.told_apart && <Note text={w.CANNOT_TELL} />}
          <button id={buttonId} type="button" className="secondary" aria-expanded={isOpen} aria-controls={runsId} aria-labelledby={`${buttonId} ${nameId}`} onClick={() => setOpen(!isOpen)}>
            {w.ITS_RUNS}
          </button>
        </td>
        <td>
          {p.best_state === null ? <span className="muted">{w.NO_STORED_FAILURE}</span> : <StatusBadge kind="finding" status={p.best_state} />}
          <Note text={w.stateNote(p)} />
        </td>
        <td className="num">
          {formatCount(p.trials)}
          <Note text={w.withoutTrialsText(p)} />
        </td>
        <td className="num">{w.runsText(p)}</td>
        <td>
          <Seen at={p.last_seen} />
        </td>
        <td>
          <Seen at={p.first_seen} />
        </td>
      </tr>
      <tr id={runsId} hidden={!isOpen}>
        <td colSpan={COLUMNS}>{isOpen && <ProblemRuns problem={p} />}</td>
      </tr>
    </>
  );
}

function Table({ problems }: { problems: readonly Problem[] }) {
  return (
    <ScrollRegion label={w.PROBLEMS} hint={SCROLL_HINT} maxHeight={NO_HEIGHT_LIMIT}>
      <table className="runs failures problems" aria-label={w.PROBLEMS}>
        <thead>
          <tr>
            <th>What failed</th>
            <th>Best state</th>
            <th className="num">Trials</th>
            <th className="num">Runs</th>
            <th>Last seen</th>
            <th>First seen</th>
          </tr>
        </thead>
        <tbody>
          {problems.map((p) => (
            <Fragment key={idOf(p)}>
              <Row problem={p} />
            </Fragment>
          ))}
        </tbody>
      </table>
    </ScrollRegion>
  );
}

/** What failed in the runs of all targets or of one, each thing once. A change of the target mounts this again. */
export function ProblemsList({ target }: { target: string | undefined }) {
  const [newest, setNewest] = useState<ProblemsPage>();
  const loadPage = useCallback(
    async (cursor: string | undefined, signal: AbortSignal) => {
      const page = await problemsPage(target, cursor, signal);
      if (cursor === undefined) setNewest(page);
      return page;
    },
    [target],
  );
  const goesOn = newest?.lookedAt.goes_on === true;
  // A row can move between pages, and only `hairspring gc` takes one out of the list: one that is pushed off the first page stays.
  const list = useListPages({ loadPage, id: idOf, intervalMs: goesOn ? GO_ON_MS : POLL_MS });
  const rows = list.rows;
  const missing = newest === undefined ? [] : w.missingTexts(newest.lookedAt);
  const isEmpty = rows?.length === 0 && newest !== undefined;
  const nothingStored = isEmpty && newest.lookedAt.runs === 0 && target === undefined;
  return (
    <>
      <p>{w.WHAT_A_ROW_IS}</p>
      <p className="muted">{w.COUNTED_TWICE}</p>
      {list.error !== undefined && <LoadFailed what="problems" message={list.error} network={list.networkError} />}
      <UpdatedAt at={list.updatedAt} />
      {rows === undefined && list.error === undefined && <Loading what="problems" />}
      {newest?.canKeep === false && <p>{w.CANNOT_KEEP}</p>}
      {newest?.canKeep === true && (
        <>
          {missing.length > 0 && (
            <ul className="muted">
              {missing.map((t) => (
                <li key={t}>{t}</li>
              ))}
            </ul>
          )}
          {nothingStored && (
            <p className="muted">
              {w.NO_RUN_FAILED} <Link to={START_PATH}>Start a run</Link>
            </p>
          )}
          {isEmpty && !nothingStored && <p className="muted">{w.emptyText(newest.lookedAt, target)}</p>}
        </>
      )}
      {rows !== undefined && rows.length > 0 && (
        <>
          <Table problems={rows} />
          <LoadMore
            label="Show more problems"
            what="problems"
            shown={rows.length}
            hasMore={list.hasMore}
            loading={list.loadingMore}
            endReached={list.endReached}
            onLoadMore={list.loadMore}
            error={list.moreError}
            moreLoads={list.moreLoads}
          />
        </>
      )}
    </>
  );
}
