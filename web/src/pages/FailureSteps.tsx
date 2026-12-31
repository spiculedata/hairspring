import { useState } from 'react';
import type { FailureDetail } from '../types';

/** The failing steps in order. Each opens to the state the program recorded with it, one at a time or all together. */
export function FailureSteps({ steps }: { steps: FailureDetail['steps'] }) {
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
      <h2 id="steps-heading">Steps</h2>
      {steps.length > 0 && (
        <p className="muted steps-hint">
          Press a step to see the state recorded with it.{' '}
          <button type="button" className="linklike" onClick={() => setOpen(isAllOpen ? new Set() : new Set(steps.map((s) => s.index)))}>
            {isAllOpen ? 'Hide every state' : 'Show every state'}
          </button>
        </p>
      )}
      <ol className="timeline">
        {steps.map((s) => (
          <li key={s.index}>
            <button type="button" className="linklike" aria-expanded={open.has(s.index)} onClick={() => toggle(s.index)}>
              <span className="step-n">{s.index + 1}</span> {s.label}
            </button>
            {open.has(s.index) && <pre className="state">{s.state}</pre>}
          </li>
        ))}
      </ol>
    </section>
  );
}
