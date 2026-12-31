// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { header, page, row } from '../explorer/fixtures';
import { navigate } from '../router';
import { failingRow, seedRow } from '../seeds/fixtures';
import type { TrialRow } from '../trial/types';
import type { PropertyPage, Run, RunDetail } from '../types';
import { ComparePage } from './ComparePage';

const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status });
const run = (id: string, over: Partial<Run> = {}): Run => ({
  id, target: 'lock-lease', backend: 'sim', state: 'failed', seed: 1, created_at: 1, started_at: 1000, finished_at: 3000, steps: 1234, trials: 3, error: null,
  config_json: '{"seed":1,"budget":{"max_steps":5000,"max_trials":60,"wall_secs":30}}', ...over,
});

interface Fake {
  readonly detail: RunDetail;
  readonly trials?: readonly TrialRow[];
  readonly page?: PropertyPage;
}
const fake = (id: string, over: Partial<Run> = {}, rest: Partial<Fake> = {}): Fake => ({ detail: { run: run(id, over), failures: [] }, trials: [], page: page({ run_id: id, properties: [], counts_by_status: {} }), ...rest });

/** A server that holds these runs and pages trials two at a time, whatever limit is asked for. */
function serve(...runs: Fake[]) {
  return vi.fn(async (input: string) => {
    const url = new URL(String(input), 'http://x');
    const [, , , id, part] = url.pathname.split('/');
    if (url.pathname === '/api/runs') return json({ runs: runs.map((r) => r.detail.run).filter((r) => r.target === url.searchParams.get('target')) });
    const held = runs.find((r) => r.detail.run.id === id);
    if (!held) return json({ error: 'not found' }, 404);
    if (part === undefined) return json(held.detail);
    if (part === 'properties') return json(held.page);
    if (part === 'trials') {
      const after = Number(url.searchParams.get('cursor') ?? -1);
      const rest = (held.trials ?? []).filter((t) => t.seq > after);
      const trials = rest.slice(0, 2);
      return json({ run_id: id, trials, next_cursor: rest.length > 2 ? String(trials[1].seq) : null, scanned_trials: trials.length });
    }
    return json({}, 404);
  });
}

function mount(search: string, ...runs: Fake[]) {
  const fetch = serve(...runs);
  vi.stubGlobal('fetch', fetch);
  window.history.replaceState({}, '', `/compare${search}`);
  render(<ComparePage />);
  return fetch;
}
const urls = (fetch: ReturnType<typeof serve>) => fetch.mock.calls.map((c) => String(c[0]));
const text = () => document.body.textContent ?? '';
const table = (name: RegExp) => screen.getByRole('table', { name });
const rowsOf = (name: RegExp) => within(table(name)).getAllByRole('row').slice(1).map((r) => [...r.children].map((c) => c.textContent));

const failedAt = (seed: string, seq: number, over: Partial<TrialRow> = {}) => failingRow({ seed, seq, ...over });
const okAt = (seed: string, seq: number) => seedRow({ seed, seq });

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  window.history.replaceState({}, '', '/');
});

