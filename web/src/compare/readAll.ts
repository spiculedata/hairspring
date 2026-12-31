import { useCallback, useEffect, useState } from 'react';
import { api } from '../api';
import { seedsApi } from '../seeds/api';
import type { TrialRow } from '../trial/types';
import type { PropertyRow, RunHeader } from '../types';
import type { Side } from './compareModel';

/** Rows asked for in one request: the most the server gives. */
export const READ_PAGE = 500;
/** Most trials read of one run. It is the most a run may have, so reading stops here only if that limit is raised. */
export const MAX_TRIALS_READ = 10_000;
/** Most properties read of one run. */
export const MAX_PROPERTIES_READ = 5000;

interface Chunk<T> {
  readonly rows: readonly T[];
  readonly next: string | null;
}

/** Reads a list page by page until it ends or `cap` rows are held. A cursor that does not move ends it too. */
export async function readAll<T>(load: (cursor: string | undefined) => Promise<Chunk<T>>, cap: number, onProgress: (rows: number) => void): Promise<Side<T>> {
  let rows: readonly T[] = [];
  let cursor: string | undefined;
  for (;;) {
    const chunk = await load(cursor);
    rows = [...rows, ...chunk.rows];
    if (chunk.next === null) return { rows, complete: true };
    if (rows.length >= cap || chunk.next === cursor) return { rows, complete: false };
    cursor = chunk.next;
    onProgress(rows.length);
  }
}

export interface Reading<T> {
  /** Set once everything was read. */
  readonly side: Side<T> | undefined;
  readonly sofar: number;
  readonly error: string | undefined;
  readonly retry: () => void;
}

/** Runs `read` when the component mounts and on `retry`. `read` is keyed by the run, which a mounted reader never changes. */
function useReading<T>(read: (signal: AbortSignal, onProgress: (rows: number) => void) => Promise<Side<T>>): Reading<T> {
  const [side, setSide] = useState<Side<T>>();
  const [sofar, setSofar] = useState(0);
  const [error, setError] = useState<string>();
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    const ctl = new AbortController();
    const unlessGone = <V,>(set: (v: V) => void) => (v: V) => {
      if (!ctl.signal.aborted) set(v);
    };
    setError(undefined);
    setSofar(0);
    read(ctl.signal, unlessGone(setSofar)).then(
      unlessGone(setSide),
      unlessGone((e: unknown) => setError(e instanceof Error ? e.message : String(e))),
    );
    return () => ctl.abort();
  }, [read, attempt]);
  return { side, sofar, error, retry: useCallback(() => setAttempt((n) => n + 1), []) };
}

export function useAllTrials(runId: string): Reading<TrialRow> {
  return useReading(
    useCallback(
      (signal, onProgress) =>
        readAll(
          async (cursor) => {
            const page = await seedsApi.trials(runId, {}, { cursor, limit: READ_PAGE }, signal);
            return { rows: page.trials, next: page.next_cursor };
          },
          MAX_TRIALS_READ,
          onProgress,
        ),
      [runId],
    ),
  );
}

/** Every property of a run, and the header that says how the run ended and what its data is worth. */
export function useAllProperties(runId: string): Reading<PropertyRow> & { header: RunHeader | undefined } {
  const [header, setHeader] = useState<RunHeader>();
  const reading = useReading<PropertyRow>(
    useCallback(
      (signal, onProgress) =>
        readAll(
          async (cursor) => {
            const page = await api.properties(runId, { sort: 'id', limit: READ_PAGE, cursor }, signal);
            if (!signal.aborted) setHeader(page.header);
            return { rows: page.properties, next: page.next_cursor };
          },
          MAX_PROPERTIES_READ,
          onProgress,
        ),
      [runId],
    ),
  );
  return { ...reading, header };
}
