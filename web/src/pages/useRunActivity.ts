import { useEffect, useRef, useState } from 'react';
import { withEvent, type RunActivity } from '../activity';
import { streamRunEvents } from '../api';
import { backoffDelay, retryDelay, STOP_ON_UNAUTHORIZED } from '../pollPolicy';
import { useTokenVersion } from '../useTokenVersion';

/** How long after the server ended the stream of a run that is still going it is opened again (it ends each after ten minutes). */
export const REOPEN_MS = 2_000;
/** How long after a failed request, unless the server asks for longer. */
export const RETRY_MS = 10_000;

const NONE: RunActivity = { lines: [] };
const LAST_EVENTS: readonly string[] = ['finished', 'cancelled'];

/**
 * The run's events as they arrive, and what they say about the run. It lives with the page, not the Activity tab, so
 * lines that arrive while another tab is showing are there when the reader opens it.
 *
 * While the run is `active` a stream that ends is opened again after the last event read, less and less often while
 * nothing new comes, until an event says that the run is over: a page in a hidden tab does not poll the run, so
 * `active` can stay true long after that. When `active` changes the stream is opened once more, for the final events.
 */
export function useRunActivity(runId: string, active: boolean): RunActivity {
  const [activity, setActivity] = useState<RunActivity>(NONE);
  const read = useRef({ runId, lastId: '', over: false });
  const tokenVersion = useTokenVersion();
  useEffect(() => {
    if (read.current.runId !== runId) {
      read.current = { runId, lastId: '', over: false };
      setActivity(NONE);
    }
    const ctl = new AbortController();
    let timer: ReturnType<typeof setTimeout> | undefined;
    let quiet = 0;
    const open = async () => {
      quiet += 1;
      let wait: number | undefined;
      try {
        await streamRunEvents(
          runId,
          (e) => {
            if (ctl.signal.aborted) return;
            quiet = 0;
            read.current = { runId, lastId: e.id === '' ? read.current.lastId : e.id, over: LAST_EVENTS.includes(e.event) };
            setActivity((prev) => withEvent(prev, e));
          },
          ctl.signal,
          read.current.lastId,
        );
        wait = backoffDelay(REOPEN_MS, quiet);
      } catch (e) {
        // The polled state remains authoritative: a stream that fails is never an error of the page.
        wait = retryDelay(e, backoffDelay(RETRY_MS, quiet), STOP_ON_UNAUTHORIZED);
      }
      if (wait === undefined || !active || read.current.over || ctl.signal.aborted) return;
      timer = setTimeout(() => void open(), wait);
    };
    void open();
    return () => {
      ctl.abort();
      clearTimeout(timer);
    };
  }, [runId, active, tokenVersion]);
  return activity;
}