describe('ComparePage, two finished runs of one target', () => {
  const a = fake('run_a', {}, { trials: [failedAt('1', 0), okAt('2', 1), failedAt('3', 2)], page: page({ run_id: 'run_a' }) });
  const b = fake('run_b', { state: 'passed', trials: 3 }, { trials: [okAt('2', 0), okAt('3', 1), okAt('4', 2)], page: page({ run_id: 'run_b', properties: [row({ status: 'pass' })] }) });

  it('puts the facts and counts of both runs in one table, with a link to each run', async () => {
    mount('?a=run_a&b=run_b', a, b);
    const facts = await screen.findByRole('table', { name: /facts/i });
    expect(within(facts).getByRole('link', { name: 'run_a' }).getAttribute('href')).toBe('/runs/run_a');
    expect(within(facts).getByRole('link', { name: 'run_b' }).getAttribute('href')).toBe('/runs/run_b');
    await waitFor(() => expect(rowsOf(/facts/i)).toContainEqual(['Trials that failed', '2', '0']));
    const rows = rowsOf(/facts/i);
    expect(rows).toContainEqual(['Trials that did not fail', '1', '3']);
    expect(rows).toContainEqual(['Trials with no clear result', '0', '0']);
    expect(rows).toContainEqual(['Budget', '60 trials, 5,000 steps, 30 s', '60 trials, 5,000 steps, 30 s']);
  });

  it('reads every page of trials and lists each seed with both results, a link to each trial, and how they compare', async () => {
    const fetch = mount('?a=run_a&b=run_b', a, b);
    const show = (await screen.findByRole('combobox', { name: /show/i })) as HTMLSelectElement;
    expect([...show.options].map((o) => o.textContent)).toEqual(['All seeds (4)', 'Different (1)', 'Cannot tell (0)', 'Only in run A (1)', 'Only in run B (1)', 'Same (1)']);
    // The seeds that differ are what a reader came for, so they are shown first.
    expect(show.value).toBe('different');
    expect(rowsOf(/seeds/i).map((r) => [r[0], r[3]])).toEqual([['3', 'Different']]);
    fireEvent.change(show, { target: { value: 'all' } });
    expect(rowsOf(/seeds/i).map((r) => [r[0], r[3]])).toEqual([['1', 'Only in run A'], ['2', 'Same'], ['3', 'Different'], ['4', 'Only in run B']]);
    const three = within(table(/seeds/i)).getByRole('row', { name: /^3 / });
    expect(within(three).getAllByRole('link').map((l) => l.getAttribute('href'))).toEqual(['/runs/run_a/trials/2', '/runs/run_b/trials/1']);
    expect(three.textContent).toContain('wal.no-lost-commit');
    expect(urls(fetch).filter((u) => u.includes('/trials'))).toHaveLength(4);
  });

  it('puts the properties side by side by id', async () => {
    mount('?a=run_a&b=run_b', a, b);
    await screen.findByRole('table', { name: /properties/i });
    const [r] = rowsOf(/properties/i);
    expect(r[0]).toContain('wal.no-lost-commit');
    expect(r[1]).toContain('Failed');
    expect(r[2]).toContain('Held');
    expect(r[3]).toBe('Different');
  });

  it('says the inputs are not known to be equal, and that it cannot tell what a difference means', async () => {
    mount('?a=run_a&b=run_b', a, b);
    const inputs = await screen.findByRole('region', { name: /inputs/i });
    expect(inputs.textContent).toMatch(/not known whether .* same inputs/);
    expect(inputs.textContent).toMatch(/cannot tell what a difference/);
  });

  it('says so when the inputs are known to differ', async () => {
    mount('?a=run_a&b=run_b', a, fake('run_b', { backend: 'hermit' }));
    const inputs = await screen.findByRole('region', { name: /inputs/i });
    expect(inputs.textContent).toMatch(/inputs differ.*backend/i);
    expect(inputs.textContent).toMatch(/cannot tell what a difference/);
  });

  it('says when the budgets differ, and only then', async () => {
    const smaller = fake('run_b', { config_json: '{"seed":1,"budget":{"max_steps":10,"max_trials":60,"wall_secs":30}}' });
    mount('?a=run_a&b=run_b', a, smaller);
    expect((await screen.findByRole('region', { name: /inputs/i })).textContent).toMatch(/budgets differ/);
    cleanup();
    mount('?a=run_a&b=run_b', a, b);
    expect((await screen.findByRole('region', { name: /inputs/i })).textContent).not.toMatch(/budgets/);
  });

  it('shows the warnings a run finished with, and that a run stopped at its first failure', async () => {
    const stopped = fake('run_a', {}, { trials: [failedAt('1', 0)], page: page({ properties: [], header: header({ stopped_at_first_failure: true, completion_label: 'stopped at first failure' }) }) });
    mount('?a=run_a&b=run_b', { ...stopped, detail: { ...stopped.detail, warnings: ['the seed was never read'] } }, b);
    await waitFor(() => expect(text()).toContain('Run A: the seed was never read'));
    await waitFor(() => expect(text()).toMatch(/Run A stopped at its first failure/));
  });

  it('follows a change of address to another pair', async () => {
    mount('?a=run_a&b=run_b', a, b, fake('run_c', {}, { trials: [] }));
    await screen.findByRole('link', { name: 'run_b' });
    act(() => navigate('/compare?a=run_a&b=run_c'));
    await screen.findByRole('link', { name: 'run_c' });
    expect(screen.queryByRole('link', { name: 'run_b' })).toBeNull();
  });

  it('draws a long list of seeds a part at a time', async () => {
    const trials = Array.from({ length: 101 }, (_, i) => okAt(String(i), i));
    mount('?a=run_a&b=run_b', fake('run_a', {}, { trials }), fake('run_b', {}, { trials }));
    const more = await screen.findByRole('button', { name: /show more/i }, { timeout: 5000 });
    expect(rowsOf(/seeds/i)).toHaveLength(100);
    fireEvent.click(more);
    expect(rowsOf(/seeds/i)).toHaveLength(101);
    expect(screen.queryByRole('button', { name: /show more/i })).toBeNull();
  });

  it('shows text from the program under test as text', async () => {
    const hostile = failedAt('1', 0, { failing_count: 0, failing_idx: [], guest: { reason: '<img src=x onerror=alert(1)>\u202e', failing_ids: [] } });
    mount('?a=run_a&b=run_b', fake('run_a', {}, { trials: [hostile] }), fake('run_b', {}, { trials: [okAt('1', 0)] }));
    await screen.findByRole('table', { name: /seeds/i });
    expect(document.querySelector('img')).toBeNull();
    expect(text()).toContain('<img src=x');
    expect(text()).not.toContain('\u202e');
  });
});

