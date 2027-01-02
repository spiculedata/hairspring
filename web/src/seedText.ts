/** A seed as text. It can have 64 bits, more than a number in the browser holds exactly, so it is never turned into one here. */
const MAX_SEED = 18_446_744_073_709_551_615n;
const MAX_SEED_DIGITS = 20;

export const SEED_NOT_VALID = `A seed is a whole number from 0 to ${MAX_SEED}`;

/** The seed in plain digits, or undefined when the text is not one. */
export function seedFromText(text: string): string | undefined {
  const t = text.trim();
  if (!/^\d+$/.test(t) || t.length > MAX_SEED_DIGITS) return undefined;
  const seed = BigInt(t);
  return seed <= MAX_SEED ? String(seed) : undefined;
}
