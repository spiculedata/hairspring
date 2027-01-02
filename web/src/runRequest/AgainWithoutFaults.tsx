import { useRef, useState } from 'react';
import { api } from '../api';
import { startAccess } from '../me';
import { useMe } from '../meStore';
import { navigate, runPath } from '../router';
import { startErrorText } from '../startRun';
import type { Target } from '../types';
import { seedTooLarge } from './filledIn';
import type { RunRequest } from './request';
import * as w from './requestWording';

const NOTE_ID = 'again-without-faults-note';

/** One seed once more with the target's faults left out. The start form has no such choice, so this has a button of its own. */
export function AgainWithoutFaults({ target, request }: { target: Target; request: RunRequest }) {
  const access = startAccess(useMe());
  const [message, setMessage] = useState<string>();
  const [pending, setPending] = useState(false);
  // A second press in the same tick does not see new state, so the guard is a ref.
  const inFlight = useRef(false);
  const seed = Number(request.seed);
  const { budget } = request;
  if ((target.faults?.length ?? 0) === 0) return <p className="note filled-in">{w.noFaultsNow(target.name)}</p>;
  if (!Number.isSafeInteger(seed)) return <p className="note filled-in">{seedTooLarge(request.seed)}</p>;

  const start = async () => {
    if (inFlight.current) return;
    inFlight.current = true;
    setPending(true);
    setMessage(undefined);
    try {
      const { run } = await api.startRun({ target: target.name, seed, without_faults: true, ...(budget === undefined ? {} : { budget }) });
      navigate(runPath(run.id));
    } catch (e) {
      setMessage(startErrorText(e));
    } finally {
      inFlight.current = false;
      setPending(false);
    }
  };
  return (
    <>
      <div className="row">
        <button type="button" disabled={pending || !access.canStart} aria-describedby={access.note === undefined ? undefined : NOTE_ID} onClick={() => void start()}>
          {pending ? w.STARTING : w.withoutFaultsButton(request.seed)}
        </button>
        {access.note !== undefined && <span id={NOTE_ID} className="muted" role="status">{access.note}</span>}
      </div>
      {message !== undefined && <p className="error" role="alert">{message}</p>}
    </>
  );
}
