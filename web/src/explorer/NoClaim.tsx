import { NO_CLAIM_EXACT, NO_CLAIM_INTRO, NO_CLAIM_LIVE, plainReasons } from './claimReasons';

/** Says that a run has no claim sentence, why in plain words, and the server's own words behind a disclosure. The reasons are those of a finished run, so one that is going gets none. */
export function NoClaim({ withheld, live = false }: { withheld: readonly string[]; live?: boolean }) {
  if (live) return <p className="no-claim">{NO_CLAIM_LIVE}</p>;
  return (
    <div className="no-claim">
      <p>
        {[NO_CLAIM_INTRO, ...(withheld.length === 1 ? plainReasons(withheld) : [])].join(' ')}
      </p>
      {withheld.length > 1 && (
        <ul>
          {plainReasons(withheld).map((reason) => (
            <li key={reason}>{reason}</li>
          ))}
        </ul>
      )}
      {withheld.length > 0 && (
        <details>
          <summary>{NO_CLAIM_EXACT}</summary>
          <p>{withheld.join('; ')}</p>
        </details>
      )}
    </div>
  );
}
