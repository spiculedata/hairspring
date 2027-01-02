// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import axe from 'axe-core';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { api, getToken, setToken } from '../api';
import { App } from '../App';
import { resetMeForTests } from '../meStore';
import { getSignIn, keepsNoSignIns, setSignIn, setTokenInMemory, signInLost, UNSTEADY_MS } from './credential';
import { lastSignOut, signIn, signOut } from './signIn';
import { resetSecondLookForTests } from './unauthorized';

const TOKEN = 'run-token-0123456789abcdef';
const KEY = 'a'.repeat(64);
const OTHER_KEY = 'b'.repeat(64);
const HOUR = 3_600_000;

interface Call {
  readonly method: string;
  readonly url: string;
  readonly headers: Record<string, string>;
  readonly init: RequestInit;
}

/**
 * A server with one token. The test sets how it answers a sign-in and a sign-out, and which page key is live; the cookie, which
 * a page cannot see, is taken to go with that key.
 */
class Server {
  live: string | undefined;
  next = KEY;
  calls: Call[] = [];
  signInAnswer: () => Response | Promise<Response> = () => {
    this.live = this.next;
    return this.json({ ...this.who, session: { page_key: this.next, ends_in_secs: 43_200, idle_secs: 14_400 } });
  };
  signOutAnswer: () => Response | Promise<Response> = () => {
    this.live = undefined;
    return this.json({ ended: true });
  };
  cookies = true;
  readonly who = { role: 'run', label: 'ci bot', open_mode: false, can: { read: true, run: true, admin: false }, roles: [] };

  json = (body: unknown, status = 200): Response => new Response(JSON.stringify(body), { status });

  fetch = async (url: string, init: RequestInit = {}): Promise<Response> => {
    const headers = (init.headers ?? {}) as Record<string, string>;
    const method = init.method ?? 'GET';
    this.calls.push({ method, url, headers, init });
    const bearer = headers.Authorization;
    if (url === '/api/session' && method === 'POST') return bearer === `Bearer ${TOKEN}` ? this.signInAnswer() : this.json({ error: 'no' }, 401);
    if (method === 'DELETE') return this.signOutAnswer();
    const session = this.cookies && this.live !== undefined && headers['X-Hairspring-UI'] === this.live;
    if (bearer === undefined ? !session : bearer !== `Bearer ${TOKEN}`) return this.json({ error: 'no' }, 401);
    if (url === '/api/me') return this.json({ ...this.who, ...(bearer === undefined && { session: { ends_in_secs: 43_200 } }) });
    return url === '/api/targets' ? this.json({ targets: [] }) : this.json({});
  };
}

let server: Server;
const signedIn = (pageKey = KEY, at = Date.now()) => ({ pageKey, at, endsAt: at + 12 * HOUR, idleMs: 4 * HOUR });
const prompt = () => screen.findByRole('heading', { level: 1, name: 'Sign in' });

/** What the browser does in this tab after another tab wrote to the shared storage. */
function otherTabStores(value: object | null): void {
  if (value === null) localStorage.removeItem('hairspring.sign-in');
  else localStorage.setItem('hairspring.sign-in', JSON.stringify(value));
  act(() => void window.dispatchEvent(new StorageEvent('storage', { key: 'hairspring.sign-in' })));
}

async function enter(token = TOKEN, onlyThisTab = false): Promise<void> {
  fireEvent.change(await screen.findByLabelText(/API token/), { target: { value: token } });
  if (onlyThisTab) fireEvent.click(screen.getByRole('checkbox', { name: /Only this tab/ }));
  fireEvent.click(screen.getByRole('button', { name: 'Continue' }));
}

beforeEach(() => {
  localStorage.clear();
  sessionStorage.clear();
  setToken(null);
  resetMeForTests();
  resetSecondLookForTests();
  server = new Server();
  vi.stubGlobal('fetch', vi.fn(server.fetch));
  window.history.pushState({}, '', '/targets');
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  setToken(null);
  localStorage.clear();
  resetMeForTests();
});

