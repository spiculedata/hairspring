import { useState } from 'react';
import { api } from '../api';
import { ErrorLine } from '../components/ErrorLine';
import { GuestText } from '../components/GuestText';
import { LoadFailed } from '../components/Notices';
import type { ExecLimits } from '../me';
import { branchesApi } from '../savedPoint/branches';
import { SEVERAL_SERVICES } from '../types';
import { usePolling, type Polled } from '../usePolling';
import { ExperimentForm } from './ExperimentForm';
import { ExperimentItem } from './ExperimentItem';
import './experiments.css';
import { experimentsApi, MAX_LISTED, type StartExperiment } from './experimentsApi';
import * as w from './experimentWording';
import { choicesOf, servicesOf, type TrialEnds } from './serviceChoice';

const LONG_MS = 3_600_000;
/** How soon a failed list of targets is asked for again. */
const RETRY_MS = 30_000;

interface Props {
  readonly runId: string;
  readonly trial: number;
  /** What the server allows. Without it there is no panel: see `execAccess`. */
  readonly limits: ExecLimits;
  /** The name of the run's target, as it is looked up. */
  readonly target: Pick<Polled<string>, 'data' | 'error' | 'networkError' | 'notFound'>;
  /** The trial has the output of several services. */
  readonly hasServices?: boolean;
  /** What the trial kept of how its services ended. */
  readonly guest?: TrialEnds;
}

/** Experiments with one trial: the form that starts one, and the records of those made. For an admin of a server that has them switched on. */
export function ExperimentsPanel({ runId, trial, limits, target, hasServices = false, guest = {} }: Props) {
  const points = usePolling(() => branchesApi.points(runId), LONG_MS, () => true);
  const list = usePolling(() => experimentsApi.list(runId), LONG_MS, () => true);
  const targets = usePolling(api.targets, RETRY_MS, () => true);
  const known = targets.data?.find((t) => t.name === target.data);
  // In a project the service has to be named, so there is no form until it is known what the trial runs.
  const isProject = hasServices || known?.kind === SEVERAL_SERVICES;
  const services = isProject ? choicesOf(servicesOf(known), guest) : undefined;
  const [started, setStarted] = useState<string>();
  const here = list.data?.experiments.filter((e) => e.trial === trial) ?? [];
  const unreadable = list.data?.unreadable ?? 0;
  const start = async (body: StartExperiment) => {
    try {
      setStarted((await experimentsApi.start(runId, body)).id);
    } finally {
      // After a failure too: the answer can be lost when the server has started it.
      list.reload();
    }
  };
  // When the question about the trial cannot be answered the form is offered, and the server decides.
  const isAsked = (points.data !== undefined || points.error !== undefined) && target.data !== undefined && (targets.data !== undefined || targets.error !== undefined);
  return (
    <section aria-labelledby="experiments-title" className="experiments">
      <h2 id="experiments-title" tabIndex={-1}>{w.TITLE}</h2>
      <p>{w.LEAD}</p>
      <p className="muted">{w.RECORD_NOTE}</p>
      {points.error !== undefined && points.data === undefined && <ErrorLine message={points.error} />}
      {list.data?.enabled === false ? (
        <p className="note">{w.NOT_ENABLED}</p>
      ) : points.data?.available === false ? (
        <p className="note">
          {w.CANNOT_USE} <GuestText text={points.data.why_not ?? ''} />
        </p>
      ) : target.data === undefined && target.error !== undefined ? (
        <LoadFailed what="the run of this trial, which an experiment needs" message={target.error} network={target.networkError} retries={!target.notFound} />
      ) : !isAsked ? (
        <p className="muted">{w.CHECKING}</p>
      ) : targets.data === undefined ? (
        <LoadFailed what="the targets, which say what this trial runs" message={targets.error ?? ''} network={targets.networkError} retries={!targets.notFound} />
      ) : known === undefined ? (
        <p className="note">{w.NO_TARGET}</p>
      ) : services?.length === 0 ? (
        <p className="note">{w.NO_SERVICES}</p>
      ) : (
        <details className="experiment-new">
          <summary>{w.FORM_SUMMARY}</summary>
          <ExperimentForm trial={trial} limits={limits} services={services} start={start} />
        </details>
      )}
      {list.error !== undefined && <ErrorLine message={list.error} />}
      {unreadable > 0 && <p className="note">{w.notRead(unreadable)}</p>}
      {list.data !== undefined && list.error === undefined && unreadable === 0 && here.length === 0 && <p className="muted">{w.NONE}</p>}
      {here.length > 0 && (
        <ul className="experiment-list" aria-label={w.LIST_LABEL}>
          {here.map((e) => (
            <ExperimentItem key={e.id} listed={e} isNew={e.id === started} onEnded={list.reload} />
          ))}
        </ul>
      )}
      {(list.data?.experiments.length ?? 0) + unreadable >= MAX_LISTED && <p className="muted">{w.LIST_CUT}</p>}
      <p className="muted">{w.keptFor(limits.answer_kept_secs)}</p>
    </section>
  );
}
