import { useRef, useState } from 'react';
import { api } from '../api';
import { startAccess } from '../me';
import { useMe } from '../meStore';
import { navigate, runPath } from '../router';
import { startErrorText } from '../startRun';
import { usePolling } from '../usePolling';
import * as w from './timelineWording';

/** Whether the server says that runs of the target can have faults, and so can leave them out. Undefined until it has answered; an error counts as no. */
function useHasFaults(target: string | undefined): boolean | undefined {
  const { data, error } = usePolling(api.targets, 3_600_000, () => true);
  if (data === undefined) return error === undefined ? undefined : false;
  return (data.find((t) => t.name === target)?.faults?.length ?? 0) > 0;
}

export interface RerunWithoutFaults {
  readonly canStart: boolean;
  readonly pending: boolean;
  readonly note: string;
  /** Why the run could not be started. */
  readonly message: string | undefined;
  readonly start: () => void;
}

/** Runs a trial's seed once more and leaves the faults out: the first question after a failure that had some. Undefined when it cannot be offered, `unknown` until that is clear. */
export function useRunWithoutFaults(target: string | undefined, seed: string): RerunWithoutFaults | 'unknown' | undefined {
  const access = startAccess(useMe());
  const hasFaults = useHasFaults(target);
  const [message, setMessage] = useState<string>();
  const [pending, setPending] = useState(false);
  // A second press in the same tick does not see new state, so the guard is a ref.
  const inFlight = useRef(false);
  const exact = Number(seed);
  // The browser cannot send a larger seed exactly, and another seed would be another trial.
  if (target === undefined || hasFaults === false || !Number.isSafeInteger(exact)) return undefined;
  if (hasFaults === undefined) return 'unknown';

  const start = async () => {
    if (inFlight.current) return;
    inFlight.current = true;
    setPending(true);
    setMessage(undefined);
    try {
      const { run } = await api.startRun({ target, seed: exact, without_faults: true });
      navigate(runPath(run.id));
    } catch (e) {
      setMessage(startErrorText(e));
    } finally {
      inFlight.current = false;
      setPending(false);
    }
  };
  return { canStart: access.canStart, pending, note: access.note ?? w.WITHOUT_FAULTS_NOTE, message, start: () => void start() };
}

const NOTE_ID = 'without-faults-note';

export function WithoutFaultsButton({ rerun, main }: { rerun: RerunWithoutFaults; main: boolean }) {
  return (
    <button type="button" className={main ? undefined : 'secondary'} disabled={rerun.pending || !rerun.canStart} aria-describedby={NOTE_ID} onClick={rerun.start}>
      {rerun.pending ? w.WITHOUT_FAULTS_STARTING : w.WITHOUT_FAULTS}
    </button>
  );
}

/** `plain` is for a trial that did not fail: there is no failure to speak of. */
export function WithoutFaultsNote({ rerun, plain }: { rerun: RerunWithoutFaults; plain?: string }) {
  return (
    <>
      <p className="muted" id={NOTE_ID}>
        {plain !== undefined && rerun.canStart ? plain : rerun.note}
      </p>
      {rerun.message !== undefined && (
        <p className="error" role="alert">
          {rerun.message}
        </p>
      )}
    </>
  );
}