describe('signing in', () => {
  it('leaves the token nowhere, and a tab opened later is signed in without asking', async () => {
    const first = render(<App />);
    await enter();
    const account = await screen.findByRole('region', { name: 'Signed in' });
    expect(account.textContent).toMatch(/ci bot with the run role/);
    expect(account.textContent).toMatch(/Until \d\d:\d\d/);
    expect(JSON.stringify([{ ...localStorage }, { ...sessionStorage }])).not.toContain(TOKEN);
    expect(getToken()).toBeNull();
    expect((await axe.run(first.container, { rules: { 'color-contrast': { enabled: false } } })).violations).toEqual([]);

    cleanup();
    resetMeForTests();
    server.calls = [];
    render(<App />);
    await screen.findByRole('region', { name: 'Signed in' });
    expect(screen.queryByRole('heading', { name: 'Sign in' })).toBeNull();
    expect(server.calls.length).toBeGreaterThan(1);
    expect(server.calls.every((c) => c.headers['X-Hairspring-UI'] === KEY && c.headers.Authorization === undefined)).toBe(true);
  });

  it('sends the token once, in the header, and in the mode in which the browser says where it comes from', async () => {
    expect(await signIn(TOKEN, false)).toBe('signed-in');
    const withToken = server.calls.filter((c) => c.headers.Authorization !== undefined);
    expect(withToken.map((c) => [c.method, c.url])).toEqual([['POST', '/api/session']]);
    expect(withToken[0].init.mode).toBeUndefined();
    expect(withToken[0].init.body).toBeUndefined();
  });

  it('stores nothing before the server has accepted the new sign-in', async () => {
    const seen: (string | null)[] = [];
    vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
      seen.push(localStorage.getItem('hairspring.sign-in'));
      return server.fetch(url, init);
    });
    await signIn(TOKEN, false);
    expect(seen).toEqual([null, null]);
    expect(getSignIn()?.pageKey).toBe(KEY);
  });

  it('says so when the token is wrong, without sending what no token can hold', async () => {
    expect(await signIn('wrong-token-0123456789', false)).toBe('refused');
    server.calls = [];
    expect(await signIn('pasted “token”', false)).toBe('refused');
    expect(server.calls).toEqual([]);
    expect(getToken()).toBeNull();
  });
});

