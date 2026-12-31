// @vitest-environment happy-dom
import { act, cleanup, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { setToken } from '../api';
import { MAX_BACKOFF_MS } from '../pollPolicy';
import { REOPEN_MS, RETRY_MS, useRunActivity } from './useRunActivity';

const sse = (id: number, event: string, data: object) => `id: ${id}\nevent: ${event}\ndata: ${JSON.stringify(data)}\n\n`;
const progress = (id: number, message: string, more: object = {}) => sse(id, 'progress', { message, steps: 0, trials: 0, ...more });

/** A stream that ends with nothing new. */
const QUIET = ': keep-alive\n\n';

/** Answers each request for the stream with the next of `answers`, then with a stream that stays open. */
function serve(...answers: (string | number | Response)[]) {
  const urls: string[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string) => {
      urls.push(String(url));
      const next = answers.shift();
      if (next === undefined) return new Promise<Response>(() => undefined);
      if (next instanceof Response) return next;
      return typeof next === 'number' ? new Response('{"error":"no"}', { status: next }) : new Response(next);
    }),
  );
  return urls;
}

const settle = (ms = 0) => act(() => vi.advanceTimersByTimeAsync(ms));

describe('useRunActivity', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    vi.useRealTimers();
    setToken(null);
  });

  it('gives the latest report before the first trial and the input id', async () => {
    serve(progress(1, 'building') + progress(2, 'starting', { input_id: 'ab8ad84e25a2' }) + progress(3, 'waiting: 0 s'));
    const { result } = renderHook(() => useRunActivity('run_1', true));
    await settle();
    expect(result.current.lines).toHaveLength(3);
    expect(result.current.setUp).toBe('waiting: 0 s');
    expect(result.current.inputId).toBe('ab8ad84e25a2');
  });

  it('has no set-up report once a trial is counted, and keeps the input id', async () => {
    serve(progress(1, 'starting', { input_id: 'ab8ad84e25a2' }) + progress(2, '1 of 9 trials run', { trials: 1 }));
    const { result } = renderHook(() => useRunActivity('run_1', true));
    await settle();
    expect(result.current.setUp).toBeUndefined();
    expect(result.current.inputId).toBe('ab8ad84e25a2');
  });

  it('forgets the last attempt’s set-up and input id when the run is started again', async () => {
    serve(progress(1, 'starting', { input_id: 'ab8ad84e25a2' }) + sse(2, 'started', {}));
    const { result } = renderHook(() => useRunActivity('run_1', true));
    await settle();
    expect(result.current.setUp).toBeUndefined();
    expect(result.current.inputId).toBeUndefined();
  });

  it('keeps the input id after its line has left the log', async () => {
    const many = Array.from({ length: 300 }, (_, i) => progress(i + 2, `trial ${i}`)).join('');
    serve(progress(1, 'starting', { input_id: 'ab8ad84e25a2' }) + many);
    const { result } = renderHook(() => useRunActivity('run_1', true));
    await settle();
    expect(result.current.lines).toHaveLength(200);
    expect(result.current.inputId).toBe('ab8ad84e25a2');
  });

  it('ignores an input id that is not a short plain word', async () => {
    serve(progress(1, 'starting', { input_id: 'a b\u202e' }) + progress(2, 'starting', { input_id: 7 }));
    const { result } = renderHook(() => useRunActivity('run_1', true));
    await settle();
    expect(result.current.inputId).toBeUndefined();
  });

  it('opens the stream again where it left off when the server ends it during the run', async () => {
    const urls = serve(progress(4, 'waiting: 600 s'), progress(5, 'waiting: 605 s'));
    const { result } = renderHook(() => useRunActivity('run_1', true));
    await settle();
    await settle(REOPEN_MS);
    expect(urls).toEqual(['/api/runs/run_1/events', '/api/runs/run_1/events?after=4']);
    expect(result.current.setUp).toBe('waiting: 605 s');
    expect(result.current.lines).toHaveLength(2);
  });

  // A page in a hidden tab does not poll the run, so it goes on believing that the run is live.
  it.each(['finished', 'cancelled'])('does not open the stream again after a %s event, though the page still thinks the run is live', async (over) => {
    const urls = serve(progress(1, 'starting') + sse(2, over, {}));
    renderHook(() => useRunActivity('run_1', true));
    await settle();
    await settle(600_000);
    expect(urls).toHaveLength(1);
  });

  it('asks less and less often while streams end with nothing new, and at the usual pace once there is something', async () => {
    const urls = serve(...Array<string>(40).fill(QUIET));
    renderHook(() => useRunActivity('run_1', true));
    await settle();
    await settle(REOPEN_MS);
    expect(urls).toHaveLength(2);
    await settle(10 * MAX_BACKOFF_MS);
    expect(urls.length).toBeLessThan(16);
    cleanup();
    const lively = serve(QUIET, QUIET, QUIET, progress(1, 'starting'), progress(2, 'starting'));
    renderHook(() => useRunActivity('run_2', true));
    await settle();
    await settle(REOPEN_MS * (1 + 2 + 4));
    expect(lively).toHaveLength(4);
    await settle(REOPEN_MS);
    expect(lively).toHaveLength(5);
  });

  it('goes on following a run that is given to another worker', async () => {
    const urls = serve(sse(1, 'started', {}) + progress(2, 'waiting'), QUIET, sse(3, 'started', {}) + progress(4, 'starting', { input_id: 'b1' }));
    const { result } = renderHook(() => useRunActivity('run_1', true));
    await settle();
    await settle(MAX_BACKOFF_MS);
    expect(result.current.setUp).toBe('starting');
    expect(result.current.inputId).toBe('b1');
    expect(urls.length).toBeGreaterThanOrEqual(3);
  });

  it('stops on a 401 and starts again once a token is entered', async () => {
    const urls = serve(401, progress(1, 'starting'));
    const { result } = renderHook(() => useRunActivity('run_1', true));
    await settle();
    await settle(RETRY_MS * 5);
    expect(urls).toHaveLength(1);
    act(() => setToken('abc'));
    await settle();
    expect(result.current.setUp).toBe('starting');
  });

  it.each([
    ['0', RETRY_MS],
    ['60', 60_000],
  ])('waits at least the usual time after a failure, and longer when the server says so (Retry-After %s)', async (header, wait) => {
    const busy = () => new Response('{"error":"no"}', { status: 503, headers: { 'Retry-After': header } });
    const urls = serve(busy(), busy());
    renderHook(() => useRunActivity('run_1', true));
    await settle();
    await settle(wait - 1);
    expect(urls).toHaveLength(1);
    await settle(1);
    expect(urls).toHaveLength(2);
  });

  it('tries again later when the server has no stream free, and not when the run is unknown', async () => {
    const busy = serve(429, progress(1, 'starting'));
    const { result, unmount } = renderHook(() => useRunActivity('run_1', true));
    await settle();
    await settle(RETRY_MS - 1);
    expect(busy).toHaveLength(1);
    await settle(1);
    expect(result.current.setUp).toBe('starting');
    unmount();
    const unknown = serve(404, progress(1, 'starting'));
    renderHook(() => useRunActivity('run_1', true));
    await settle();
    await settle(RETRY_MS * 5);
    expect(unknown).toHaveLength(1);
  });

  it('reads the last events once when the run ends, with no line twice', async () => {
    const urls = serve(progress(1, 'starting'), sse(2, 'finished', { state: 'passed' }));
    const { result, rerender } = renderHook(({ live }) => useRunActivity('run_1', live), { initialProps: { live: true } });
    await settle();
    rerender({ live: false });
    await settle();
    await settle(RETRY_MS * 5);
    expect(urls).toEqual(['/api/runs/run_1/events', '/api/runs/run_1/events?after=1']);
    expect(result.current.lines.map((l) => l.event)).toEqual(['progress', 'finished']);
  });

  it('starts afresh for another run', async () => {
    const urls = serve(progress(8, 'starting', { input_id: 'ab8ad84e25a2' }));
    const { result, rerender } = renderHook(({ id }) => useRunActivity(id, true), { initialProps: { id: 'run_1' } });
    await settle();
    rerender({ id: 'run_2' });
    await settle();
    expect(urls[1]).toBe('/api/runs/run_2/events');
    expect(result.current).toEqual({ lines: [] });
  });

  it('stops asking once the page is left', async () => {
    const urls = serve(progress(1, 'starting'), progress(2, 'starting'));
    const { unmount } = renderHook(() => useRunActivity('run_1', true));
    await settle();
    unmount();
    await settle(RETRY_MS * 5);
    expect(urls).toHaveLength(1);
  });
});
