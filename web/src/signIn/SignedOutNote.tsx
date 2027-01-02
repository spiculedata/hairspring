import { useState, useSyncExternalStore } from 'react';
import { getSignIn } from './credential';
import { lastSignOut, onSignOutNote, signOutAgain, type SignOutResult } from './signIn';

const TEXT: Readonly<Record<Exclude<SignOutResult['kind'], 'unconfirmed'>, string>> = {
  this: 'This browser is signed out.',
  everywhere: 'Every browser signed in with this token is signed out. The token itself is still valid.',
  tab: 'This tab is signed out.',
};

/** On the sign-in page after signing out: what came of it, and another try when the server has not confirmed it. */
export function SignedOutNote() {
  const result = useSyncExternalStore(onSignOutNote, lastSignOut, lastSignOut);
  const [asking, setAsking] = useState(false);
  if (result === undefined) return null;
  if (result.kind !== 'unconfirmed') {
    const others = result.kind === 'tab' && getSignIn() !== undefined;
    return <p role="status">{others ? 'This tab is signed out. Other tabs of this browser are still signed in.' : TEXT[result.kind]}</p>;
  }
  const again = () => {
    setAsking(true);
    void signOutAgain().finally(() => setAsking(false));
  };
  return (
    <div role="alert">
      <p>
        Signed out of this browser. The server has not confirmed it{result.everywhere ? ', so other browsers may still be signed in' : ''}.
      </p>
      <button type="button" className="secondary" disabled={asking} onClick={again}>
        Ask the server again
      </button>
    </div>
  );
}