describe('where no sign-in can be kept', () => {
  const answers: [string, (s: Server) => void][] = [
    ['an older server or sign-ins switched off', (s) => (s.signInAnswer = () => s.json({ error: 'no', code: 'sign_in_off' }, 404))],
    ['a proxy that hides the host', (s) => (s.signInAnswer = () => s.json({ error: 'no', code: 'not_this_page' }, 403))],
    ['too many requests', (s) => (s.signInAnswer = () => s.json({ error: 'no' }, 429))],
    ['no random source', (s) => (s.signInAnswer = () => s.json({ error: 'no' }, 500))],
    ['no answer', (s) => (s.signInAnswer = () => Promise.reject(new TypeError('failed')))],
    ['an answer that cannot be read', (s) => (s.signInAnswer = () => new Response('<html>'))],
    ['cookies blocked', (s) => (s.cookies = false)],
  ];
  it.each(answers)('%s: the token stays in this tab, which says so', async (_name, arrange) => {
    arrange(server);
    render(<App />);
    await enter();
    const account = await screen.findByRole('region', { name: 'Signed in' });
    expect(account.textContent).toContain('A new tab asks for the token again');
    expect(sessionStorage.getItem('hairspring.token')).toBe(TOKEN);
    expect(getSignIn()).toBeUndefined();
  });

  it('works with both storages blocked, until the page is loaded again', async () => {
    const blocked = { getItem: () => { throw new Error('blocked'); }, setItem: () => { throw new Error('blocked'); }, removeItem: () => { throw new Error('blocked'); } };
    vi.stubGlobal('localStorage', blocked);
    vi.stubGlobal('sessionStorage', blocked);
    expect(await signIn(TOKEN, false)).toBe('tab');
    expect(getToken()).toBe(TOKEN);
    setToken(null);
    expect(getToken()).toBeNull();
  });

  it('keeps tokens in the tab for a while at an address that loses a sign-in at once, as several servers do', async () => {
    render(<App />);
    await enter();
    await screen.findByRole('region', { name: 'Signed in' });
    server.live = undefined;
    await act(() => api.targets().catch(() => undefined));
    await prompt();
    expect(keepsNoSignIns(Date.now())).toBe(true);
    expect(getSignIn()).toBeUndefined();
    server.calls = [];
    await enter();
    await screen.findByRole('region', { name: 'Signed in' });
    expect(server.calls.some((c) => c.url === '/api/session')).toBe(false);
    expect(getToken()).toBe(TOKEN);
  });

  it('asks for a token, and does not load again for ever, when one server knows the sign-in and another does not', async () => {
    vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => (url === '/api/targets' && !(init?.headers as Record<string, string>).Authorization ? server.json({}, 401) : server.fetch(url, init)));
    render(<App />);
    await enter();
    await waitFor(() => expect(keepsNoSignIns(Date.now())).toBe(true), { timeout: 4000 });
    expect((await prompt()).parentElement?.textContent).toContain('This server did not keep the last sign-in');
    await enter();
    await screen.findByText(/In this tab only/);
  });

  it('notes a later loss only when it is the second in twelve hours, and never one that time explains', () => {
    const now = Date.now();
    const lose = (age: number, at = now) => {
      const s = signedIn(KEY, at - age);
      setSignIn(s);
      signInLost(s, at);
      return keepsNoSignIns(at);
    };
    expect(lose(4 * HOUR)).toBe(false);
    expect(lose(HOUR)).toBe(false);
    expect(lose(HOUR, now + 13 * HOUR)).toBe(false);
    expect(lose(HOUR, now + 15 * HOUR)).toBe(true);
    expect(keepsNoSignIns(now + 15 * HOUR + UNSTEADY_MS)).toBe(false);
  });
});

describe('a tab with a token of its own', () => {
  it('only this tab: the token is in no storage, and no sign-in is made', async () => {
    render(<App />);
    await enter(TOKEN, true);
    await screen.findByRole('region', { name: 'Signed in' });
    expect(server.calls.some((c) => c.url === '/api/session')).toBe(false);
    expect(localStorage.length + sessionStorage.length).toBe(0);
  });

  it('sends its token alone and does not follow other tabs', async () => {
    setToken(TOKEN);
    localStorage.setItem('hairspring.sign-in', JSON.stringify(signedIn()));
    render(<App />);
    await screen.findByRole('region', { name: 'Signed in' });
    expect(server.calls.every((c) => c.headers['X-Hairspring-UI'] === undefined)).toBe(true);
    const before = server.calls.length;
    otherTabStores(null);
    expect(screen.queryByRole('heading', { name: 'Sign in' })).toBeNull();
    expect(server.calls.length).toBe(before);
  });

  it('signs out of itself and leaves the browser signed in', async () => {
    setSignIn(signedIn());
    setTokenInMemory(TOKEN);
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Sign out' }));
    await prompt();
    expect(document.body.textContent).toContain('Other tabs of this browser are still signed in.');
    expect(server.calls.some((c) => c.method === 'DELETE')).toBe(false);
    expect(getSignIn()?.pageKey).toBe(KEY);
  });
});

