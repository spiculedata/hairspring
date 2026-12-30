// @vitest-environment happy-dom
import { act, cleanup, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { REOPEN_MS, RETRY_MS, useRunActivity } from './useRunActivity';

const sse = (id: number, event: string, data: object) => `id: ${id}\nevent: ${event}\ndata: ${JSON.stringify(data)}\n\n`;
const progress = (id: number, message: string, more: object = {}) => sse(id, 'progress', { message, steps: 0, trials: 0, ...more });

/** Answers each request for the stream with the next of `answers`, then with a stream that stays open. */
function serve(...answers: (string | number)[]) {
  const urls: string[] = [];
  vi.stubGlobal(
    'fetch',
    vi.fn(async (url: string) => {
      urls.push(String(url));
      const next = answers.shift();
      if (next === undefined) return new Promise<Response>(() => undefined);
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

  it('forgets the last attempt’s set-up when the run is started again', async () => {
    serve(progress(1, 'starting') + sse(2, 'started', {}));
    const { result } = renderHook(() => useRunActivity('run_1', true));
    await settle();
    expect(result.current.setUp).toBeUndefined();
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
