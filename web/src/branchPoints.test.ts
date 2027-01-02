import { describe, expect, it } from 'vitest';
import { hasBranchPoints } from './abilities';
import type { Target } from './types';

const target = (more: Partial<Target>): Target => ({ name: 't', kind: 'process', description: '', ...more });
const MACHINE = { memory_mib: 256, branch_limit: 1, checkpoint_at: 'start' } as const;

describe('whether other seeds can be run from a moment of a target', () => {
  it('is asked of the target itself, whatever engine runs it', () => {
    expect(hasBranchPoints(target({ backend: 'another', branch_points: true }))).toBe(true);
  });
  it('is read from the machine settings of a server that does not say it of the target', () => {
    expect(hasBranchPoints(target({ dhyve: { ...MACHINE, branch_points: true } }))).toBe(true);
  });
  it('is no when nothing says so', () => {
    expect(hasBranchPoints(target({ dhyve: MACHINE }))).toBe(false);
    expect(hasBranchPoints(target({}))).toBe(false);
    expect(hasBranchPoints(undefined)).toBe(false);
  });
});