describe('signing out', () => {
  beforeEach(() => {
    server.live = KEY;
    setSignIn(signedIn());
  });

  it('ends the sign-in on the server and says so', async () => {
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Sign out' }));
    await prompt();
    await waitFor(() => expect(document.body.textContent).toContain('This browser is signed out.'));
    const [out] = server.calls.filter((c) => c.method === 'DELETE');
    expect([out.url, out.headers]).toEqual(['/api/session', { 'X-Hairspring-UI': KEY }]);
    expect(getSignIn()).toBeUndefined();
    expect(screen.queryByRole('region', { name: 'Signed in' })).toBeNull();
    expect(keepsNoSignIns(Date.now())).toBe(false);
  });

  it('everywhere is a request of its own', async () => {
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Sign out everywhere' }));
    await waitFor(() => expect(document.body.textContent).toContain('The token itself is still valid.'));
    expect(server.calls.filter((c) => c.method === 'DELETE').map((c) => c.url)).toEqual(['/api/session/all']);
  });

  it.each([
    ['refuses', () => new Response('{"error":"rate limit exceeded"}', { status: 429 })],
    ['does not answer', () => Promise.reject(new TypeError('failed'))],
  ])('when the server %s: this browser can no longer act, the page does not claim more, and it can ask again', async (_n, answer) => {
    const good = server.signOutAnswer;
    server.signOutAnswer = answer;
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Sign out' }));
    await waitFor(() => expect(document.body.textContent).toContain('The server has not confirmed it'));
    expect(document.body.textContent).not.toContain('This browser is signed out.');
    expect(getSignIn()).toBeUndefined();
    server.signOutAnswer = good;
    fireEvent.click(screen.getByRole('button', { name: 'Ask the server again' }));
    await waitFor(() => expect(document.body.textContent).toContain('This browser is signed out.'));
    expect(server.calls.filter((c) => c.method === 'DELETE').every((c) => c.headers['X-Hairspring-UI'] === KEY)).toBe(true);
  });

  it('does not let a late answer undo a sign-in made meanwhile', async () => {
    let answer: () => void = () => undefined;
    server.signOutAnswer = () => new Promise((r) => (answer = () => r(server.json({ ended: true }))));
    render(<App />);
    fireEvent.click(await screen.findByRole('button', { name: 'Sign out' }));
    await act(() => api.targets().catch(() => undefined));
    await prompt();
    server.calls = [];
    server.next = OTHER_KEY;
    await enter();
    await act(async () => undefined);
    expect(server.calls.some((c) => c.method === 'POST')).toBe(false);
    answer();
    await screen.findByRole('region', { name: 'Signed in' });
    expect(getSignIn()?.pageKey).toBe(OTHER_KEY);
    expect(screen.queryByRole('heading', { name: 'Sign in' })).toBeNull();
    expect(lastSignOut()).toBeUndefined();
  });

  it('takes only the server\'s own word that it keeps no sign-ins, not any page that is not found', async () => {
    server.signOutAnswer = () => new Response('<h1>Not found</h1>', { status: 404 });
    await signOut(true);
    expect(lastSignOut()).toMatchObject({ kind: 'unconfirmed', everywhere: true });
  });

  it('can sign in again where the browser cannot limit the time of a request', async () => {
    vi.spyOn(AbortSignal, 'timeout').mockImplementation(() => {
      throw new TypeError('not a function');
    });
    await signOut(false).catch(() => undefined);
    expect(lastSignOut()?.kind).toBe('unconfirmed');
    expect(await signIn(TOKEN, false)).toBe('tab');
    expect(getToken()).toBe(TOKEN);
  });

  it('a server that keeps no sign-ins any more has none of this browser either', async () => {
    server.signOutAnswer = () => server.json({ error: 'no', code: 'sign_in_off' }, 404);
    await signOut(false);
    expect(lastSignOut()).toEqual({ kind: 'this' });
  });

  it('removes the page key before the server has answered', async () => {
    server.signOutAnswer = () => new Promise(() => undefined);
    void signOut(false);
    expect(getSignIn()).toBeUndefined();
  });
});

