// @vitest-environment happy-dom
import axe from 'axe-core';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Me } from '../me';
import { resetMeForTests } from '../meStore';
import { TrustControl } from './TrustControl';
import { WorkersPage } from './WorkersPage';

const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status });
const NOW = Date.now();

function serve(role: Me['role'], answer: () => Response = () => json({ ok: true })) {
  let trusted = false;
  const posts: [string, unknown][] = [];
  vi.stubGlobal('fetch', vi.fn(async (url: string, init?: RequestInit) => {
    if (url === '/api/me') return json({ role, open_mode: false, can: { read: true, run: role !== 'read', admin: role === 'admin' }, roles: ['read', 'run', 'admin'] });
    if (url === '/api/webhook') return json({ on: false });
    if (url === '/api/workers') {
      const id = role === 'read' ? {} : { id: 'wrk_1' };
      return json({ workers: [{ ...id, name: 'remote-1', registered_at: NOW, last_seen: NOW, state: 'idle', trusted, capabilities: {}, current_jobs: [], leased_jobs: 0 }] });
    }
    const body = JSON.parse(String(init?.body));
    posts.push([url, body]);
    const res = answer();
    if (res.ok) trusted = body.trusted;
    return res;
  }));
  return posts;
}
const button = (name: string) => screen.findByRole<HTMLButtonElement>('button', { name });

describe('the question', () => {
  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
  });
  it('stays as it was asked when somebody else changes the trust meanwhile', async () => {
    const sent: unknown[] = [];
    vi.stubGlobal('fetch', vi.fn(async (_: string, init?: RequestInit) => {
      sent.push(JSON.parse(String(init?.body)));
      return json({ ok: true });
    }));
    const worker = { id: 'wrk_1', name: 'remote-1', registered_at: NOW, last_seen: NOW, trusted: false };
    const { rerender } = render(<TrustControl worker={worker} onChanged={() => undefined} />);
    fireEvent.click(await button('Trust remote-1'));
    rerender(<TrustControl worker={{ ...worker, trusted: true }} onChanged={() => undefined} />);
    fireEvent.click(await button('Trust this worker'));
    await waitFor(() => expect(sent).toEqual([{ trusted: true }]));
    await button('Stop trusting remote-1');
  });
});

describe('trusting a worker', () => {
  beforeEach(resetMeForTests);
  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
    resetMeForTests();
  });

  it('asks first, says what it changes, and then shows what the server stored', async () => {
    const posts = serve('admin');
    const shown = vi.spyOn(Element.prototype, 'scrollIntoView').mockImplementation(() => undefined);
    const { container } = render(<WorkersPage />);
    fireEvent.click(await button('Trust remote-1'));
    const question = screen.getByRole('group', { name: 'Trust remote-1?' });
    expect(document.activeElement).toBe(question);
    expect(shown, 'the table scrolls sideways on a phone').toHaveBeenCalledWith({ block: 'nearest', inline: 'nearest' });
    expect(question.textContent).toContain('What it reports from now on can back a claim');
    expect(question.textContent).toContain('What it has already reported stays unverified');
    expect(question.textContent).toContain('the server cannot check what it reports');
    expect(posts).toEqual([]);
    const { violations } = await axe.run(container, { rules: { 'color-contrast': { enabled: false }, region: { enabled: false } } });
    expect(violations.map((v) => v.id)).toEqual([]);
    fireEvent.click(await button('Trust this worker'));
    const stop = await button('Stop trusting remote-1');
    expect(posts).toEqual([['/api/workers/wrk_1/trust', { trusted: true }]]);
    expect(document.activeElement).toBe(stop);
    expect(screen.getByText('Trusted')).toBeTruthy();
    fireEvent.click(stop);
    expect(screen.getByRole('group').textContent).toContain('What it reported while it was trusted stays as it is');
    expect(screen.getByRole('group').textContent).toContain('one of the server’s own workers is trusted again when the server starts');
    fireEvent.click(await button('Stop trusting this worker'));
    await button('Trust remote-1');
    expect(posts[1]).toEqual(['/api/workers/wrk_1/trust', { trusted: false }]);
  });

  it('changes nothing on Not now, and on Escape, and gives the keyboard back', async () => {
    const posts = serve('admin');
    render(<WorkersPage />);
    fireEvent.click(await button('Trust remote-1'));
    fireEvent.click(await button('Not now'));
    expect(document.activeElement).toBe(await button('Trust remote-1'));
    fireEvent.click(await button('Trust remote-1'));
    fireEvent.keyDown(screen.getByRole('group'), { key: 'Escape' });
    expect(document.activeElement).toBe(await button('Trust remote-1'));
    expect(posts).toEqual([]);
  });

  it('shows why the server refused and leaves the label as it was', async () => {
    serve('admin', () => json({ error: 'not found' }, 404));
    render(<WorkersPage />);
    fireEvent.click(await button('Trust remote-1'));
    fireEvent.click(await button('Trust this worker'));
    expect((await screen.findByRole('alert')).textContent).toBe('The trust of remote-1 was not changed: not found');
    expect(screen.getByText('Untrusted')).toBeTruthy();
  });

  it.each(['read', 'run'] as const)('offers a %s caller nothing, and says who can', async (role) => {
    serve(role);
    render(<WorkersPage />);
    await screen.findByText('Untrusted');
    await waitFor(() => expect(document.body.textContent).toContain(`An administrator can change it on this page. Your role is ${role}.`));
    expect(screen.queryByRole('button', { name: /trust/i })).toBeNull();
  });
});
