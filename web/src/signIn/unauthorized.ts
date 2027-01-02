import { askToSignIn, getSignIn, getToken, loadAgain, pageKeyHeader, signInLost, UI_HEADER, type SignIn } from './credential';

/** Another tab that is signing in has replaced the cookie a moment before it stores the page key. */
export const SECOND_LOOK_MS = 500;
const LOOK_TIMEOUT_MS = 10_000;
/** A sign-in refused again this soon after the server accepted it is not kept by every server that answers here. */
const TRUSTED_MS = 30_000;

/** What a request was sent with, and when. */
export interface Sent {
  readonly headers: Readonly<Record<string, string>>;
  readonly at: number;
}

let accepted: { readonly pageKey: string; readonly at: number } | undefined;

let looking: Promise<void> | undefined;

async function secondLook(pageKey: string): Promise<void> {
  await new Promise((done) => setTimeout(done, SECOND_LOOK_MS));
  const now = getSignIn();
  if (now === undefined) return askToSignIn();
  if (now.pageKey !== pageKey) return loadAgain();
  let status: number | undefined;
  try {
    status = (await fetch('/api/me', { headers: pageKeyHeader(pageKey), signal: AbortSignal.timeout(LOOK_TIMEOUT_MS) })).status;
  } catch {
    // No answer says nothing about the sign-in; the page loads again and reports the connection itself.
  }
  if (status !== 401) {
    accepted = { pageKey, at: Date.now() };
    return loadAgain();
  }
  lost(now);
}

function lost(signIn: SignIn): void {
  signInLost(signIn, Date.now());
  askToSignIn();
}

/**
 * The server answered 401 to this request. Somebody has to sign in, unless the request was
 * only behind the times: another tab has signed in since it was sent, or is about to have done so.
 */
export function refused(sent: Sent): void {
  const key = sent.headers[UI_HEADER];
  const signIn = getToken() === null ? getSignIn() : undefined;
  if (key === undefined || signIn === undefined) {
    askToSignIn();
  } else if (key !== signIn.pageKey) {
    loadAgain();
  } else if (accepted?.pageKey === key && sent.at >= accepted.at && Date.now() - accepted.at < TRUSTED_MS) {
    // Loading again would only go round: one server knows the sign-in and another does not.
    lost(signIn);
  } else {
    looking ??= secondLook(key).finally(() => {
      looking = undefined;
    });
  }
}

/** Test helper: forgets which sign-in was accepted, and any look still under way. */
export function resetSecondLookForTests(): void {
  accepted = undefined;
  looking = undefined;
}
