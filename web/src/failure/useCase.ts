import { useEffect, useState } from 'react';
import { api } from '../api';
import { isNotFound } from '../pollPolicy';
import { trialApi } from '../trial/api';
import type { TrialDetailResponse } from '../trial/types';
import type { FailureDetail } from '../types';

const messageOf = (e: unknown): string => (e instanceof Error ? e.message : String(e));

/** What is asked for. `none`: there is nothing to ask for, or the server has none. `other`: what it has is not the one that was meant. */
export type Asked<T> =
  | { readonly status: 'loading' | 'none' | 'other' }
  | { readonly status: 'error'; readonly error: string; readonly isAsking: boolean; readonly retry: () => void }
  | { readonly status: 'ready'; readonly data: T };

/**
 * Asks once for each `key`; without a key it asks nothing. After an error it asks again only when the reader says so: the page is drawn
 * anew when a trial comes, and would take away what they had begun. An answer for an earlier key is dropped.
 */
function useAsked<T>(key: string | undefined, ask: (signal: AbortSignal) => Promise<T | undefined>): Asked<T> {
  const [held, setHeld] = useState<{ readonly key: string; readonly answer: Asked<T> }>();
  useEffect(() => {
    if (key === undefined) return;
    const ctl = new AbortController();
    const take = (answer: Asked<T>) => {
      if (!ctl.signal.aborted) setHeld({ key, answer });
    };
    const once = () =>
      ask(ctl.signal).then(
        (data) => take(data === undefined ? { status: 'none' } : { status: 'ready', data }),
        (e: unknown) => take(isNotFound(e) ? { status: 'none' } : { status: 'error', error: messageOf(e), isAsking: false, retry: () => again(messageOf(e)) }),
      );
    const again = (error: string) => {
      take({ status: 'error', error, isAsking: true, retry: () => undefined });
      void once();
    };
    void once();
    return () => ctl.abort();
    // `ask` is made from what `key` names.
  }, [key]);
  if (key === undefined) return { status: 'none' };
  return held?.key === key ? held.answer : { status: 'loading' };
}

/** The stored failure of a trial, by the id that the trial's own record has. */
export const useStoredFailure = (id: string | undefined): Asked<FailureDetail> => useAsked(id, () => api.failure(id ?? ''));

/** The number of the trial that ran a failure's seed. None for a run that kept no such trial, and for a server that does not say the seed. */
export const useSeqOfSeed = (runId: string, seed: string | undefined): Asked<number> =>
  useAsked(seed === undefined ? undefined : `${runId} ${seed}`, (signal) => trialApi.seqOfSeed(runId, seed ?? '', signal));

/** The trial with the number that was looked up. One that did not fail is another one: a stored failure is not its. */
export function useTrialOf(runId: string, seq: Asked<number>): Asked<TrialDetailResponse> {
  const at = seq.status === 'ready' ? seq.data : undefined;
  const trial = useAsked(at === undefined ? undefined : `${runId} ${at}`, (signal) => trialApi.detail(runId, at ?? 0, signal));
  if (seq.status !== 'ready') return seq;
  return trial.status === 'ready' && trial.data.trial.verdict !== 'violation' ? { status: 'other' } : trial;
}
