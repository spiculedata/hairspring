// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { header, page } from '../explorer/fixtures';
import { NO_FAILURES_YET } from '../wording';
import type { FailureSummary, Run, RunDetail } from '../types';
import { stripPage } from '../seeds/fixtures';
import { RunPage } from './RunPage';

const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status });

const run: Run = {
  id: 'run_1',
  target: 'lock-lease',
  backend: 'sim',
  state: 'running',
  seed: 7,
  created_at: 1,
  started_at: null,
  finished_at: null,
  steps: 10,
  trials: 4,
  error: null,
};
const failure: FailureSummary = {
  id: 'fail_1',
  run_id: 'run_1',
  target: 'lock-lease',
  message: 'lease handed out twice',
  original_len: 23,
  shrunk_len: 8,
  bundle_hash: 'cd'.repeat(32),
  created_at: 2,
};

function serve(detail: RunDetail, events?: string, codes?: string) {
  return vi.fn(async (url: string) => {
    const u = String(url);
    if (u.includes('/events') && events !== undefined) return new Response(events);
    if (u.includes('/events')) return new Promise<Response>(() => undefined);
    if (u === '/api/targets') return json({ targets: [{ name: 'g', kind: 'process', description: '', budget: {}, backend: 'dhyve', capabilities: { shared_start: true } }] });
    if (u.includes('/properties')) return json(page());
    if (u.includes('/coverage')) return json({}, 404);
    if (u.includes('/strip')) return codes === undefined ? json({}, 404) : json(stripPage({ codes }));
    if (u.includes('/trials')) return json({ run_id: 'run_1', trials: [], next_cursor: null, scanned_trials: 0 });
    if (u.startsWith('/api/runs/run_1')) return json(detail);
    return json({}, 404);
  });
}

const mount = async (search: string, detail: RunDetail = { run, failures: [failure] }, events?: string, codes?: string) => {
  window.history.replaceState({}, '', `/runs/run_1${search}`);
  vi.stubGlobal('fetch', serve(detail, events, codes));
  const view = render(<RunPage id="run_1" />);
  await waitFor(() => expect(screen.queryByText(/Loading run/)).toBeNull());
  return view;
};

const tab = (name: RegExp) => screen.getByRole('tab', { name });

describe('RunPage, compare', () => {
  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    window.history.replaceState({}, '', '/');
  });
  it('links to the page that compares this run with another', async () => {
    await mount('');
    expect(screen.getByRole('link', { name: 'Compare with another run' }).getAttribute('href')).toBe('/compare?a=run_1');
  });
});

describe('RunPage, a run without its faults', () => {
  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    window.history.replaceState({}, '', '/');
  });
  it('is named as such, and no other run is', async () => {
    await mount('', { run: { ...run, config_json: '{"target":"shop","seed":7,"without_faults":true}' }, failures: [] });
    expect(screen.getByText('Faults').closest('div')?.textContent).toBe('Faultsleft out: the same seed with nothing done to its services');
    cleanup();
    await mount('', { run: { ...run, config_json: '{"target":"shop","seed":7}' }, failures: [] });
    expect(screen.queryByText('Faults')).toBeNull();
  });
});

