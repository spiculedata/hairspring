import { useCallback, useEffect, useRef, useState } from 'react';
import { ApiError, request } from '../api';
import { addHits, addSeeds, countOf, type HitsSoFar, type SeedsSoFar } from './model';
import { outputApiUrl, type OutputQuery } from './query';
import { isHitsPage, isSeedsPage } from './types';

const SEEDS_PER_PAGE = 2000;
const HITS_PER_PAGE = 50;
/** Requests one step makes before it stops and lets the reader decide whether to go on. */
const MAX_REQUESTS = 40;
/** How often a request the server was too busy for is made again, and the longest wait before one. */
const BUSY_TRIES = 5;
const MAX_WAIT_MS = 10_000;
const BAD_SHAPE = 'the server sent an output search response in an unexpected shape';

export interface OutputSearch {
  readonly seeds?: SeedsSoFar;
  readonly hits?: HitsSoFar;
  readonly busy: boolean;
  readonly error?: string;
}

type Update = (part: Partial<OutputSearch>) => void;

const wait = (ms: number, signal: AbortSignal): Promise<void> =>
  new Promise((resolve) => {
    const timer = setTimeout(resolve, ms);
    signal.addEventListener('abort', () => {
      clearTimeout(timer);
      resolve();
    });
  });

/** A page, asked for again after the wait the server names when it is busy (429). */
async function getPage<T>(url: string, isPage: (v: unknown) => v is T, signal: AbortSignal): Promise<T> {
  for (let attempt = 1; ; attempt += 1) {
    try {
      const body = await request<unknown>(url, { signal });
      if (!isPage(body)) throw new ApiError(502, BAD_SHAPE);
      return body;
    } catch (e) {
      if (!(e instanceof ApiError) || e.status !== 429 || attempt >= BUSY_TRIES || signal.aborted) throw e;
      await wait(Math.min(e.retryAfterMs ?? 1000, MAX_WAIT_MS), signal);
    }
  }
}

async function readSeeds(runId: string, q: OutputQuery, from: SeedsSoFar | undefined, update: Update, signal: AbortSignal): Promise<SeedsSoFar | undefined> {
  let so = from;
  for (let n = 0; n < MAX_REQUESTS && !signal.aborted && (so === undefined || so.cursor !== undefined); n += 1) {
    const url = outputApiUrl(runId, 'seeds', q, { cursor: so?.cursor, limit: SEEDS_PER_PAGE });
    so = addSeeds(so, await getPage(url, isSeedsPage, signal));
    update({ seeds: so });
  }
  return so;
}

/** Reads on until there is another page's worth of lines: a request can end at one of its limits with none. */
async function readHits(runId: string, q: OutputQuery, from: HitsSoFar | undefined, update: Update, signal: AbortSignal): Promise<void> {
  const wanted = (from?.hits.length ?? 0) + HITS_PER_PAGE;
  let so = from;
  for (let n = 0; n < MAX_REQUESTS && !signal.aborted; n += 1) {
    const limit = wanted - (so?.hits.length ?? 0);
    if (limit <= 0 || (so !== undefined && so.cursor === undefined)) return;
    so = addHits(so, await getPage(outputApiUrl(runId, 'search', q, { cursor: so?.cursor, limit }), isHitsPage, signal));
    update({ hits: so });
  }
}

/**
 * A search of a run's kept output: first which trials have the text, to the end of the run, then the first lines that
 * have it. `more` reads on from where either stopped. A new query, or a change of `turn`, starts again and drops what
 * is still under way.
 */
export function useOutputSearch(runId: string, query: OutputQuery, turn: number): OutputSearch & { more: () => void } {
  const [state, setState] = useState<OutputSearch>({ busy: false });
  const stateRef = useRef(state);
  stateRef.current = state;
  const controller = useRef<AbortController>(undefined);
  const { text, ignoreCase, verdict, stream } = query;

  const start = useCallback(
    (from: OutputSearch) => {
      controller.current?.abort();
      const ctl = new AbortController();
      controller.current = ctl;
      const update: Update = (part) => {
        if (!ctl.signal.aborted) setState((prev) => ({ ...prev, ...part }));
      };
      const q: OutputQuery = { text, ignoreCase, verdict, stream };
      setState({ ...from, busy: true, error: undefined });
      const work = async () => {
        const seeds = from.seeds !== undefined && from.seeds.cursor === undefined ? from.seeds : await readSeeds(runId, q, from.seeds, update, ctl.signal);
        if (seeds !== undefined && countOf(seeds, 'present') > 0) await readHits(runId, q, from.hits, update, ctl.signal);
      };
      work()
        .catch((e: unknown) => update({ error: e instanceof Error ? e.message : String(e) }))
        .finally(() => update({ busy: false }));
    },
    [runId, text, ignoreCase, verdict, stream],
  );

  useEffect(() => {
    if (text === '') setState({ busy: false });
    else start({ busy: true });
    return () => controller.current?.abort();
  }, [start, text, turn]);

  const more = useCallback(() => {
    if (!stateRef.current.busy) start(stateRef.current);
  }, [start]);
  return { ...state, more };
}
