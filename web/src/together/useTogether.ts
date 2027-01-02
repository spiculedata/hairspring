import { useEffect, useMemo, useState } from 'react';
import { branchesApi, type Branch } from '../savedPoint/branches';
import { trialApi } from '../trial/api';
import { TEST_SERVICE } from '../wording';
import type { TrialEvents } from '../timeline/types';
import type { TrialDetailResponse } from '../trial/types';
import { momentsIn, rowsOf, streamNumber, type Row, type Service, type Unplaced } from './model';

/** Requests for output that are under way at once. */
const MOST_AT_ONCE = 6;

/** All output of a trial in one list, or why there is none. `unordered`: the record does not say. */
export type Together =
  | { readonly status: 'unordered' | 'loading' | 'wrong' }
  | { readonly status: 'error'; readonly error: string }
  | { readonly status: 'ready'; readonly rows: readonly Row[]; readonly services: readonly Service[]; readonly unplaced: Unplaced; readonly momentsFailed: boolean };

/** The services by their numbers in the record. The first event is the start of the test, so it has the test service's name. */
export function servicesOf(detail: TrialDetailResponse): Service[] {
  const [first] = detail.guest.events?.list ?? [];
  const test = first?.kind === 'start' && first.service !== undefined ? first.service : TEST_SERVICE;
  return [
    { number: 0, name: test, omitted: detail.output_omitted_bytes, incomplete: detail.output_incomplete },
    ...(detail.output_services ?? []).map((s) => ({ number: s.service, name: s.guest.name, omitted: s.output_omitted_bytes, incomplete: s.output_incomplete })),
  ];
}

type Texts = { readonly status: 'loading' } | { readonly status: 'error'; readonly error: string } | { readonly status: 'ready'; readonly texts: ReadonlyMap<number, string> };

async function loadTexts(runId: string, seq: number, order: readonly number[], signal: AbortSignal): Promise<ReadonlyMap<number, string>> {
  // A stream that has no line in the order is empty, and need not be asked for.
  const wanted = [...new Set(order.filter((what, i) => i % 2 === 0 && what >= 0))];
  const texts = new Map<number, string>();
  const take = async () => {
    for (let stream = wanted.shift(); stream !== undefined; stream = wanted.shift()) {
      const service = Math.floor(stream / 2);
      texts.set(stream, await trialApi.output(runId, seq, stream === streamNumber(service, 'stderr') ? 'stderr' : 'stdout', service, signal));
    }
  };
  await Promise.all(Array.from({ length: MOST_AT_ONCE }, take));
  return texts;
}

function useTexts(runId: string, seq: number, order: readonly number[] | undefined): Texts {
  const [state, setState] = useState<Texts>({ status: 'loading' });
  useEffect(() => {
    if (order === undefined) return;
    const ctl = new AbortController();
    setState({ status: 'loading' });
    loadTexts(runId, seq, order, ctl.signal)
      .then((texts) => {
        if (!ctl.signal.aborted) setState({ status: 'ready', texts });
      })
      .catch((e: unknown) => {
        if (!ctl.signal.aborted) setState({ status: 'error', error: e instanceof Error ? e.message : String(e) });
        ctl.abort();
      });
    return () => ctl.abort();
  }, [runId, seq, order]);
  return state;
}

interface Moments {
  readonly branches: readonly Branch[];
  readonly failed: boolean;
}

const NO_EVENTS: TrialEvents = { list: [], lost: 0 };
const NO_MOMENTS: Moments = { branches: [], failed: false };

function useMoments(runId: string, isWanted: boolean): Moments {
  const [moments, setMoments] = useState(NO_MOMENTS);
  useEffect(() => {
    if (!isWanted) return;
    let isGone = false;
    const take = (m: Moments) => {
      if (!isGone) setMoments(m);
    };
    branchesApi.points(runId).then(
      (p) => take({ branches: p.branches, failed: false }),
      () => take({ branches: [], failed: true }),
    );
    return () => {
      isGone = true;
    };
  }, [runId, isWanted]);
  return moments;
}

/** Loads what the one list needs. For a trial without an order it asks the server nothing. */
export function useTogether(runId: string, seq: number, detail: TrialDetailResponse | undefined): Together {
  const order = detail?.output_order;
  const texts = useTexts(runId, seq, order);
  const points = useMoments(runId, order !== undefined);
  return useMemo((): Together => {
    if (detail === undefined || order === undefined) return { status: 'unordered' };
    if (texts.status !== 'ready') return texts;
    const services = servicesOf(detail);
    const rows = rowsOf(order, texts.texts, services, detail.guest.events ?? NO_EVENTS);
    if (rows === undefined) return { status: 'wrong' };
    const moments = momentsIn(rows, points.branches, { runId, seq });
    return { status: 'ready', services, ...moments, momentsFailed: points.failed };
  }, [detail, order, texts, points, runId, seq]);
}
