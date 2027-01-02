import { useState } from 'react';
import { setToken } from '../api';

/** Asks for a token. `refused` says that one was sent and the server did not take it. */
export function TokenPrompt({ refused, onDone }: { refused: boolean; onDone: () => void }) {
  const [value, setValue] = useState('');
  return (
    <form
      className="card narrow"
      onSubmit={(e) => {
        e.preventDefault();
        setToken(value.trim() || null);
        onDone();
      }}
    >
      <h1>Sign in</h1>
      <p>This server asks for an API token: a long password that also says what you may do here. You get one from whoever runs this server.</p>
      {refused && (
        <p id="token-refused" className="error" role="alert">
          The server does not accept this token. It may be incomplete, or no longer valid: paste all of it again, or ask for a new one.
        </p>
      )}
      <label>
        API token
        <input type="password" autoComplete="off" value={value} onChange={(e) => setValue(e.target.value)} aria-invalid={refused} aria-describedby={refused ? 'token-refused' : undefined} autoFocus />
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
