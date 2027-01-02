import { useEffect, useId, useImperativeHandle, useRef, useState, type Ref } from 'react';
import { SEED_NOT_VALID, seedFromText } from '../seedText';
import { AROUND_CHOICES, AROUND_DEFAULT, queryFromSearch } from './query';

export type SeedRead = { readonly ok: true; readonly seed?: string } | { readonly ok: false };

export interface SeedFieldHandle {
  /** What was typed. When it is not a seed, the field says so and takes the keyboard. */
  readonly read: () => SeedRead;
}

/** Searches only the trial that ran one seed. Another address (`search`) fills it in again and keeps the element, so that the keyboard stays. */
export function SeedField({ search, ref }: { search: string; ref: Ref<SeedFieldHandle> }) {
  const id = useId();
  const [text, setText] = useState(() => queryFromSearch(search).seed ?? '');
  const [isWrong, setIsWrong] = useState(false);
  useEffect(() => {
    setText(queryFromSearch(search).seed ?? '');
    setIsWrong(false);
  }, [search]);
  const input = useRef<HTMLInputElement>(null);
  useImperativeHandle(ref, () => ({
    read: () => {
      const seed = seedFromText(text);
      const ok = text.trim() === '' || seed !== undefined;
      setIsWrong(!ok);
      if (!ok) input.current?.focus();
      return ok ? { ok, seed } : { ok };
    },
  }), [text]);
  return (
    <>
      <label className="output-seed">
        Seed (optional)
        <input ref={input} inputMode="numeric" autoComplete="off" value={text} aria-invalid={isWrong} aria-describedby={isWrong ? id : undefined} onChange={(e) => setText(e.target.value)} />
      </label>
      {isWrong && (
        <span id={id} className="error output-seed-error" role="alert">
          {SEED_NOT_VALID}
        </span>
      )}
    </>
  );
}

/** How many lines to show before and after each match. */
export function AroundSelect({ value, onChange }: { value: number | undefined; onChange: (around: number) => void }) {
  return (
    <label>
      Lines around
      <select value={value ?? AROUND_DEFAULT} onChange={(e) => onChange(Number(e.target.value))}>
        {AROUND_CHOICES.map((n) => (
          <option key={n} value={n}>
            {n}
          </option>
        ))}
      </select>
    </label>
  );
}