describe('RunPage tabs', () => {
  beforeEach(() => vi.useRealTimers());
  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    window.history.replaceState({}, '', '/');
  });

  it('offers the five sections in order and starts on Properties', async () => {
    await mount('');
    expect(screen.getAllByRole('tab').map((t) => t.textContent?.replace(/\s*[\d,]+$/, ''))).toEqual([
      'Properties',
      'Seeds and trials',
      'Output',
      'Failures',
      'Activity',
    ]);
    expect(tab(/^Properties/).getAttribute('aria-selected')).toBe('true');
    await waitFor(() => expect(screen.getByRole('tabpanel').querySelector('table')).not.toBeNull());
    expect(screen.queryByText('lease handed out twice')).toBeNull();
    expect(screen.queryByRole('heading', { name: 'Judged trials' })).toBeNull();
  });

  it('opens the tab the address names', async () => {
    await mount('?tab=failures');
    expect(tab(/^Failures/).getAttribute('aria-selected')).toBe('true');
    expect(screen.getByText('lease handed out twice')).toBeTruthy();
  });

  it('shows the first tab for an unknown tab name', async () => {
    await mount('?tab=nonsense');
    expect(tab(/^Properties/).getAttribute('aria-selected')).toBe('true');
  });

  it('writes the chosen tab to the address, and the plain address for the first tab', async () => {
    await mount('');
    fireEvent.click(tab(/^Activity/));
    expect(window.location.search).toBe('?tab=activity');
    expect(tab(/^Activity/).getAttribute('aria-selected')).toBe('true');
    fireEvent.click(tab(/^Properties/));
    expect(window.location.search).toBe('');
  });

  it('builds the tab address from the run id, not from whatever the address bar holds', async () => {
    await mount('');
    window.history.replaceState({}, '', '/runs/run_1/');
    fireEvent.click(tab(/^Activity/));
    expect(window.location.pathname).toBe('/runs/run_1');
    expect(window.location.search).toBe('?tab=activity');
  });

  it('follows the address when the reader goes back', async () => {
    await mount('');
    fireEvent.click(tab(/^Failures/));
    act(() => {
      window.history.replaceState({}, '', '/runs/run_1');
      window.dispatchEvent(new PopStateEvent('popstate'));
    });
    await waitFor(() => expect(tab(/^Properties/).getAttribute('aria-selected')).toBe('true'));
  });

  it('keeps the facts, the run panel and the actions above the tabs on every tab', async () => {
    await mount('?tab=activity');
    expect(screen.getByRole('heading', { level: 1, name: /lock-lease/ })).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Cancel run' })).toBeTruthy();
    expect(screen.getByText('Seed')).toBeTruthy();
  });

  it('opens a failed run that reported no property on its failures, with no filters over nothing', async () => {
    const none = { degraded: 0, perturbing: 0, inconclusive: 0, report_missing: 0 };
    const empty = { ...page({ header: header({ excluded: none }) }), counts_by_status: {}, properties: [], total: 0 };
    const others = serve({ run: { ...run, state: 'failed' }, failures: [failure] });
    window.history.replaceState({}, '', '/runs/run_1');
    vi.stubGlobal('fetch', vi.fn(async (url: string) => (String(url).includes('/properties') ? json(empty) : others(url))));
    render(<RunPage id="run_1" />);
    const tabs = await screen.findAllByRole('tab');
    expect(tabs[0]?.textContent).toContain('Failures');
    expect(tabs[0]?.getAttribute('aria-selected')).toBe('true');
    fireEvent.click(tab(/Properties/));
    expect(window.location.search).toBe('?tab=properties');
    expect(await screen.findByText(/No trial of this run reported a property/)).toBeTruthy();
    expect(screen.queryByLabelText(/Filter by id prefix/)).toBeNull();
  });

  it('shows the activity log only on the Activity tab', async () => {
    await mount('?tab=activity');
    expect(screen.getByRole('heading', { level: 2, name: 'Activity' })).toBeTruthy();
    cleanup();
    await mount('');
    expect(screen.queryByRole('heading', { level: 2, name: 'Activity' })).toBeNull();
  });

  it('says on the Seeds tab what the seeds start from, when the backend starts them from one saved state, and only there', async () => {
    const dhyve: RunDetail = { run: { ...run, backend: 'dhyve' }, failures: [] };
    await mount('?tab=seeds', dhyve, undefined, 'ev');
    expect(await screen.findByRole('heading', { level: 2, name: 'Where the seeds start' })).toBeTruthy();
    cleanup();
    await mount('', dhyve, undefined, 'ev');
    expect(screen.queryByRole('heading', { level: 2, name: 'Where the seeds start' })).toBeNull();
    cleanup();
    await mount('?tab=seeds');
    expect(screen.queryByRole('heading', { level: 2, name: 'Where the seeds start' })).toBeNull();
  });

  it.each(['running', 'cancelled', 'error'] as const)('does not say that no seed was judged beside a count of trials: %s, with no stored rows', async (state) => {
    const dhyve: Run = { ...run, backend: 'dhyve', state, trials: 5 };
    window.history.replaceState({}, '', '/runs/run_1?tab=seeds');
    const others = serve({ run: dhyve, failures: [] });
    const strip = { run_id: 'run_1', first_seq: 0, codes: '', legend: [], next_cursor: null, scanned_trials: 0 };
    vi.stubGlobal('fetch', vi.fn(async (url: string) => (String(url).includes('/strip') ? json(strip) : others(url))));
    render(<RunPage id="run_1" />);
    await waitFor(() => expect(screen.getAllByText(/stored/).length).toBeGreaterThan(0));
    expect(document.body.textContent).toContain('5 trials');
    expect(document.body.textContent).not.toMatch(/No seed has been judged|before a seed was judged/);
  });

  it('counts the failures in the Failures tab', async () => {
    await mount('');
    expect(screen.getByRole('tab', { name: 'Failures 1' })).toBeTruthy();
  });

  it('says there are none yet on a live run with no failures, and lists the first failing seed link only with one', async () => {
    await mount('?tab=failures', { run, failures: [] });
    expect(screen.getByText(NO_FAILURES_YET)).toBeTruthy();
  });

  it('shows the seed explorer in the Seeds tab, under the same title, and gives it its own address', async () => {
    await mount('?tab=seeds', undefined, undefined, 'ppv');
    expect(screen.getByRole('heading', { level: 1, name: /lock-lease/ })).toBeTruthy();
    expect(screen.getByRole('heading', { level: 2, name: 'Judged trials' })).toBeTruthy();
    expect(screen.getAllByRole('slider')).toHaveLength(1);
    await waitFor(() => expect(window.location.pathname + window.location.search).toBe('/runs/run_1/seeds'));
  });

  it('goes to the address of the seeds, and back to the run, from the tab list', async () => {
    await mount('');
    fireEvent.click(tab(/^Seeds/));
    expect(window.location.pathname).toBe('/runs/run_1/seeds');
    fireEvent.click(tab(/^Failures/));
    expect(window.location.pathname + window.location.search).toBe('/runs/run_1?tab=failures');
  });

  it('keeps the address of filtered seeds when the tab that is open is pressed again', async () => {
    window.history.replaceState({}, '', '/runs/run_1/seeds?verdict=violation');
    vi.stubGlobal('fetch', serve({ run, failures: [failure] }, undefined, 'ppv'));
    render(<RunPage id="run_1" seeds />);
    fireEvent.click(await screen.findByRole('tab', { name: /^Seeds/ }));
    expect(window.location.pathname + window.location.search).toBe('/runs/run_1/seeds?verdict=violation');
  });

  it('keeps the search of the output when the tab that is open is pressed again', async () => {
    const address = '?tab=output&q=lost&stream=stderr&verdict=violation';
    await mount(address);
    expect(tab(/^Output/).getAttribute('aria-selected')).toBe('true');
    expect((screen.getByLabelText('Text in a line') as HTMLInputElement).value).toBe('lost');
    fireEvent.click(tab(/^Output/));
    expect(window.location.search).toBe(address);
  });

  it('moves between tabs with the arrow keys', async () => {
    await mount('');
    fireEvent.keyDown(tab(/^Properties/), { key: 'End' });
    expect(window.location.search).toBe('?tab=activity');
    expect(document.activeElement).toBe(tab(/^Activity/));
  });
});

