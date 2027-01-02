import { useRef, useState, type FormEvent } from 'react';
import { kindText } from '../abilities';
import { levelText } from '../abilityRows/words';
import type { Access } from '../me';
import { faultKindsText } from '../services/servicesWording';
import { MAX_WALL_SECS, buildStartRun, enforcedBudget, parseSeconds, seedRangeText, startErrorText, type RunMode, type StartFormErrors, type StartRunBody } from '../startRun';
import {
  BUDGET_HEADING,
  FAULTS_LEAD,
  INSTRUCTIONS_LABEL,
  RUN_TYPE_LEGEND,
  SEARCH_EXPLAINED,
  SEARCH_LABEL,
  secondsLabel,
  SEED_HINT,
  SIMULATION_KIND,
  START_RUN,
  START_SWEEP,
  STARTING,
  SWEEP_EXPLAINED,
  SWEEP_LABEL,
  TRIALS_LABEL,
  TRIALS_PLACEHOLDER,
  WASM_KIND,
} from '../startRunWording';
import { runPath } from '../router';
import { baseBudget, withBase, type Asked } from '../runRequest/filledIn';
import type { Budget, Run, Target } from '../types';
import { formatCount, plural } from '../wording';

interface Props {
  readonly targets: readonly Target[];
  /** The target chosen when the form opens; a name that is not in the list is ignored. */
  readonly initialTarget?: string;
  /** The settings of an earlier run to open with. Read once. */
  readonly asked?: Asked;
  readonly start: (body: StartRunBody) => Promise<{ run: Pick<Run, 'id'> }>;
  /** Called with the path of the new run's page. */
  readonly onStarted: (path: string) => void;
  /** Whether the caller's role may start a run, and the one line that says why not. Absent means no restriction is known. */
  readonly access?: Access;
  /** The longest time limit the server gives a run. */
  readonly maxSeconds?: number;
}

const ACCESS_NOTE_ID = 'start-access-note';

function BudgetFacts({ budget, kind, seeds }: { budget: Budget; kind: string | undefined; seeds: string | undefined }) {
  return (
    <div className="start-budget">
      <h2>{BUDGET_HEADING}</h2>
      <dl className="facts">
        <dt>Trial budget</dt>
        <dd>{plural(budget.max_trials, 'trial', 'trials')}</dd>
        {seeds !== undefined && (
          <>
            <dt>Seeds</dt>
            <dd>{seeds}</dd>
          </>
        )}
        {kind === WASM_KIND && (
          <>
            <dt>{INSTRUCTIONS_LABEL}</dt>
            <dd>{formatCount(budget.max_steps)}</dd>
          </>
        )}
        {kind === SIMULATION_KIND && (
          <>
            <dt>Step budget</dt>
            <dd>{plural(budget.max_steps, 'step', 'steps')}</dd>
          </>
        )}
        <dt>Wall-clock budget</dt>
        <dd>{plural(budget.wall_secs, 'second', 'seconds')}</dd>
      </dl>
    </div>
  );
}

/** Outside the label, so it is not part of the input's name; announced when it appears, and tied to the input by id. */
function FieldError({ id, message }: { id: string; message: string | undefined }) {
  return message === undefined ? null : (
    <span id={id} className="error" role="alert">
      {message}
    </span>
  );
}

