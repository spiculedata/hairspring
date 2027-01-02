import { useState } from 'react';
import { GuestText } from '../components/GuestText';
import type { FailureDetail } from '../types';

const LABEL_CHARS = 400;
const STATE_CHARS = 16 * 1024;

/** The steps in order, or, for a program that has none, what its bundle kept of its end. Each opens to the state the program recorded with it, one at a time or all together. */
export function FailureSteps({ steps, title = 'Steps', lead, hint = 'Press a step to see the state recorded with it.' }: { steps: FailureDetail['steps']; title?: string; lead?: string; hint?: string }) {
  const [open, setOpen] = useState<ReadonlySet<number>>(new Set());
  const isAllOpen = steps.length > 0 && steps.every((s) => open.has(s.index));
  const toggle = (index: number) =>
    setOpen((held) => {
      const next = new Set(held);
      if (!next.delete(index)) next.add(index);
      return next;
    });
  return (
    <section aria-labelledby="steps-heading">
      <h2 id="steps-heading" tabIndex={-1}>{title}</h2>
      {lead !== undefined && <p>{lead}</p>}
      {steps.length > 0 && (
        <p className="muted steps-hint">
          {hint}{' '}
          <button type="button" className="linklike" onClick={() => setOpen(isAllOpen ? new Set() : new Set(steps.map((s) => s.index)))}>
            {isAllOpen ? 'Hide every state' : 'Show every state'}
          </button>
        </p>
      )}
      <ol className="timeline">
        {steps.map((s) => (
          <li key={s.index}>
            <button type="button" className="linklike" aria-expanded={open.has(s.index)} onClick={() => toggle(s.index)}>
              <span className="step-n">{s.index + 1}</span> <GuestText text={s.label} max={LABEL_CHARS} expandable={false} />
            </button>
            {open.has(s.index) && <pre className="state"><GuestText text={s.state} max={STATE_CHARS} /></pre>}
          </li>
        ))}
      </ol>
    </section>
  );
}
