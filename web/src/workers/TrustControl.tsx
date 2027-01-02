import { useEffect, useRef, useState } from 'react';
import { request } from '../api';
import { ErrorLine } from '../components/ErrorLine';
import type { Worker } from '../types';
import { TRUST_NOT_NOW, TRUST_SAVING, trustConfirm, trustEffect, trustFailed, trustLabel, trustQuestion } from './trustWording';

const setTrust = (workerId: string, trusted: boolean): Promise<unknown> =>
  request(`/api/workers/${encodeURIComponent(workerId)}/trust`, { method: 'POST', body: JSON.stringify({ trusted }) });

type Phase = 'idle' | 'asking' | 'saving';

/**
 * Trusts a worker or stops trusting it, for an admin. It asks first and says what changes. The badge beside it is what the
 * server stored: `onChanged` loads the list again, and nothing is shown as done before that.
 */
export function TrustControl({ worker, onChanged }: { worker: Worker; onChanged: () => void }) {
  const [phase, setPhase] = useState<Phase>('idle');
  const [askedOf, setAskedOf] = useState(false);
  const [refusal, setRefusal] = useState<string>();
  const inFlight = useRef(false);
  const opener = useRef<HTMLButtonElement>(null);
  const question = useRef<HTMLDivElement>(null);
  const returnFocus = useRef(false);

  useEffect(() => {
    if (phase === 'asking') {
      question.current?.focus();
      // On a phone the table scrolls sideways, and the question would be half out of sight.
      question.current?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    }
    if (phase === 'idle' && returnFocus.current) {
      returnFocus.current = false;
      opener.current?.focus();
    }
  }, [phase]);

  const { id, name } = worker;
  if (id === undefined || worker.trusted === undefined) return null;
  // The list loads again while the question is open. It stays the question that was asked.
  const trusted = phase === 'idle' ? worker.trusted : askedOf;

  const ask = () => {
    setAskedOf(trusted);
    setPhase('asking');
  };
  const close = () => {
    returnFocus.current = true;
    setPhase('idle');
  };
  const save = async () => {
    if (inFlight.current) return;
    inFlight.current = true;
    setPhase('saving');
    setRefusal(undefined);
    try {
      await setTrust(id, !trusted);
      onChanged();
    } catch (e) {
      setRefusal(trustFailed(name, e instanceof Error ? e.message : String(e)));
    } finally {
      inFlight.current = false;
      close();
    }
  };
  if (phase === 'idle') {
    return (
      <div className="worker-trust">
        <button type="button" className="secondary" ref={opener} onClick={ask}>
          {trustLabel(trusted, name)}
        </button>
        {refusal !== undefined && <ErrorLine message={refusal} />}
      </div>
    );
  }
  return (
    <div
      className="worker-trust worker-trust-step"
      role="group"
      aria-label={trustQuestion(trusted, name)}
      tabIndex={-1}
      ref={question}
      onKeyDown={(e) => e.key === 'Escape' && phase === 'asking' && close()}
    >
      <p>
        <strong>{trustQuestion(trusted, name)}</strong>
      </p>
      <p>{trustEffect(trusted)}</p>
      <div className="row">
        <button type="button" disabled={phase === 'saving'} onClick={() => void save()}>
          {phase === 'saving' ? TRUST_SAVING : trustConfirm(trusted)}
        </button>
        <button type="button" className="secondary" disabled={phase === 'saving'} onClick={close}>
          {TRUST_NOT_NOW}
        </button>
      </div>
    </div>
  );
}
