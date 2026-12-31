import { NO_CLAIM_EXACT, NO_CLAIM_INTRO, plainReasons } from './claimReasons';

/** Says that a run has no claim sentence, why in plain words, and the server's own words behind a disclosure. */
export function NoClaim({ withheld }: { withheld: readonly string[] }) {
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
