import { api } from '../api';
import { Crumbs } from '../components/Crumbs';
import { ErrorBoundary, ErrorNotice } from '../components/ErrorBoundary';
import { GuestText } from '../components/GuestText';
import { Link } from '../components/Layout';
import { Loading, LoadFailed } from '../components/Notices';
import { comparePath, isRunId, runPath, useSearch } from '../router';
import type { RunDetail } from '../types';
import { usePolling, type Polled } from '../usePolling';
import { ChooseRuns, NewestRuns, OtherRuns } from './ChooseRuns';
import './compare.css';
import { budgetsDiffer, inputsOf } from './compareModel';
import * as w from './compareWording';
import { FactsTable, sideNotes, type FactsSide } from './FactsTable';
import { PropertiesCompared } from './PropertiesCompared';
import { useAllProperties, useAllTrials, type Reading } from './readAll';
import { SeedsCompared } from './SeedsCompared';

const TERMINAL = new Set(['passed', 'inconclusive', 'failed', 'error', 'cancelled']);
const RUN_POLL_MS = 2000;
const NOTE_CHARS = 300;

const finished = (d: RunDetail): boolean => TERMINAL.has(d.run.state);
const useRun = (id: string): Polled<RunDetail> => usePolling(() => api.run(id), RUN_POLL_MS, finished);

function InputsSection({ a, b }: { a: RunDetail; b: RunDetail }) {
  const inputs = inputsOf(a.run, b.run);
  return (
    <section className="card" aria-label={w.INPUTS_TITLE}>
      <h2>{w.INPUTS_TITLE}</h2>
      <p>
        <strong>{inputs.kind === 'differ' ? w.inputsDiffer(inputs.what) : w.INPUTS_UNKNOWN}</strong>
      </p>
      <p>
        {w.CANNOT_TELL_MEANING} {inputs.kind === 'unknown' && w.SAME_IS_NOT_PROOF}
      </p>
      {budgetsDiffer(a.run, b.run) && <p>{w.BUDGETS_DIFFER}</p>}
    </section>
  );
}