describe('ComparePage, runs it cannot compare in full', () => {
  it('names the run that does not exist and asks for another', async () => {
    mount('?a=run_a&b=run_gone', fake('run_a'));
    expect((await screen.findByRole('alert')).textContent).toMatch(/Run B, run_gone, does not exist here/);
    expect((screen.getByLabelText('Run A') as HTMLInputElement).value).toBe('run_a');
  });

  it('does not compare the seeds or properties of two targets, and does not read them', async () => {
    const fetch = mount('?a=run_a&b=run_b', fake('run_a'), fake('run_b', { target: 'pubsub-buggy' }));
    await waitFor(() => expect(text()).toMatch(/runs of two targets/));
    expect(screen.queryByRole('table', { name: /seeds|properties/i })).toBeNull();
    expect(screen.getByRole('table', { name: /facts/i })).not.toBeNull();
    expect(urls(fetch).some((u) => u.includes('/trials') || u.includes('/properties'))).toBe(false);
  });

  it('waits for a run that is still going, then compares', async () => {
    const live = fake('run_b', { state: 'running', finished_at: null });
    const fetch = mount('?a=run_a&b=run_b', fake('run_a', {}, { trials: [okAt('1', 0)] }), live);
    await waitFor(() => expect(text()).toMatch(/Run B has not finished/));
    expect(urls(fetch).some((u) => u.includes('/trials'))).toBe(false);
    (live.detail.run as { state: string }).state = 'passed';
    (live as { trials?: readonly TrialRow[] }).trials = [okAt('1', 0)];
    await screen.findByRole('table', { name: /seeds/i }, { timeout: 5000 });
    expect(text()).not.toMatch(/has not finished/);
  }, 10_000);

  it('says which run has no stored trials, and does not call its seeds missing', async () => {
    mount('?a=run_a&b=run_b', fake('run_a', {}, { trials: [okAt('1', 0)] }), fake('run_b'));
    await waitFor(() => expect(text()).toMatch(/Run B has no stored trials/));
    expect(screen.queryByRole('table', { name: /seeds/i })).toBeNull();
    expect(text()).not.toMatch(/Only in run A/);
    // A count of no rows is not a count of no failures.
    expect(rowsOf(/facts/i)).toContainEqual(['Trials that failed', '0', 'not known']);
    expect(rowsOf(/facts/i)).toContainEqual(['Trials stored', '1', '0']);
  });

  it('says so when both addresses name one run', async () => {
    const fetch = mount('?a=run_a&b=run_a', fake('run_a'));
    expect(text()).toMatch(/same run/);
    expect(urls(fetch).some((u) => u.includes('/trials'))).toBe(false);
  });

  it('says so when reading the trials fails, and tries again when asked', async () => {
    const fetch = serve(fake('run_a', {}, { trials: [okAt('1', 0)] }), fake('run_b', {}, { trials: [okAt('1', 0)] }));
    let broken = true;
    vi.stubGlobal('fetch', vi.fn(async (u: string) => (broken && String(u).includes('run_a/trials') ? json({ error: 'internal error' }, 500) : fetch(u))));
    window.history.replaceState({}, '', '/compare?a=run_a&b=run_b');
    render(<ComparePage />);
    expect((await screen.findByRole('alert')).textContent).toContain('internal error');
    broken = false;
    fireEvent.click(screen.getByRole('button', { name: /retry/i }));
    await screen.findByRole('table', { name: /seeds/i });
  });
});

