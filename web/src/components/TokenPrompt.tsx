import { useState } from 'react';
import { keepsNoSignIns } from '../signIn/credential';
import { signIn } from '../signIn/signIn';
import { SignedOutNote } from '../signIn/SignedOutNote';
import '../signIn/signIn.css';

const ONLY_THIS_TAB = 'The token is kept nowhere: closing or reloading this tab forgets it.';
const STAYS_SIGNED_IN =
  'This browser stays signed in, in new tabs too, until you sign out or the time the server sets is over. If the server keeps no sign-ins, the token is kept for this browser tab only.';
const IN_THE_TAB = 'This server did not keep the last sign-in, so the token is kept for this browser tab only. A new tab asks for it again.';

/** A character that a browser cannot put into the header of a request, so the token would never reach the server. */
const UNSENDABLE = /[^\x20-\x7e]/;

/** Asks for a token. `refused` says that this tab sent one and the server did not take it. */
export function TokenPrompt({ refused: refusedBefore, onDone }: { refused: boolean; onDone: () => void }) {
  const [value, setValue] = useState('');
  const [onlyThisTab, setOnlyThisTab] = useState(false);
  const [refused, setRefused] = useState(refusedBefore);
  const [isUnsendable, setUnsendable] = useState(false);
  const isRefused = refused || isUnsendable;
  const [busy, setBusy] = useState(false);
  const submit = async () => {
    const token = value.trim();
    setRefused(false);
    setUnsendable(UNSENDABLE.test(token));
    if (UNSENDABLE.test(token)) return;
    setBusy(true);
    const result = await signIn(token, onlyThisTab);
    setBusy(false);
    if (result === 'refused') setRefused(true);
    else onDone();
  };
  return (
    <form
      className="card narrow"
      onSubmit={(e) => {
        e.preventDefault();
        void submit();
      }}
    >
      <h1>Sign in</h1>
      <SignedOutNote />
      <p>This server asks for an API token: a long password that also says what you may do here. You get one from whoever runs this server.</p>
      {isRefused && (
        <p id="token-refused" className="error" role="alert">
          {isUnsendable
            ? 'This text has a character that cannot be sent. Copy the token again, and paste only that.'
            : 'The server does not accept this token. It may be incomplete, or no longer valid: paste all of it again, or ask for a new one.'}
        </p>
      )}
      <label>
        API token
        <input type="password" autoComplete="off" value={value} onChange={(e) => setValue(e.target.value)} aria-invalid={isRefused} aria-describedby={isRefused ? 'token-refused' : undefined} autoFocus />
      </label>
      <label className="check">
        <input type="checkbox" checked={onlyThisTab} onChange={(e) => setOnlyThisTab(e.target.checked)} />
        Only this tab (for a shared computer)
      </label>
      <p className="muted">
        {onlyThisTab ? ONLY_THIS_TAB : keepsNoSignIns(Date.now()) ? IN_THE_TAB : STAYS_SIGNED_IN}
      </p>
      <button type="submit" disabled={busy}>
        {busy ? 'Signing in…' : 'Continue'}
      </button>
      <details>
        <summary>I run this server</summary>
        <p>
          <code>hairspring token --role admin</code> makes a token and says how to give it to the server. docs/deploy.md in the repository has the rest.
        </p>
      </details>
    </form>
  );
}