function Facts({ a, b, compared }: { a: FactsSide; b: FactsSide; compared: boolean }) {
  const notes = [...sideNotes('A', a), ...sideNotes('B', b)];
  return (
    <section>
      <h2>{w.FACTS_TITLE}</h2>
      <FactsTable a={a} b={b} compared={compared} />
      {notes.length > 0 && (
        <ul className="notes">
          {notes.map((text) => (
            <li key={text}>
              <GuestText text={text} max={NOTE_CHARS} />
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function ReadErrors({ what, a, b }: { what: string; a: Reading<unknown>; b: Reading<unknown> }) {
  return (
    <>
      {a.error !== undefined && <ErrorNotice label={`${what} of run A`} message={a.error} onRetry={a.retry} />}
      {b.error !== undefined && <ErrorNotice label={`${what} of run B`} message={b.error} onRetry={b.retry} />}
    </>
  );
}

/** Two finished runs of one target: everything is read once, because none of it can change any more. */
function Finished({ a, b }: { a: RunDetail; b: RunDetail }) {
  const [trialsA, trialsB] = [useAllTrials(a.run.id), useAllTrials(b.run.id)];
  const [propsA, propsB] = [useAllProperties(a.run.id), useAllProperties(b.run.id)];
  const failed = (x: Reading<unknown>, y: Reading<unknown>): boolean => x.error !== undefined || y.error !== undefined;
  return (
    <>
      <Facts a={{ detail: a, header: propsA.header, trials: trialsA.side?.rows }} b={{ detail: b, header: propsB.header, trials: trialsB.side?.rows }} compared />
      <section>
        <h2>{w.SEEDS_TITLE}</h2>
        <ReadErrors what="The stored trials" a={trialsA} b={trialsB} />
        {trialsA.side && trialsB.side ? (
          <ErrorBoundary label="The seeds">
            <SeedsCompared runA={a.run.id} runB={b.run.id} a={trialsA.side} b={trialsB.side} />
          </ErrorBoundary>
        ) : (
          !failed(trialsA, trialsB) && (
            <p className="muted">{w.seedsRead((trialsA.side?.rows.length ?? trialsA.sofar) + (trialsB.side?.rows.length ?? trialsB.sofar))}</p>
          )
        )}
      </section>
      <section>
        <h2>{w.PROPERTIES_TITLE}</h2>
        <ReadErrors what="The properties" a={propsA} b={propsB} />
        {propsA.side && propsB.side ? (
          <ErrorBoundary label="The properties">
            <PropertiesCompared a={propsA.side} b={propsB.side} />
          </ErrorBoundary>
        ) : (
          !failed(propsA, propsB) && <p className="muted">{w.READING_PROPERTIES}</p>
        )}
      </section>
    </>
  );
}

function Both({ a, b }: { a: RunDetail; b: RunDetail }) {
  const live = [!finished(a) && 'A', !finished(b) && 'B'].filter((s): s is w.SideName => s !== false);
  const twoTargets = a.run.target !== b.run.target;
  return (
    <>
      <InputsSection a={a} b={b} />
      {twoTargets && <p>{w.TWO_TARGETS}</p>}
      {!twoTargets && live.length > 0 && <p role="status">{w.notFinished(live)}</p>}
      {twoTargets || live.length > 0 ? <Facts a={{ detail: a }} b={{ detail: b }} compared={false} /> : <Finished a={a} b={b} />}
    </>
  );
}

function Pair({ a, b }: { a: string; b: string }) {
  const [runA, runB] = [useRun(a), useRun(b)];
  const missing = [runA.notFound && w.missingRun('A', a), runB.notFound && w.missingRun('B', b)].filter((s): s is string => s !== false);
  if (missing.length > 0) {
    return (
      <>
        <div className="error" role="alert">
          {missing.map((text) => (
            <p key={text}>{text}</p>
          ))}
        </div>
        <ChooseRuns a={runA.notFound ? '' : a} b={runB.notFound ? '' : b} />
      </>
    );
  }
  const errors = ([['run A', runA], ['run B', runB]] as const).filter(([, r]) => r.error !== undefined && r.data === undefined);
  return (
    <>
      <p>
        <Link to={comparePath(a)}>{w.CHOOSE_OTHERS}</Link>
      </p>
      {errors.map(([what, r]) => (
        <LoadFailed key={what} what={what} message={r.error ?? ''} network={r.networkError} />
      ))}
      {runA.data && runB.data ? <Both a={runA.data} b={runB.data} /> : errors.length === 0 && <Loading what="both runs" />}
    </>
  );
}

/** One side is chosen: the form, and the other runs of its target. */
function OneChosen({ id, empty }: { id: string; empty: w.SideName }) {
  const run = useRun(id);
  const given = empty === 'A' ? { b: id } : { a: id };
  if (run.notFound) {
    return (
      <>
        <p className="error" role="alert">
          {w.missingRun(empty === 'A' ? 'B' : 'A', id)}
        </p>
        <ChooseRuns />
      </>
    );
  }
  return (
    <>
      <ChooseRuns {...given} />
      {run.error !== undefined && run.data === undefined && <LoadFailed what="this run" message={run.error} network={run.networkError} />}
      {run.data && <OtherRuns run={run.data.run} side={empty} />}
    </>
  );
}

function Body({ a, b }: { a: string | undefined; b: string | undefined }) {
  if (a !== undefined && a === b) {
    return (
      <>
        <p>{w.SAME_RUN}</p>
        <ChooseRuns a={a} />
      </>
    );
  }
  if (a !== undefined && b !== undefined) return <Pair a={a} b={b} />;
  if (a !== undefined) return <OneChosen id={a} empty="B" />;
  if (b !== undefined) return <OneChosen id={b} empty="A" />;
  return (
    <>
      <ChooseRuns />
      <NewestRuns />
    </>
  );
}

/** Two runs side by side, named by the address (`/compare?a=...&b=...`), or a way to choose them when it names fewer. */
export function ComparePage() {
  const params = new URLSearchParams(useSearch());
  const id = (key: string): string | undefined => {
    const value = params.get(key);
    return value !== null && isRunId(value) ? value : undefined;
  };
  const [a, b] = [id('a'), id('b')];
  return (
    <>
      {a !== undefined && <Crumbs trail={[{ label: 'Runs', to: '/runs' }, { label: a, to: runPath(a) }, { label: 'Compare' }]} />}
      <h1>{w.TITLE}</h1>
      <p className="muted">{w.INTRO}</p>
      <Body key={`${a ?? ''}|${b ?? ''}`} a={a} b={b} />
    </>
  );
}
