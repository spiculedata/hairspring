import { useEffect, useRef, useState } from 'react';
import { withEvent, type RunActivity } from '../activity';
import { ApiError, streamRunEvents } from '../api';

/** How long after the server ended the stream of a run that is still going it is opened again (it ends each after ten minutes). */
export const REOPEN_MS = 2_000;
/** How long after a failed request, unless the server says how long. */
export const RETRY_MS = 10_000;

const NONE: RunActivity = { lines: [] };

/** Whether asking again can help: the network, a server fault, or too many requests or open streams. */
const canRetry = (e: unknown): boolean => !(e instanceof ApiError) || e.status === 429 || e.status >= 500;

/**
 * The run's events as they arrive, and what they say about the run. It lives with the page, not the Activity tab, so
 * lines that arrive while another tab is showing are there when the reader opens it. While the run is `active` a stream
 * that ends is opened again after the last event read. `active` changes when the run ends, which opens it once more so
 * the final events are read.
 */
export function useRunActivity(runId: string, active: boolean): RunActivity {
  const [activity, setActivity] = useState<RunActivity>(NONE);
  const read = useRef({ runId, lastId: '' });
  useEffect(() => {
    if (read.current.runId !== runId) {
      read.current = { runId, lastId: '' };
      setActivity(NONE);
    }
    const ctl = new AbortController();
    let timer: ReturnType<typeof setTimeout> | undefined;
    const open = async () => {
      let wait = REOPEN_MS;
      try {
        await streamRunEvents(
          runId,
          (e) => {
            if (ctl.signal.aborted) return;
            if (e.id !== '') read.current.lastId = e.id;
            setActivity((prev) => withEvent(prev, e));
          },
          ctl.signal,
          read.current.lastId,
        );
      } catch (e) {
        // The polled state remains authoritative: a stream that fails is never an error of the page.
        if (!canRetry(e)) return;
        wait = (e instanceof ApiError ? e.retryAfterMs : undefined) ?? RETRY_MS;
      }
      if (active && !ctl.signal.aborted) timer = setTimeout(() => void open(), wait);
    };
    void open();
    return () => {
      ctl.abort();
      clearTimeout(timer);
    };
  }, [runId, active]);
  return activity;
}
