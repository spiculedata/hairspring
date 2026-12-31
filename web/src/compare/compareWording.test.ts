import { describe, expect, it } from 'vitest';
import * as wording from './compareWording';

/** Every phrase of the page, with sample values where a phrase takes one. */
const phrases = Object.values(wording).flatMap((v): string[] => {
  if (typeof v === 'string') return [v];
  if (typeof v === 'object') return Object.values(v).map(String);
  const f = v as (...args: unknown[]) => string;
  return [String(f(['A'], 1))];
});

describe('the words of the compare page', () => {
  it('never says that a difference is good or bad, or that it was tested', () => {
    expect(phrases.length).toBeGreaterThan(40);
    for (const p of phrases) expect(p).not.toMatch(/\bfixed\b|regress|improve|\bbetter\b|\bworse\b|significan|p-value|resolved|\bnew failure/i);
  });
});
