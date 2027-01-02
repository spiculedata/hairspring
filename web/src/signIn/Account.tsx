import { useState } from 'react';
import { timeOfDay } from '../format';
import { useMe } from '../meStore';
import { getSignIn, getToken } from './credential';
import { signOut } from './signIn';
import './signIn.css';

/** Who is signed in, until when, and the way out. A server without tokens has nobody to sign in, and shows nothing. */
export function Account() {
  const state = useMe();
  const [leaving, setLeaving] = useState(false);
  const ownToken = getToken() !== null;
  const signIn = getSignIn();
  const me = state.status === 'ready' ? state.me : undefined;
  if (me?.open_mode || (!ownToken && signIn === undefined)) return null;
  const leave = (everywhere: boolean) => {
    setLeaving(true);
    void signOut(everywhere).finally(() => setLeaving(false));
  };
  return (
    <div className="account" role="region" aria-label="Signed in">
      {me && (
        <p>
          {me.label !== undefined && <strong>{me.label}</strong>} {me.label === undefined ? 'Signed in with the' : 'with the'} {me.role} role
        </p>
      )}
      <p className="muted">{ownToken || signIn === undefined ? 'In this tab only. A new tab asks for the token again.' : `Until ${timeOfDay(signIn.endsAt)}, or sooner when not used.`}</p>
      <button type="button" className="secondary" disabled={leaving} onClick={() => leave(false)}>
        Sign out
      </button>
      {!ownToken && (
        <details>
          <summary>Other browsers</summary>
          <p>Ends every browser signed in with this token, this one too. It does not cancel the token.</p>
          <button type="button" className="secondary" disabled={leaving} onClick={() => leave(true)}>
            Sign out everywhere
          </button>
        </details>
      )}
    </div>
  );
}
