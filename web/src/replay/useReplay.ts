import { useRef, useState, type RefObject } from 'react';
import { api } from '../api';
import type { ReplayResult } from '../types';
import { machineChangedReason, replayAnyway } from './ReplayAnyway';

export interface Replay {
  readonly result: ReplayResult | undefined;
  readonly error: string | undefined;
  /** Why the server refused, when the machine or its software changed. */
  readonly machineChanged: string | undefined;
  /** Which of the two replays is going on. */
  readonly going: 'replay' | 'anyway' | undefined;
  /** The page's own Replay button, which takes the keyboard when the other one goes away. */
  readonly button: RefObject<HTMLButtonElement | null>;
  readonly run: () => Promise<void>;
  readonly runAnyway: () => Promise<void>;
}

/** Replays of one failure, one at a time. What an earlier one showed goes away when another starts, so that it never stands beside a refusal. */
export function useReplay(bundle: string | undefined): Replay {
  const [result, setResult] = useState<ReplayResult>();
  const [error, setError] = useState<string>();
  const [machineChanged, setMachineChanged] = useState<string>();
  const [going, setGoing] = useState<Replay['going']>();
  const button = useRef<HTMLButtonElement>(null);
  const inFlight = useRef(false);

  const replay = async (which: 'replay' | 'anyway', send: (bundle: string) => Promise<ReplayResult>) => {
    if (bundle === undefined || inFlight.current) return;
    inFlight.current = true;
    setGoing(which);
    setResult(undefined);
    setError(undefined);
    if (which === 'replay') setMachineChanged(undefined);
    try {
      setResult(await send(bundle));
      setMachineChanged(undefined);
    } catch (e) {
      const reason = machineChangedReason(e);
      if (reason === undefined) setError(e instanceof Error ? e.message : String(e));
      else setMachineChanged(reason);
    } finally {
      inFlight.current = false;
      setGoing(undefined);
    }
  };
  const runAnyway = () =>
    replay('anyway', async (b) => {
      const answer = await replayAnyway(b);
      button.current?.focus();
      return answer;
    });
  return { result, error, machineChanged, going, button, run: () => replay('replay', api.replay), runAnyway };
}
