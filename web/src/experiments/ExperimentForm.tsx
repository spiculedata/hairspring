import { useId, useRef, useState, type FormEvent } from 'react';
import { ErrorLine } from '../components/ErrorLine';
import type { ExecLimits } from '../me';
import * as m from '../savedPoint/branchWording';
import { buildExperiment, emptyInput, type ExperimentErrors, type ExperimentField, type ExperimentInput } from './buildExperiment';
import type { StartExperiment } from './experimentsApi';
import * as w from './experimentWording';

/** In the order they are drawn, so that the first wrong one gets the keyboard. */
const FIELDS: readonly ExperimentField[] = ['program', 'args', 'time', 'output', 'path', 'text', 'occurrence', 'count'];

interface Props {
  readonly trial: number;
  readonly limits: ExecLimits;
  readonly start: (body: StartExperiment) => Promise<void>;
}

/** Asks for one experiment. Its record appears in the list below, so the page does not change. */
export function ExperimentForm({ trial, limits, start }: Props) {
  const id = useId();
  const [input, setInput] = useState(() => emptyInput(limits));
  const [errors, setErrors] = useState<ExperimentErrors>({});
  const [refusal, setRefusal] = useState<string>();
  const [hasStarted, setHasStarted] = useState(false);
  const [pending, setPending] = useState(false);
  // A second submit in the same tick does not see new state, so the guard is a ref.
  const inFlight = useRef(false);
  const form = useRef<HTMLFormElement>(null);
  const set = (change: Partial<ExperimentInput>) => setInput((was) => ({ ...was, ...change }));

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (inFlight.current) return;
    const built = buildExperiment(trial, input, limits);
    setRefusal(undefined);
    setHasStarted(false);
    setErrors(built.ok ? {} : built.errors);
    if (!built.ok) {
      const first = FIELDS.find((f) => built.errors[f] !== undefined);
      form.current?.querySelector<HTMLElement>(`[name="${first}"]`)?.focus();
      return;
    }
    inFlight.current = true;
    setPending(true);
    try {
      await start(built.body);
      setHasStarted(true);
    } catch (err) {
      setRefusal(w.startFailedText(err));
    } finally {
      inFlight.current = false;
      setPending(false);
    }
  }

  const field = (name: ExperimentField, label: string, { hint, kind = 'text' }: { hint?: string; kind?: 'text' | 'number' | 'lines' } = {}) => {
    const notes = [hint !== undefined && `${id}-${name}-hint`, errors[name] !== undefined && `${id}-${name}`].filter(Boolean).join(' ');
    const shared = {
      name,
      value: input[name],
      'aria-invalid': errors[name] !== undefined,
      'aria-describedby': notes === '' ? undefined : notes,
      spellCheck: false,
      autoComplete: 'off',
      onChange: (e: { target: { value: string } }) => set({ [name]: e.target.value }),
    };
    return (
      <div className="field">
        <label>
          {label}
          {kind === 'lines' ? <textarea rows={3} {...shared} /> : <input inputMode={kind === 'number' ? 'numeric' : undefined} {...shared} />}
        </label>
        {hint !== undefined && <span id={`${id}-${name}-hint`} className="muted">{hint}</span>}
        {errors[name] !== undefined && <span id={`${id}-${name}`} className="error" role="alert">{errors[name]}</span>}
      </div>
    );
  };
  const choice = (group: string, checked: boolean, change: Partial<ExperimentInput>, label: string) => (
    <label className="choice">
      <input type="radio" name={`${id}-${group}`} checked={checked} onChange={() => set(change)} />
      {label}
    </label>
  );
  return (
    <form ref={form} className="card start-run experiment-form" aria-label={w.FORM_LABEL} onSubmit={submit} noValidate>
      <fieldset>
        <legend>{w.WHAT_LEGEND}</legend>
        {choice('what', input.what === 'command', { what: 'command' }, w.DO_COMMAND)}
        {choice('what', input.what === 'copy', { what: 'copy' }, w.DO_COPY)}
      </fieldset>
      {input.what === 'command' ? (
        <>
          {field('program', w.PROGRAM_LABEL, { hint: w.PROGRAM_HINT })}
          {field('args', w.ARGS_LABEL, { hint: w.ARGS_HINT, kind: 'lines' })}
          {field('time', w.TIME_LABEL, { kind: 'number' })}
          {field('output', w.OUTPUT_LABEL, { kind: 'number' })}
        </>
      ) : (
        field('path', w.PATH_LABEL, { hint: w.pathHint(limits.max_file_bytes) })
      )}
      <fieldset>
        <legend>{m.POINT_LEGEND}</legend>
        {choice('by', input.by === 'line', { by: 'line' }, m.BY_LINE)}
        {choice('by', input.by === 'count', { by: 'count' }, m.BY_COUNT)}
      </fieldset>
      {input.by === 'line' ? (
        <>
          {field('text', m.TEXT_LABEL)}
          {field('occurrence', m.OCCURRENCE_LABEL, { kind: 'number' })}
        </>
      ) : (
        field('count', m.COUNT_LABEL, { kind: 'number' })
      )}
      <p className="note">{w.NO_SECRETS}</p>
      <p className="muted">{w.COST_NOTE}</p>
      <div className="row">
        <button type="submit" disabled={pending}>{pending ? w.STARTING : w.START}</button>
        <span role="status">{hasStarted ? w.STARTED : ''}</span>
      </div>
      {refusal !== undefined && <ErrorLine message={refusal} />}
    </form>
  );
}