/** The start-run form: target, search or sweep, an optional seed and time limit and, for a sweep, the number of trials. */
export function StartRunForm({ targets, asked, initialTarget = '', start, onStarted, access = { canStart: true }, maxSeconds = MAX_WALL_SECS }: Props) {
  const [targetName, setTargetName] = useState(asked?.target ?? initialTarget);
  const [mode, setMode] = useState<RunMode>(asked?.mode ?? 'search');
  const [seedText, setSeedText] = useState(asked?.seedText ?? '');
  const [trialsText, setTrialsText] = useState(asked?.trialsText ?? '');
  const [secondsText, setSecondsText] = useState(asked?.secondsText ?? '');
  const [errors, setErrors] = useState<StartFormErrors>({});
  const [message, setMessage] = useState<string>();
  const [pending, setPending] = useState(false);
  // State updates are not seen by a second submit in the same tick, so the guard against a double start is a ref.
  const inFlight = useRef(false);
  const seedInput = useRef<HTMLInputElement>(null);
  const trialsInput = useRef<HTMLInputElement>(null);
  const secondsInput = useRef<HTMLInputElement>(null);
  const listed = targets.find((t) => t.name === targetName) ?? targets[0];
  const base = baseBudget(listed?.budget, asked, listed?.name, mode, maxSeconds);
  const target = listed === undefined ? undefined : { ...listed, budget: base };

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (target === undefined || inFlight.current || !access.canStart) return;
    const fields = buildStartRun({ target, mode, seedText, trialsText, secondsText, maxSeconds });
    const built = withBase(fields, listed?.budget, base, maxSeconds);
    setMessage(undefined);
    if (!built.ok) {
      setErrors(built.errors);
      (built.errors.seed !== undefined ? seedInput : built.errors.trials !== undefined ? trialsInput : secondsInput).current?.focus();
      return;
    }
    setErrors({});
    inFlight.current = true;
    setPending(true);
    try {
      const { run } = await start(built.body);
      onStarted(runPath(run.id));
    } catch (err) {
      setMessage(startErrorText(err));
    } finally {
      inFlight.current = false;
      setPending(false);
    }
  }

  const trials = mode === 'sweep' && /^\d+$/.test(trialsText.trim()) ? Number(trialsText.trim()) : undefined;
  const seconds = parseSeconds(secondsText, maxSeconds);
  const shown = target === undefined ? undefined : enforcedBudget(target.budget, mode, trials, seconds.ok ? seconds.value : undefined, maxSeconds);
  const isSweep = mode === 'sweep';
  // Trials are sent inside the whole budget, so without the target's budget there is nothing safe to put them in.
  const canSetTrials = isSweep && target?.budget !== undefined;
  return (
    <form className="card start-run" onSubmit={submit} noValidate>
      <label>
        Target
        <select value={target?.name ?? ''} aria-describedby="target-note" onChange={(e) => setTargetName(e.target.value)}>
          {targets.map((t) => (
            <option key={t.name} value={t.name}>
              {t.name}
            </option>
          ))}
        </select>
      </label>
      {target !== undefined && (
        <p id="target-note" className="muted">
          {[`${kindText(target.kind)}.`, target.description].filter((s) => s !== '').join(' ')}
        </p>
      )}
      {target?.faults !== undefined && target.faults.length > 0 && (
        <p className="muted start-faults">
          {FAULTS_LEAD} {faultKindsText(target.faults)}
          {levelText(target.dhyve?.faults?.level)} (experimental).
        </p>
      )}
      <fieldset>
        <legend>{RUN_TYPE_LEGEND}</legend>
        <label className="choice">
          <input type="radio" name="mode" checked={!isSweep} onChange={() => setMode('search')} />
          {SEARCH_LABEL}
        </label>
        <label className="choice">
          <input type="radio" name="mode" checked={isSweep} onChange={() => setMode('sweep')} />
          {SWEEP_LABEL}
        </label>
      </fieldset>
      <div className="start-explain muted">
        {isSweep ? SWEEP_EXPLAINED.map((s) => <p key={s}>{s}</p>) : <p>{SEARCH_EXPLAINED}</p>}
      </div>
      <div className="field">
        <label>
          Seed (optional)
          <input
            ref={seedInput}
            name="seed"
            inputMode="numeric"
            placeholder="random"
            value={seedText}
            aria-invalid={errors.seed !== undefined}
            aria-describedby={errors.seed === undefined ? 'seed-hint' : 'seed-error seed-hint'}
            onChange={(e) => setSeedText(e.target.value)}
          />
        </label>
        <FieldError id="seed-error" message={errors.seed} />
        <span id="seed-hint" className="muted">{SEED_HINT}</span>
      </div>
      {canSetTrials && (
        <div className="field">
          <label>
            {TRIALS_LABEL}
            <input
              ref={trialsInput}
              name="trials"
              inputMode="numeric"
              placeholder={TRIALS_PLACEHOLDER}
              value={trialsText}
              aria-invalid={errors.trials !== undefined}
              aria-describedby={errors.trials === undefined ? undefined : 'trials-error'}
              onChange={(e) => setTrialsText(e.target.value)}
            />
          </label>
          <FieldError id="trials-error" message={errors.trials} />
        </div>
      )}
      {target?.budget !== undefined && (
        <div className="field">
          <label>
            {secondsLabel(maxSeconds)}
            <input
              ref={secondsInput}
              name="seconds"
              inputMode="numeric"
              placeholder={TRIALS_PLACEHOLDER}
              value={secondsText}
              aria-invalid={errors.seconds !== undefined}
              aria-describedby={errors.seconds === undefined ? undefined : 'seconds-error'}
              onChange={(e) => setSecondsText(e.target.value)}
            />
          </label>
          <FieldError id="seconds-error" message={errors.seconds} />
        </div>
      )}
      {shown !== undefined && (
        <BudgetFacts budget={shown} kind={target?.kind} seeds={isSweep ? seedRangeText(seedText, shown.max_trials) : undefined} />
      )}
      <div className="row">
        <button
          type="submit"
          disabled={target === undefined || pending || !access.canStart}
          aria-describedby={access.note === undefined ? undefined : ACCESS_NOTE_ID}
        >
          {pending ? STARTING : isSweep ? START_SWEEP : START_RUN}
        </button>
        {access.note !== undefined && (
          <span id={ACCESS_NOTE_ID} className="start-access-note muted" role="status">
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