describe('several tabs', () => {
  beforeEach(() => {
    server.live = KEY;
    setSignIn(signedIn());
  });

  it('goes to the sign-in page when another tab signs out, and leaves it when another tab signs in', async () => {
    render(<App />);
    await screen.findByRole('region', { name: 'Signed in' });
    otherTabStores(null);
    await prompt();
    server.live = OTHER_KEY;
    otherTabStores(signedIn(OTHER_KEY));
    await screen.findByRole('region', { name: 'Signed in' });
    expect(screen.queryByRole('heading', { name: 'Sign in' })).toBeNull();
  });

  it('asks who it is again when another tab signs in as somebody else', async () => {
    render(<App />);
    await screen.findByText('ci bot');
    server.who.label = 'somebody else';
    server.live = OTHER_KEY;
    otherTabStores(signedIn(OTHER_KEY));
    await screen.findByText('somebody else');
  });

  it('does not ask for a token because of a request that was under way while another tab signed in', async () => {
    render(<App />);
    await screen.findByRole('region', { name: 'Signed in' });
    let answer: (r: Response) => void = () => undefined;
    vi.stubGlobal('fetch', (url: string, init?: RequestInit) => (url === '/api/slow' ? new Promise<Response>((r) => (answer = r)) : server.fetch(url, init)));
    const { request } = await import('../api');
    const late = request('/api/slow').catch(() => undefined);
    server.live = OTHER_KEY;
    localStorage.setItem('hairspring.sign-in', JSON.stringify(signedIn(OTHER_KEY)));
    await act(async () => {
      answer(new Response('{}', { status: 401 }));
      await late;
    });
    await screen.findByRole('region', { name: 'Signed in' });
    expect(screen.queryByRole('heading', { name: 'Sign in' })).toBeNull();
  });

  it('looks a second time before it asks: the other tab may not have stored its key yet', async () => {
    render(<App />);
    await screen.findByRole('region', { name: 'Signed in' });
    server.live = OTHER_KEY;
    await act(() => api.targets().catch(() => undefined));
    expect(screen.queryByRole('heading', { name: 'Sign in' })).toBeNull();
    localStorage.setItem('hairspring.sign-in', JSON.stringify(signedIn(OTHER_KEY)));
    server.calls = [];
    await waitFor(() => expect(server.calls.some((c) => c.url === '/api/targets' && c.headers['X-Hairspring-UI'] === OTHER_KEY)).toBe(true), { timeout: 2000 });
    expect(screen.queryByRole('heading', { name: 'Sign in' })).toBeNull();
    expect(keepsNoSignIns(Date.now())).toBe(false);
  });
});

describe('a slow or silent server', () => {
  it('a sign-in that took long takes back the note that another tab made of it', () => {
    setSignIn(signedIn());
    const begun = Date.now();
    signInLost(signedIn(), Date.now());
    expect(keepsNoSignIns(Date.now())).toBe(true);
    setSignIn(signedIn(OTHER_KEY, begun));
    expect(keepsNoSignIns(Date.now())).toBe(false);
  });

  it('a second look has an end', async () => {
    server.live = OTHER_KEY;
    setSignIn(signedIn());
    const signals: unknown[] = [];
    vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
      signals.push(url === '/api/me' ? init?.signal : undefined);
      return server.fetch(url, init);
    });
    await api.targets().catch(() => undefined);
    await waitFor(() => expect(signals.some((s) => s instanceof AbortSignal)).toBe(true), { timeout: 2000 });
  });
});

describe('a server without tokens', () => {
  it('shows nobody as signed in and no way to sign out', async () => {
    vi.stubGlobal('fetch', async (url: string) => server.json(url === '/api/me' ? { ...server.who, open_mode: true } : { targets: [] }));
    render(<App />);
    await screen.findByRole('navigation', { name: 'Main' });
    await act(async () => undefined);
    expect(screen.queryByRole('button', { name: /Sign out/ })).toBeNull();
  });
});
