// @vitest-environment happy-dom
import { cleanup, render, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { page } from '../explorer/fixtures';
import { RunPage } from '../pages/RunPage';
import type { Run } from '../types';
import { TraceGlance } from './Trace';
import { stripPage } from './fixtures';
import { MAX_STRIP_TRIALS } from './strip';

const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status });
const run: Run = { id: 'run_1', target: 'shop', backend: 'sim', state: 'failed', seed: 1, created_at: 1, started_at: null, finished_at: 2, steps: 1, trials: 30_000, error: null };

/** The first strip page, then whatever `second` answers; `first` replaces the first answer. */
function serve(second: () => Response | Promise<Response>, first: () => Response = () => json(stripPage({ codes: 'pppp', next_cursor: '3' }))) {
  return vi.fn(async (url: string) => {
    const u = String(url);
    if (u.includes('/strip')) return u.includes('cursor') ? second() : first();
    if (u.includes('/properties')) return json(page());
    if (u.includes('/events')) return new Promise<Response>(() => undefined);
    if (u.includes('/coverage')) return json({}, 404);
    return u.startsWith('/api/runs/run_1') ? json({ run, failures: [] }) : json({}, 404);
  });
}

const PLACES = [
  ['the run page', () => <RunPage id="run_1" />],
  ['the overview', () => <TraceGlance runId="run_1" trials={30_000} />],
] as const;

describe.each(PLACES)('a trace that is not whole, on %s', (_, place) => {
  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
  });

  const shown = async (answer: ReturnType<typeof serve>, words: RegExp) => {
    vi.stubGlobal('fetch', answer);
    render(place());
    await waitFor(() => expect(screen.getByText(words)).toBeTruthy());
  };

  it('says so when the rest could not be loaded', async () => {
    await shown(serve(() => json({ error: 'boom' }, 500)), /could not be loaded.*A failure may be missing/);
    expect(document.body.textContent).toContain('4 judged: 4 did not fail');
  });

  it('says so while the rest is loading', async () => {
    await shown(serve(() => new Promise<Response>(() => undefined)), /first 4 trials.*still loading/);
  });

  it('says so when it stops at the most it holds', async () => {
    const full = () => json(stripPage({ codes: 'p'.repeat(MAX_STRIP_TRIALS), next_cursor: String(MAX_STRIP_TRIALS - 1) }));
    const more = () => json(stripPage({ first_seq: MAX_STRIP_TRIALS, codes: 'v' }));
    await shown(serve(more, full), /first 250,000 trials only.*A later failure is not shown/);
  });

  it('says so when nothing could be loaded', async () => {
    await shown(serve(() => json({}, 500), () => json({ error: 'boom' }, 500)), /The trace could not be loaded/);
  });

  it('adds nothing to a whole trace', async () => {
    vi.stubGlobal('fetch', serve(() => json({}, 500), () => json(stripPage({ codes: 'ppv' }))));
    render(place());
    await waitFor(() => expect(document.body.textContent).toContain('3 judged: 1 failed'));
    await waitFor(() => expect(document.querySelector('.trace-partial')).toBeNull());
  });
});
