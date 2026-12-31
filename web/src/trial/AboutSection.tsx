import { plainReasons } from '../explorer/claimReasons';
import { CHIP_LABEL_NOT_DECLARED, LABEL_LEAD, NOT_REPLAYED_NOTE } from '../wording';

/** What this page does and does not claim, and the caveats that were not ranked first. Nothing here is dropped from the page. */
export function AboutSection({ caveats, labelNotDeclared = false }: { caveats: readonly string[]; labelNotDeclared?: boolean }) {
  return (
    <section aria-labelledby="about-title">
      <h2 id="about-title" tabIndex={-1}>About this page</h2>
      <p className="muted">{NOT_REPLAYED_NOTE}</p>
      {caveats.map((c) => (
        <p key={c} className="note">
          {c}
        </p>
      ))}
      {labelNotDeclared && <p className="muted">{[LABEL_LEAD, ...plainReasons([CHIP_LABEL_NOT_DECLARED])].join(' ')}</p>}
    </section>
  );
}