describe('ComparePage, choosing the runs', () => {
  it('offers the other runs of the same target when one run is given', async () => {
    mount('?a=run_a', fake('run_a'), fake('run_b'), fake('run_other', { target: 'pubsub-buggy' }));
    const link = await screen.findByRole('link', { name: /run_b/ });
    expect(link.getAttribute('href')).toBe('/compare?a=run_a&b=run_b');
    expect(within(screen.getByRole('table')).queryByRole('link', { name: /run_a/ })).toBeNull();
    expect(screen.getByRole('link', { name: 'run_a' }).getAttribute('href')).toBe('/runs/run_a');
    expect(screen.queryByRole('link', { name: /run_other/ })).toBeNull();
  });

  it('lists the newest runs of every target when nothing is chosen, each as the first of the two', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => json({ runs: [run('run_a'), run('run_other', { target: 'pubsub-buggy' })] })));
    window.history.replaceState({}, '', '/compare');
    render(<ComparePage />);
    expect((await screen.findByRole('link', { name: /pubsub-buggy/ })).getAttribute('href')).toBe('/compare?a=run_other');
    expect(screen.getByRole('link', { name: /run_a/ }).getAttribute('href')).toBe('/compare?a=run_a');
  });

  it('takes two ids typed in, and refuses text that is not an id beside the box', () => {
    mount('');
    fireEvent.change(screen.getByLabelText('Run A'), { target: { value: ' run_a ' } });
    fireEvent.change(screen.getByLabelText('Run B'), { target: { value: 'not an id' } });
    fireEvent.click(screen.getByRole('button', { name: 'Compare' }));
    expect(window.location.search).toBe('');
    const box = screen.getByLabelText('Run B');
    expect(box.getAttribute('aria-invalid')).toBe('true');
    expect(document.getElementById(box.getAttribute('aria-describedby') ?? '')?.textContent).toMatch(/run id/);
    fireEvent.change(box, { target: { value: 'run_b' } });
    fireEvent.click(screen.getByRole('button', { name: 'Compare' }));
    expect(window.location.search).toBe('?a=run_a&b=run_b');
  });

  it('ignores an address whose value is not a run id, and asks', () => {
    const fetch = mount('?a=../../x&b=run_b', fake('run_b'));
    expect((screen.getByLabelText('Run A') as HTMLInputElement).value).toBe('');
    expect(urls(fetch).some((u) => u.includes('..'))).toBe(false);
  });
});
