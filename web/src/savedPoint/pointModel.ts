/**
 * The saved point of a run and what starts from it, as data. Nothing here draws or words anything.
 *
 * A point holds lines. A line is one seed, or a group of seeds with the same result when a run has too many to draw.
 */
import { STRIP_CODES, UNKNOWN_CODE, type StripCode } from '../seeds/strip';

export interface SeedLine {
  readonly kind: 'seed';
  /** The trial's sequence number in the run. */
  readonly seq: number;
  /** The seed as the server's decimal text; undefined while it is not known. */
  readonly seed: string | undefined;
  readonly code: StripCode;
}

export interface GroupLine {
  readonly kind: 'group';
  readonly code: StripCode;
  readonly count: number;
  /** Some seeds with this result have lines of their own, so these are the rest. */
  readonly more: boolean;
  /** The sequence number of the group's first trial. */
  readonly first: number;
}

export type PointLine = SeedLine | GroupLine;

/** A run with at most this many trials has a line for each. */
export const MAX_SINGLE_LINES = 40;
/** In a bigger run, this many failures keep a line of their own. */
export const MAX_SINGLE_NOTABLE = 12;

/** Backends that save the machine once and start every seed of a run from that save. */
const SHARED_POINT_BACKENDS: ReadonlySet<string> = new Set(['dhyve']);

export const hasSharedPoint = (backend: string): boolean => SHARED_POINT_BACKENDS.has(backend);

const codeAt = (codes: string, i: number): StripCode => STRIP_CODES.find((c) => c === codes[i]) ?? UNKNOWN_CODE;

/** The lines of a run's saved point, from the strip's codes (one for each trial). Every trial is in exactly one line. */
export function linesOf(codes: string, seeds: ReadonlyMap<number, string>): PointLine[] {
  const single = (seq: number): SeedLine => ({ kind: 'seed', seq, seed: seeds.get(seq), code: codeAt(codes, seq) });
  if (codes.length <= MAX_SINGLE_LINES) return Array.from({ length: codes.length }, (_, seq) => single(seq));

  const held = new Map<StripCode, { count: number; first: number }>();
  const failures: SeedLine[] = [];
  for (let seq = 0; seq < codes.length; seq++) {
    const code = codeAt(codes, seq);
    if (code === 'v' && failures.length < MAX_SINGLE_NOTABLE) failures.push(single(seq));
    else {
      const group = held.get(code);
      held.set(code, { count: (group?.count ?? 0) + 1, first: group?.first ?? seq });
    }
  }
  const groups = STRIP_CODES.flatMap((code): GroupLine[] => {
    const group = held.get(code);
    return group === undefined ? [] : [{ kind: 'group', code, more: code === 'v', ...group }];
  });
  return [...failures, ...groups];
}
