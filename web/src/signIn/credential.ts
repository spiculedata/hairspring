/**
 * What this tab shows the server to say who is using it. One of two:
 *
 * - a sign-in, shared by all tabs of the browser. Half of it is a cookie that no script can read; the other half, the page
 *   key kept here, is worth nothing without that cookie. The server ends it.
 * - a token of the tab's own, when the reader asked for that or when the server keeps no sign-ins. It is sent alone, and what
 *   other tabs do does not change it.
 */
const TOKEN_KEY = 'hairspring.token';
const SIGN_IN_KEY = 'hairspring.sign-in';
const LOST_KEY = 'hairspring.sign-in-lost';
export const UI_HEADER = 'X-Hairspring-UI';

/** A sign-in refused sooner than this after it was made was not ended by time: another server answered, or this one was started again. */
const SETTLED_MS = 10 * 60_000;
/** How long tokens stay in the tab at an address that does not keep sign-ins, and how close two early losses must be to show that. */
export const UNSTEADY_MS = 12 * 3_600_000;

export interface SignIn {
  readonly pageKey: string;
  readonly at: number;
  readonly endsAt: number;
  readonly idleMs: number;
}

type Listener = () => void;
const isObject = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const isTime = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v) && v >= 0;
const isPageKey = (v: unknown): v is string => typeof v === 'string' && /^[0-9a-f]{64}$/.test(v);

/** Storage can be blocked; reading it is then as if it were empty. */
function read(storage: () => Storage, key: string): string | null {
  try {
    return storage().getItem(key);
  } catch {
    return null;
  }
}

/** Whether the value was kept. */
function write(storage: () => Storage, key: string, value: string | null): boolean {
  try {
    if (value === null) storage().removeItem(key);
    else storage().setItem(key, value);
    return true;
  } catch {
    return false;
  }
}

const shared = (): Storage => localStorage;
const ofTab = (): Storage => sessionStorage;

function readJson(key: string): Record<string, unknown> {
  try {
    const v: unknown = JSON.parse(read(shared, key) ?? 'null');
    return isObject(v) ? v : {};
  } catch {
    return {};
  }
}

/** A token that is never written anywhere: it is gone with the page. */
let memoryToken: string | null = null;

/** This tab's own token. */
export const getToken = (): string | null => memoryToken ?? read(ofTab, TOKEN_KEY);

/** The browser's sign-in, as far as a page can know it. */
export function getSignIn(): SignIn | undefined {
  const { pageKey, at, endsAt, idleMs } = readJson(SIGN_IN_KEY);
  return isPageKey(pageKey) && isTime(at) && isTime(endsAt) && isTime(idleMs) ? { pageKey, at, endsAt, idleMs } : undefined;
}

export const pageKeyHeader = (pageKey: string): Record<string, string> => ({ [UI_HEADER]: pageKey });

/** The headers that say who is asking. A tab with a token sends that alone. */
export function credentialHeaders(): Record<string, string> {
  const token = getToken();
  if (token) return { Authorization: `Bearer ${token}` };
  const signIn = getSignIn();
  return signIn ? pageKeyHeader(signIn.pageKey) : {};
}

let version = 0;
const changeListeners = new Set<Listener>();
const unauthorizedListeners = new Set<Listener>();
const admittedListeners = new Set<Listener>();

function listen(set: Set<Listener>, fn: Listener): () => void {
  set.add(fn);
  return () => set.delete(fn);
}

/** Counts the changes so far. A loader that stopped on a 401 depends on it to load again once somebody has signed in. */
export const getTokenVersion = (): number => version;
/** Called whenever the token or the sign-in is set or cleared. Returns the unsubscribe function. */
export const onTokenChange = (fn: Listener): (() => void) => listen(changeListeners, fn);
/** Called when somebody has to sign in. */
export const onUnauthorized = (fn: Listener): (() => void) => listen(unauthorizedListeners, fn);
/** Called when another tab, or a second look, found the browser signed in, so that the page loads again. */
export const onAdmitted = (fn: Listener): (() => void) => listen(admittedListeners, fn);

const tell = (set: ReadonlySet<Listener>): void => set.forEach((fn) => fn());

function changed(): void {
  version += 1;
  tell(changeListeners);
}

export const askToSignIn = (): void => tell(unauthorizedListeners);

export function loadAgain(): void {
  changed();
  tell(admittedListeners);
}

/** Keeps a token for this tab, across a reload. */
export function setToken(token: string | null): void {
  const kept = write(ofTab, TOKEN_KEY, token || null);
  memoryToken = kept ? null : token || null;
  changed();
}

/** Keeps a token for this page only: not across a reload, and not for whoever opens the closed tab again. */
export function setTokenInMemory(token: string): void {
  write(ofTab, TOKEN_KEY, null);
  memoryToken = token;
  changed();
}

/** Keeps the browser's new sign-in and gives up this tab's token. `false`, and nothing is changed, when it cannot be kept. */
export function setSignIn(signIn: SignIn): boolean {
  if (!write(shared, SIGN_IN_KEY, JSON.stringify(signIn))) return false;
  // Another tab can have seen the old one go while this one was being made, and taken that for a loss.
  const lostAt = readJson(LOST_KEY).lostAt;
  if (isTime(lostAt) && lostAt >= signIn.at) write(shared, LOST_KEY, null);
  write(ofTab, TOKEN_KEY, null);
  memoryToken = null;
  changed();
  return true;
}

/** Forgets the browser's sign-in, if it is still this one. */
export function dropSignIn(pageKey: string): boolean {
  if (getSignIn()?.pageKey !== pageKey) return false;
  write(shared, SIGN_IN_KEY, null);
  return true;
}

/** The server no longer knows the sign-in, and this browser did not sign out. Notes it when time cannot be the reason. */
export function signInLost(lost: SignIn, now: number): void {
  if (!dropSignIn(lost.pageKey)) return;
  const age = now - lost.at;
  if (age >= lost.idleMs || now >= lost.endsAt) return;
  const last = readJson(LOST_KEY).lostAt;
  const again = isTime(last) && now - last < UNSTEADY_MS;
  write(shared, LOST_KEY, JSON.stringify(age < SETTLED_MS || again ? { lostAt: now, tabUntil: now + UNSTEADY_MS } : { lostAt: now }));
}

/** Whether this address was seen not to keep sign-ins, as when several servers answer there in turn. */
export function keepsNoSignIns(now: number): boolean {
  const until = readJson(LOST_KEY).tabUntil;
  return isTime(until) && now < until;
}

/** Another tab signed in or out. A tab with a token of its own is not concerned. */
function onStorage(e: StorageEvent): void {
  // A null key is the whole storage being cleared.
  if ((e.key !== SIGN_IN_KEY && e.key !== null) || getToken() !== null) return;
  if (getSignIn() !== undefined) {
    loadAgain();
  } else {
    askToSignIn();
    changed();
  }
}

if (typeof window !== 'undefined') window.addEventListener('storage', onStorage);
