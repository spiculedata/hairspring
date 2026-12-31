import { describe, expect, it, vi } from 'vitest';
import { readAll } from './readAll';

const pages = (n: number) => vi.fn(async (cursor: string | undefined) => {
  const at = cursor === undefined ? 0 : Number(cursor);
  return { rows: [at], next: at + 1 < n ? String(at + 1) : null };
});

describe('readAll', () => {
  it('reads to the end and says how far it has got', async () => {
    const seen: number[] = [];
    expect(await readAll(pages(3), 10, (n) => seen.push(n))).toEqual({ rows: [0, 1, 2], complete: true });
    expect(seen).toEqual([1, 2]);
  });
  it('stops at the cap and says the list is not complete', async () => {
    const load = pages(100);
    expect(await readAll(load, 3, () => undefined)).toEqual({ rows: [0, 1, 2], complete: false });
    expect(load).toHaveBeenCalledTimes(3);
  });
  it('is complete when the list ends exactly at the cap', async () => {
    expect((await readAll(pages(3), 3, () => undefined)).complete).toBe(true);
  });
  it('does not ask for ever when the cursor does not move', async () => {
    const load = vi.fn(async () => ({ rows: [] as number[], next: '5' }));
    expect((await readAll(load, 3, () => undefined)).complete).toBe(false);
    expect(load).toHaveBeenCalledTimes(2);
  });
});
