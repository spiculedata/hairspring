import { useEffect, useId, useRef, useState, type FormEvent, type RefObject } from 'react';
import type { Access } from '../me';
import { MAX_WALL_SECS, startErrorText } from '../startRun';
import { buildStartBranch, type BranchErrors, type BranchField, type BranchFormInput, type StartBranchBody } from './branches';
import { FIRST_SEED_HINT, FIRST_SEED_LABEL, NO_OPTIONS, SECONDS_HINT, secondsLabel } from './branchOptions';
import * as w from './branchWording';
import { holdInView } from './holdInView';

const EMPTY: BranchFormInput = { trial: '', by: 'line', text: '', occurrence: '1', count: '', seeds: '10', ...NO_OPTIONS };

interface Props {
  readonly start: (body: StartBranchBody) => Promise<unknown>;
  readonly access: Access;
  /** The longest time limit the server gives a run. */
  readonly maxSeconds?: number;
  /** The trial to start with, when the reader came from its page. */
  readonly trial?: string;
  /** The trial for which the reader was already brought to the form. Kept by the caller, because this form is made anew when a run ends. */
  readonly broughtFor: RefObject<string | undefined>;
}

/** Starts a branch. What it starts is shown in the list above it, so the page does not change. */
export function StartBranchForm({ start, access, maxSeconds = MAX_WALL_SECS, trial = '', broughtFor }: Props) {
  const id = useId();
  const [input, setInput] = useState({ ...EMPTY, trial });
  const [errors, setErrors] = useState<BranchErrors>({});
  const [message, setMessage] = useState<string>();
  const [pending, setPending] = useState(false);
  // A second submit in the same tick does not see new state, so the guard is a ref.
  const inFlight = useRef(false);
  const form = useRef<HTMLFormElement>(null);
  const set = (change: Partial<BranchFormInput>) => setInput((was) => ({ ...was, ...change }));

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (inFlight.current || !access.canStart) return;
    const built = buildStartBranch(input, maxSeconds);
    setMessage(undefined);
    setErrors(built.ok ? {} : built.errors);
    if (!built.ok) {
      const fields: readonly BranchField[] = ['trial', 'text', 'occurrence', 'count', 'seeds', 'firstSeed', 'seconds'];
      const first = fields.find((f) => built.errors[f] !== undefined);
      form.current?.querySelector<HTMLInputElement>(`input[name="${first}"]`)?.focus();
      return;
    }
    inFlight.current = true;
    setPending(true);
    try {
      await start(built.body);
    } catch (err) {
      setMessage(startErrorText(err));
    } finally {
      inFlight.current = false;
      setPending(false);
    }
  }

  // The reader pressed a button for this form, which is far down the page. One who has gone on to something else is left there.
  useEffect(() => {
    const at = document.activeElement;
    const field = form.current?.querySelector<HTMLInputElement>('input[name="text"]');
    if (trial === '' || !field || broughtFor.current === trial) return;
    broughtFor.current = trial;
    if (at !== null && at !== document.body && at.id !== 'main') return;
    field.focus({ preventScroll: true });
    return holdInView(field);
  }, [trial, broughtFor]);

  const field = (name: BranchField, label: string, numeric = true, hint?: string) => (
    <div className="field">
      <label>
        {label}
        <input
          name={name}
          inputMode={numeric ? 'numeric' : undefined}
          value={input[name]}
          aria-invalid={errors[name] !== undefined}
          aria-describedby={[...(errors[name] === undefined ? [] : [`${id}-${name}`]), ...(hint === undefined ? [] : [`${id}-${name}-hint`])].join(' ') || undefined}
          onChange={(e) => set({ [name]: e.target.value })}
        />
      </label>
      {errors[name] !== undefined && (
        <span id={`${id}-${name}`} className="error" role="alert">
          {errors[name]}
        </span>
      )}
      {hint !== undefined && <span id={`${id}-${name}-hint`} className="muted">{hint}</span>}
    </div>
  );
  const choice = (by: BranchFormInput['by'], label: string) => (
    <label className="choice">
      <input type="radio" name={`${id}-by`} checked={input.by === by} onChange={() => set({ by })} />
      {label}
    </label>
  );
  return (
    <form ref={form} className="card start-run" aria-label={w.FORM_LABEL} onSubmit={submit} noValidate>
      {field('trial', w.TRIAL_LABEL)}
      <fieldset>
        <legend>{w.POINT_LEGEND}</legend>
        {choice('line', w.BY_LINE)}
        {choice('count', w.BY_COUNT)}
      </fieldset>
      {input.by === 'line' ? (
        <>
          {field('text', w.TEXT_LABEL, false, w.TEXT_HINT)}
          {field('occurrence', w.OCCURRENCE_LABEL)}
        </>
      ) : (
        field('count', w.COUNT_LABEL, true, w.COUNT_HINT)
      )}
      {field('seeds', w.SEEDS_LABEL)}
      {field('firstSeed', FIRST_SEED_LABEL, true, FIRST_SEED_HINT)}
      {field('seconds', secondsLabel(maxSeconds), true, SECONDS_HINT)}
      <p className="start-explain muted">{w.PROGRAM_SEED_NOTE}</p>
      <div className="row">
        <button type="submit" className="secondary" disabled={pending || !access.canStart} aria-describedby={access.note === undefined ? undefined : `${id}-access`}>
          {pending ? w.STARTING : w.START}
        </button>
        {access.note !== undefined && (
          <span id={`${id}-access`} className="muted" role="status">
            {access.note}
          </span>
        )}
      </div>
      {message !== undefined && (
        <p className="error" role="alert">
          {message}
        </p>
      )}
    </form>
  );
}