describe('RunPage before the first trial', () => {
  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    window.history.replaceState({}, '', '/');
  });

  const waiting = { message: 'waiting for the program: 30 s so far', steps: 0, trials: 0 };
  const event = (id: number, data: object) => `id: ${id}\nevent: progress\ndata: ${JSON.stringify(data)}\n\n`;
  const untried: Run = { ...run, steps: 0, trials: 0 };
  const starting = { message: 'starting', steps: 0, trials: 0, input_id: 'ab8ad84e25a2' };
  const valueOf = (term: string) => screen.queryByText(term, { selector: 'dt, dt button' })?.closest('dt')?.nextElementSibling?.textContent;

  it('says what the run is doing and the id of its input, whichever tab is open', async () => {
    await mount('', { run: untried, failures: [] }, event(1, starting) + event(2, waiting));
    await waitFor(() => expect(valueOf('Now')).toBe(waiting.message));
    expect(valueOf('Input id')).toBe('ab8ad84e25a2');
  });

  it('shows neither where the backend reports neither', async () => {
    await mount('?tab=activity', { run, failures: [] }, event(1, { message: '3 of 9 trials run', steps: 3, trials: 3 }));
    await waitFor(() => expect(screen.getByText('3 of 9 trials run')).toBeTruthy());
    expect(valueOf('Now')).toBeUndefined();
    expect(valueOf('Input id')).toBeUndefined();
  });

  it('does not say what it did before the first trial once the run counts one, though that report was not stored', async () => {
    await mount('', { run: { ...run, trials: 3 }, failures: [] }, event(1, starting));
    await waitFor(() => expect(valueOf('Input id')).toBe('ab8ad84e25a2'));
    expect(valueOf('Now')).toBeUndefined();
  });

  it('keeps the input id of a run that is over, and does not say it is still doing something', async () => {
    const over: Run = { ...run, state: 'error', error: 'cancelled' };
    await mount('', { run: over, failures: [] }, event(1, starting) + event(2, waiting));
    await waitFor(() => expect(valueOf('Input id')).toBe('ab8ad84e25a2'));
    expect(valueOf('Now')).toBeUndefined();
  });

  it('shows control and reordering characters in a report as visible escapes', async () => {
    await mount('', { run: untried, failures: [] }, event(1, { ...waiting, message: 'a\u202eb<b>c</b>' }));
    await waitFor(() => expect(valueOf('Now')).toContain('<b>c</b>'));
    expect(valueOf('Now')).not.toContain('\u202e');
  });
});

