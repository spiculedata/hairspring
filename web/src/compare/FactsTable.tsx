import type { ReactNode } from 'react';
import { Link } from '../components/Layout';
import { StatusBadge } from '../components/StatusBadge';
import { TimeStamp } from '../components/TimeStamp';
import { formatDuration } from '../format';
import { runPath } from '../router';
import { BranchSign } from '../runRequest/BranchSign';
import { readRequest } from '../runRequest/request';
import type { TrialRow } from '../trial/types';
import type { Run, RunDetail, RunHeader } from '../types';
import { SIMULATION_BACKEND } from '../startRunWording';
import { formatCount, NO_VALUE, plural } from '../wording';
import { budgetOf, countResults, exactSeed, type ResultCounts, type SeedResult } from './compareModel';
import * as w from './compareWording';

export interface FactsSide {
  readonly detail: RunDetail;
  /** How the run ended and what its data is worth; absent when it was not read. */
  readonly header?: RunHeader;
  /** Every stored trial; absent when they were not read, or not yet. */
  readonly trials?: readonly TrialRow[];
}

const RESULTS: readonly SeedResult[] = ['failed', 'did_not_fail', 'no_result'];

function budgetText(run: Run): string {
  const b = budgetOf(run);
  const steps = b !== undefined && run.backend === SIMULATION_BACKEND ? `${plural(b.max_steps, 'step', 'steps')}, ` : '';
  return b === undefined ? w.NOT_SENT : `${plural(b.max_trials, 'trial', 'trials')}, ${steps}${formatCount(b.wall_secs)} s`;
}

const took = (run: Run): string => (run.started_at !== null && run.finished_at !== null ? formatDuration(run.finished_at - run.started_at) : w.NOT_SENT);

function Row({ name, a, b }: { name: string; a: ReactNode; b: ReactNode }) {
  return (
    <tr>
      <th scope="row">{name}</th>
      <td>{a}</td>
      <td>{b}</td>
    </tr>
  );
}

/** What each run was and what it counted. Every figure is the server's, or a count of the trials it stored. `compared` is false when the trials are not read. */
export function FactsTable({ a, b, compared }: { a: FactsSide; b: FactsSide; compared: boolean }) {
  const [runA, runB] = [a.detail.run, b.detail.run];
  const both = (name: string, of: (s: FactsSide) => ReactNode) => <Row name={name} a={of(a)} b={of(b)} />;
  const counts: ReadonlyArray<ResultCounts | undefined> = [a, b].map((s) => s.trials && countResults(s.trials));
  const count = (i: number, r: SeedResult): string => {
    const c = counts[i];
    if (c === undefined) return w.READING;
    // With no stored trial the results are unknown: a zero would say that none failed.
    return [a, b][i].trials?.length === 0 ? w.NOT_SENT : formatCount(c[r]);
  };
  return (
    <table className="compare-facts" aria-label={w.FACTS_TITLE}>
      <thead>
        <tr>
          <th scope="col">Fact</th>
          <th scope="col">
            Run A <Link to={runPath(runA.id)}>{runA.id}</Link>
          </th>
          <th scope="col">
            Run B <Link to={runPath(runB.id)}>{runB.id}</Link>
          </th>
        </tr>
      </thead>
      <tbody>
        {both('Target', (s) => s.detail.run.target)}
        {[runA, runB].some((r) => readRequest(r)?.kind === 'from-a-moment') && both('Branch', (s) => (readRequest(s.detail.run)?.kind === 'from-a-moment' ? <BranchSign run={s.detail.run} /> : w.NOT_A_BRANCH))}
        {both('Backend', (s) => s.detail.run.backend)}
        {both('State', (s) => (
          <StatusBadge kind="run" state={s.detail.run.state} trials={s.detail.run.trials} completion={s.header?.completion} />
        ))}
        {compared && both('How it ended', (s) => s.header?.completion_label ?? w.READING)}
        {both('Created', (s) => <TimeStamp ms={s.detail.run.created_at} />)}
        {both('Time taken', (s) => took(s.detail.run))}
        {both('First seed', (s) => exactSeed(s.detail.run) ?? w.NOT_SENT)}
        {both('Budget', (s) => budgetText(s.detail.run))}
        {both('Trials run', (s) => formatCount(s.detail.run.trials))}
        {[runA, runB].some((r) => r.backend === SIMULATION_BACKEND) && both('Steps', (s) => (s.detail.run.backend === SIMULATION_BACKEND ? formatCount(s.detail.run.steps) : NO_VALUE))}
        {both('Failure records', (s) => formatCount(s.detail.failures.length))}
        {compared && both('Trials stored', (s) => (s.trials ? formatCount(s.trials.length) : w.READING))}
        {compared && RESULTS.map((r) => <Row key={r} name={w.countLabel[r]} a={count(0, r)} b={count(1, r)} />)}
      </tbody>
    </table>
  );
}

/** What has to be read beside the figures of one run: the notes it finished with, and what its data is worth. */
export function sideNotes(name: w.SideName, { detail, header }: FactsSide): string[] {
  return [
    ...(detail.run.error ? [`Run ${name}: ${detail.run.error}`] : []),
    ...(detail.warnings ?? []).map((text) => `Run ${name}: ${text}`),
    ...(header?.stopped_at_first_failure ? [w.stoppedNote(name)] : []),
    ...(header?.ingest_incomplete ? [w.incompleteNote(name)] : []),
    // A run with no stored trials has no worker data to doubt; the server's flag is set for it all the same.
    ...(header?.unverified_worker_data && header.trials_judged > 0 ? [w.unverifiedNote(name)] : []),
  ];
}
