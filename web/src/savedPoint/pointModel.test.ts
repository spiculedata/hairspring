import { describe, expect, it } from 'vitest';
import { hasSharedPoint, linesOf, MAX_SINGLE_LINES, MAX_SINGLE_NOTABLE } from './pointModel';

const seeds = new Map([
  [0, '1000'],
  [2, '18446744073709551615'],
]);

describe('hasSharedPoint', () => {
  it('is only for the backend whose seeds all start from one save', () => {
    expect(hasSharedPoint('dhyve')).toBe(true);
    for (const other of ['sim', 'wasm', 'process', 'somethingnew']) expect(hasSharedPoint(other)).toBe(false);
  });
});

describe('linesOf', () => {
  it('has no lines for a run with no judged trial', () => {
    expect(linesOf('', seeds)).toEqual([]);
  });

  it('draws every seed of a small run on its own, in judging order, with its seed when it is known', () => {
    expect(linesOf('eve', seeds)).toEqual([
      { kind: 'seed', seq: 0, seed: '1000', code: 'e' },
      { kind: 'seed', seq: 1, seed: undefined, code: 'v' },
      { kind: 'seed', seq: 2, seed: '18446744073709551615', code: 'e' },
    ]);
  });

  it('draws singly up to the limit and groups from one more', () => {
    expect(linesOf('e'.repeat(MAX_SINGLE_LINES), seeds)).toHaveLength(MAX_SINGLE_LINES);
    expect(linesOf('e'.repeat(MAX_SINGLE_LINES + 1), seeds)).toEqual([{ kind: 'group', code: 'e', count: MAX_SINGLE_LINES + 1, more: false, first: 0 }]);
  });

  it('keeps the first failures of a big run as lines of their own and never drops the rest from the count', () => {
    const codes = 'e'.repeat(300) + 'v'.repeat(40) + 'x'.repeat(2);
    const lines = linesOf(codes, seeds);
    const single = lines.filter((l) => l.kind === 'seed');
    expect(single).toHaveLength(MAX_SINGLE_NOTABLE);
    expect(single.every((l) => l.code === 'v')).toBe(true);
    expect(single[0]).toMatchObject({ seq: 300 });
    expect(lines.filter((l) => l.kind === 'group')).toEqual([
      { kind: 'group', code: 'v', count: 40 - MAX_SINGLE_NOTABLE, more: true, first: 300 + MAX_SINGLE_NOTABLE },
      { kind: 'group', code: 'x', count: 2, more: false, first: 340 },
      { kind: 'group', code: 'e', count: 300, more: false, first: 0 },
    ]);
  });

  it('accounts for every trial exactly once, whatever the mix', () => {
    const codes = 'pviuxe-'.repeat(200);
    const total = linesOf(codes, seeds).reduce((n, l) => n + (l.kind === 'seed' ? 1 : l.count), 0);
    expect(total).toBe(codes.length);
  });

  it('puts a failure before everything else in a big run', () => {
    expect(linesOf('e'.repeat(500) + 'v', seeds)[0]).toEqual({ kind: 'seed', seq: 500, seed: undefined, code: 'v' });
  });
});