describe('RunPage, where to go next', () => {
  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    window.history.replaceState({}, '', '/');
  });
  const filled = (container: HTMLElement) => [...container.querySelectorAll('.actions .button:not(.secondary)')].map((e) => e.textContent);

  it('shows the trail back to the run list', async () => {
    await mount('');
    const trail = screen.getByRole('navigation', { name: 'Breadcrumb' });
    expect(trail.querySelector('a')?.getAttribute('href')).toBe('/runs');
    expect(trail.textContent).toContain('lock-lease');
  });

  it.each([['sim', true], ['hermit', false]])('counts the steps of a stored failure only where the backend has steps: %s', async (backend, counted) => {
    const stored = [{ id: 'fail_1', run_id: 'run_1', target: 'lock-lease', message: 'm', original_len: 3, shrunk_len: 3, bundle_hash: 'aa', created_at: 1 }];
    await mount('?tab=failures', { run: { ...run, backend }, failures: stored } as never);
    expect(document.querySelector('.stored-failures')?.textContent?.includes('(3 steps)')).toBe(counted);
  });

  it.each([['hermit', true], ['wasm', false]])('reads a count of reruns only out of a message whose backend makes one: %s', async (backend, isRead) => {
    const message = `property violated at sched-seed 3 (x); ${'reproduced'} 1/3`;
    const stored = [{ id: 'fail_1', run_id: 'run_1', target: 'lock-lease', message, original_len: 0, shrunk_len: 0, bundle_hash: 'aa', created_at: 1 }];
    await mount('?tab=failures', { run: { ...run, backend }, failures: stored } as never);
    expect(document.querySelector('.stored-failures')?.textContent?.includes('in the same way in 1 of 3 reruns')).toBe(isRead);
  });

  it('has one button to the failure, whose page has the trial too', async () => {
    const { container } = await mount('', undefined, undefined, 'ppvpv');
    await waitFor(() => expect(screen.getByRole('link', { name: 'Open the failure' }).getAttribute('href')).toBe('/failures/fail_1'));
    expect(screen.queryByRole('link', { name: 'Open the first failing trial' })).toBeNull();
    expect(filled(container)).toEqual(['Open the failure']);
  });

  it('makes the failing trial the next step where no failure is stored', async () => {
    const { container } = await mount('', { run, failures: [] }, undefined, 'v');
    await waitFor(() => expect(filled(container)).toEqual(['Open the first failing trial']));
  });

  it('offers no failing trial on a run whose trials did not fail, and draws no trace without trials', async () => {
    await mount('', { run, failures: [] }, undefined, 'ppp');
    await waitFor(() => expect(screen.getByRole('slider')).toBeTruthy());
    expect(screen.queryByRole('link', { name: 'Open the first failing trial' })).toBeNull();
    cleanup();
    await mount('', { run, failures: [] });
    expect(screen.queryByRole('slider')).toBeNull();
  });

  it('reads out the counts of the trace, which a canvas cannot', async () => {
    await mount('', undefined, undefined, 'ppv');
    const trace = await waitFor(() => screen.getByRole('slider'));
    expect(trace.getAttribute('aria-valuetext')).toContain('3 judged: 1 failed');
  });
});
