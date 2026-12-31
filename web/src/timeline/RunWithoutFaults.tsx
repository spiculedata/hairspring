import { useRef, useState } from 'react';
import { api } from '../api';
import { startAccess } from '../me';
import { useMe } from '../meStore';
import { navigate, runPath } from '../router';
import { startErrorText } from '../startRun';
import { usePolling } from '../usePolling';
import * as w from './timelineWording';

/** Whether the server says that runs of the target can have faults, and so can leave them out. Not known counts as no. */
function useHasFaults(target: string | undefined): boolean {
  const targets = usePolling(api.targets, 3_600_000, () => true).data;
  return (targets?.find((t) => t.name === target)?.faults?.length ?? 0) > 0;
}

/** Runs a trial's seed once more and leaves the faults out: the first question after a failure that had some. */
export function RunWithoutFaults({ target, seed }: { target: string | undefined; seed: string }) {
  const access = startAccess(useMe());
  const hasFaults = useHasFaults(target);
  const [message, setMessage] = useState<string>();
  const [pending, setPending] = useState(false);
  // A second press in the same tick does not see new state, so the guard is a ref.
  const inFlight = useRef(false);
  const exact = Number(seed);
  // The browser cannot send a larger seed exactly, and another seed would be another trial.
  if (target === undefined || !hasFaults || !Number.isSafeInteger(exact)) return null;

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
  return (
    <div className="without-faults">
      <div className="actions">
        <button type="button" className="secondary" disabled={pending || !access.canStart} aria-describedby="without-faults-note" onClick={start}>
          {pending ? w.WITHOUT_FAULTS_STARTING : w.WITHOUT_FAULTS}
        </button>
      </div>
      <p className="muted" id="without-faults-note">
        {access.note ?? w.WITHOUT_FAULTS_NOTE}
      </p>
      {message !== undefined && (
        <p className="error" role="alert">
          {message}
        </p>
      )}
    </div>
  );
}
