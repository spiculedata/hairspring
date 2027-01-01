import { useEffect, useState } from 'react';
import { experimentsAreOff } from '../me';
import { useMe } from '../meStore';
import './experiments.css';
import { ExperimentItem } from './ExperimentItem';
import { experimentsApi, MAX_LISTED, type Experiment, type ExperimentList } from './experimentsApi';
import * as w from './experimentWording';

export interface Earlier {
  readonly experiments: readonly Experiment[];
  readonly unreadable: number;
  /** The server's list is full, so older records of the trial may be missing from it. */
  readonly isCut: boolean;
}

/**
 * The records of a trial on a server that starts no experiment, for an admin; undefined when there are none, so that the page has
 * neither the section nor an item in its navigation. With a full list that is not known, so the section is there and says so. A list that cannot be had counts as none: an older server has no such records.
 */
export function useEarlierExperiments(runId: string, trial: number): Earlier | undefined {
  const isAsked = experimentsAreOff(useMe());
  const [list, setList] = useState<ExperimentList>();
  useEffect(() => {
    setList(undefined);
    if (!isAsked) return;
    let current = true;
    experimentsApi
      .list(runId)
      .then((l) => { if (current) setList(l); })
      .catch(() => undefined);
    return () => { current = false; };
  }, [isAsked, runId]);
  const experiments = list?.experiments.filter((e) => e.trial === trial) ?? [];
  const unreadable = list?.unreadable ?? 0;
  const isCut = (list?.experiments.length ?? 0) + unreadable >= MAX_LISTED;
  return experiments.length === 0 && !isCut ? undefined : { experiments, unreadable, isCut };
}

const nothing = () => undefined;

/** What was done before, to read only: no form, and nothing here starts anything. */
export function EarlierExperiments({ experiments, unreadable, isCut }: Earlier) {
  return (
    <section aria-labelledby="experiments-title" className="experiments">
      <h2 id="experiments-title" tabIndex={-1}>{w.TITLE}</h2>
      <p className="muted">{w.RECORD_NOTE}</p>
      <p className="note">{w.NOT_ENABLED}</p>
      {unreadable > 0 && <p className="note">{w.notRead(unreadable)}</p>}
      {experiments.length > 0 && (
        <ul className="experiment-list" aria-label={w.LIST_LABEL}>
          {experiments.map((e) => <ExperimentItem key={e.id} listed={e} isNew={false} onEnded={nothing} />)}
        </ul>
      )}
      {isCut && <p className="muted">{w.LIST_CUT}</p>}
    </section>
  );
}
