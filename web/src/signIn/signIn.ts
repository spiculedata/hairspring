import { askToSignIn, dropSignIn, getSignIn, getToken, keepsNoSignIns, onAdmitted, pageKeyHeader, setSignIn, setToken, setTokenInMemory } from './credential';

const SESSION_URL = '/api/session';
const EVERYWHERE_URL = '/api/session/all';
const TIMEOUT_MS = 10_000;

/** `refused`: the server does not accept the token. `tab`: this tab has it, and its next requests show whether it is right. */
export type SignInResult = 'signed-in' | 'tab' | 'refused';

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const isCount = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v) && v > 0;

/** `fetch` as it is by default: in its other modes the browser may not say where the request comes from, and the server then refuses it. */
const ask = async (url: string, method: string, headers: Record<string, string>): Promise<Response> =>
  fetch(url, { method, headers, signal: AbortSignal.timeout(TIMEOUT_MS) });

async function sessionIn(res: Response): Promise<Record<string, unknown> | undefined> {
  if (!res.ok) return undefined;
  const body: unknown = await res.json();
  return isObject(body) && isObject(body.session) ? body.session : undefined;
}

/** Makes a sign-in and stores it once the server has been seen to accept it. */
async function makeSignIn(token: string): Promise<'signed-in' | 'refused' | 'none'> {
  const before = getSignIn();
  const at = Date.now();
  const made = await ask(SESSION_URL, 'POST', { Authorization: `Bearer ${token}`, ...(before && pageKeyHeader(before.pageKey)) });
  if (made.status === 401) return 'refused';
  const session = await sessionIn(made);
  const pageKey = session?.page_key;
  if (session === undefined || typeof pageKey !== 'string' || !isCount(session.ends_in_secs) || !isCount(session.idle_secs)) return 'none';
  const seen = await sessionIn(await ask('/api/me', 'GET', pageKeyHeader(pageKey)));
  if (seen === undefined) return 'none';
  return setSignIn({ pageKey, at, endsAt: at + session.ends_in_secs * 1000, idleMs: session.idle_secs * 1000 }) ? 'signed-in' : 'none';
}

/**
 * Signs in with a token. Where no sign-in can be kept (a server without them, a proxy or a browser in the way) the token
 * stays in the tab, so that whoever has a valid token can always work.
 */
export async function signIn(token: string, onlyThisTab: boolean): Promise<SignInResult> {
  // No header can carry anything else, and no token holds anything else.
  if (!/^[\x21-\x7e]+$/.test(token)) return 'refused';
  note(undefined);
  if (onlyThisTab) {
    setTokenInMemory(token);
    return 'tab';
  }
  // Its late answer would clear the cookie of the new sign-in, and what it says is over too.
  await signingOut;
  note(undefined);
  if (!keepsNoSignIns(Date.now())) {
    const made = await makeSignIn(token).catch(() => 'none' as const);
    if (made !== 'none') return made;
  }
  setToken(token);
  return 'tab';
}

/** What came of the last signing out, for the page that asks to sign in. */
export type SignOutResult =
  | { readonly kind: 'this' | 'everywhere' | 'tab' }
  /** This browser can no longer act, and the server has not said that it knows. */
  | { readonly kind: 'unconfirmed'; readonly everywhere: boolean; readonly pageKey: string };

let signOutResult: SignOutResult | undefined;
const noteListeners = new Set<() => void>();
export const lastSignOut = (): SignOutResult | undefined => signOutResult;

/** The sign-in page can be up before the server has answered, so it is told when there is something to say. */
export function onSignOutNote(fn: () => void): () => void {
  noteListeners.add(fn);
  return () => noteListeners.delete(fn);
}

function note(result: SignOutResult | undefined): void {
  signOutResult = result;
  noteListeners.forEach((fn) => fn());
}

// Signed in again from another tab: what was said about signing out is over.
onAdmitted(() => note(undefined));

let signingOut: Promise<unknown> | undefined;

function endOnServer(pageKey: string, everywhere: boolean): Promise<SignOutResult> {
  const ending = askToEnd(pageKey, everywhere);
  signingOut = ending;
  return ending;
}

/** The server has been started again and keeps no sign-ins at all. Another 404, such as a proxy's, says nothing. */
async function keepsNone(res: Response): Promise<boolean> {
  if (res.status !== 404) return false;
  const body: unknown = await res.json().catch(() => undefined);
  return isObject(body) && body.code === 'sign_in_off';
}

async function askToEnd(pageKey: string, everywhere: boolean): Promise<SignOutResult> {
  const answered = await ask(everywhere ? EVERYWHERE_URL : SESSION_URL, 'DELETE', pageKeyHeader(pageKey)).then(
    (res) => res.ok || keepsNone(res),
    () => false,
  );
  return answered ? { kind: everywhere ? 'everywhere' : 'this' } : { kind: 'unconfirmed', everywhere, pageKey };
}

/**
 * Signs out. The page key goes at once: without it the cookie, which a page cannot remove, is worth nothing, whatever the
 * server answers. A tab with its own token only forgets that one; other tabs stay as they are.
 */
export async function signOut(everywhere: boolean): Promise<void> {
  const signIn = getSignIn();
  const ownToken = getToken() !== null;
  if (ownToken || signIn === undefined) {
    setToken(null);
    note({ kind: 'tab' });
  } else {
    dropSignIn(signIn.pageKey);
    const result = await endOnServer(signIn.pageKey, everywhere);
    if (getSignIn() === undefined && getToken() === null) note(result);
  }
  // Somebody can have signed in again while the server took its time.
  if (getToken() === null && (getSignIn() === undefined || ownToken)) askToSignIn();
}

/** Asks the server once more to end what it has not confirmed. */
export async function signOutAgain(): Promise<void> {
  if (signOutResult?.kind !== 'unconfirmed') return;
  note(await endOnServer(signOutResult.pageKey, signOutResult.everywhere));
}
