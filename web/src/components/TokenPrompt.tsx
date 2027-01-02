import { useState } from 'react';
import { setToken } from '../api';

/** A character that a browser cannot put into the header of a request, so the token would never reach the server. */
const UNSENDABLE = /[^\x20-\x7e]/;

/** Asks for a token. `refused` says that one was sent and the server did not take it. */
export function TokenPrompt({ refused, onDone }: { refused: boolean; onDone: () => void }) {
  const [value, setValue] = useState('');
  const [isUnsendable, setUnsendable] = useState(false);
  const isRefused = refused || isUnsendable;
  return (
    <form
      className="card narrow"
      onSubmit={(e) => {
        e.preventDefault();
        const token = value.trim();
        setUnsendable(UNSENDABLE.test(token));
        if (UNSENDABLE.test(token)) return;
        setToken(token || null);
        onDone();
      }}
    >
      <h1>Sign in</h1>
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
      <p className="muted">It is kept for this browser tab only.</p>
      <button type="submit">Continue</button>
      <details>
        <summary>I run this server</summary>
        <p>
          <code>hairspring token --role admin</code> makes a token and says how to give it to the server. docs/deploy.md in the repository has the rest.
        </p>
      </details>
    </form>
  );
}
