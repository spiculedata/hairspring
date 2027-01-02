// @vitest-environment happy-dom
import { cleanup, render, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { setToken } from '../api';
import type { Me } from '../me';
import { resetMeForTests } from '../meStore';
import { StartPage } from './StartPage';

const me = (role: Me['role'], open = false): Me => ({
  role,
  open_mode: open,
  can: { read: true, run: role !== 'read', admin: role === 'admin' },
  roles: ['read', 'run', 'admin'],
});
const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status });
const target = { name: 'pubsub-buggy', kind: 'sim', description: 'd', budget: { max_steps: 10, max_trials: 5, wall_secs: 6 } };

function serve(meReply: () => Response) {
  const fetchMock = vi.fn(async (url: string) => {
    if (url === '/api/me') return meReply();
    if (url === '/api/targets') return json({ targets: [target, second] });
    if (url.startsWith('/api/runs')) return json({ runs: [] });
    return json({ error: 'not found' }, 404);
  });
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}
const second = { ...target, name: 'lock-lease' };
const button = (c: HTMLElement) => c.querySelector('button[type="submit"]') as HTMLButtonElement;
const note = (c: HTMLElement) => c.querySelector('.start-access-note');

describe("Start page: the form follows the caller's role", () => {
  beforeEach(() => {
    resetMeForTests();
    setToken(null);
  });
  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    resetMeForTests();
  });

  it('offers the time limit this server gives', async () => {
    serve(() => json({ ...me('run'), run: { max_wall_secs: 7200 } }));
    const { container } = render(<StartPage />);
    await waitFor(() => expect(container.textContent).toContain('Time limit in seconds (1 to 7,200)'));
  });

  it('disables Start run for a read caller and explains why in one line', async () => {
    serve(() => json(me('read')));
    const { container } = render(<StartPage />);
    await waitFor(() =>
      expect(note(container)?.textContent).toBe('Your role (read) cannot start runs or sweeps. Ask an administrator for the run role.'),
    );
    expect(button(container).disabled).toBe(true);
    expect(button(container).getAttribute('aria-describedby')).toBe(note(container)?.id);
  });

  it.each([
    ['run', me('run')],
    ['admin', me('admin')],
    ['open mode', me('admin', true)],
  ])('lets a %s caller start a run, with no note', async (_name, who) => {
    const fetchMock = serve(() => json(who));
    const { container } = render(<StartPage />);
    await waitFor(() => expect(fetchMock.mock.calls.some(([u]) => u === '/api/me')).toBe(true));
    await waitFor(() => expect(button(container).disabled).toBe(false));
    expect(note(container)).toBeNull();
  });

  it('leaves the button to the server when /api/me is not available (an older server)', async () => {
    serve(() => json({ error: 'not found' }, 404));
    const { container } = render(<StartPage />);
    await waitFor(() => expect(button(container).disabled).toBe(false));
    expect(note(container)).toBeNull();
  });

  it('asks /api/me once for the page', async () => {
    const fetchMock = serve(() => json(me('run')));
    const { container } = render(<StartPage />);
    await waitFor(() => expect(button(container).disabled).toBe(false));
    expect(fetchMock.mock.calls.filter(([u]) => u === '/api/me')).toHaveLength(1);
  });

  it('says where it is and leads back to Runs', async () => {
    serve(() => json(me('run')));
    const { container } = render(<StartPage />);
    const trail = container.querySelector('nav[aria-label="Breadcrumb"]');
    expect(trail?.querySelector('a')?.getAttribute('href')).toBe('/runs');
    expect(trail?.querySelector('[aria-current="page"]')?.textContent).toBe('Start a run');
  });

  it.each([
    ['?target=lock-lease', 'lock-lease'],
    ['?target=no-such-target', 'pubsub-buggy'],
    ['', 'pubsub-buggy'],
  ])('opens with the target the address names, if the server lists it (%s)', async (search, chosen) => {
    window.history.replaceState({}, '', `/start${search}`);
    serve(() => json(me('run')));
    const { container } = render(<StartPage />);
    await waitFor(() => expect(container.querySelector('select')?.value).toBe(chosen));
    window.history.replaceState({}, '', '/');
  });

  it('says there is nothing to start when the server lists no targets', async () => {
    vi.stubGlobal('fetch', vi.fn(async (url: string) => (url === '/api/targets' ? json({ targets: [] }) : json({}, 404))));
    const { container } = render(<StartPage />);
    await waitFor(() => expect(container.textContent).toContain('This server lists no targets'));
    expect(container.querySelector('form')).toBeNull();
  });
});
