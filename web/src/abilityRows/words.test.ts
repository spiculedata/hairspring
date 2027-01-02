import { describe, expect, it } from 'vitest';
import type { Capabilities, Target } from '../types';
import { faultsText, fromMomentText } from './words';

const none: Capabilities = { replay: true, confirm: false, shrink: false, strict_verify: false, snapshot_branch: false, fault_injection: false, multi_process: false };
const target = (over: Partial<Target>): Target => ({ name: 't', kind: 'process', description: '', backend: 'hermit', capabilities: none, ...over });
const dhyve = (over: Partial<NonNullable<Target['dhyve']>> = {}): Partial<Target> => ({ backend: 'dhyve', dhyve: { memory_mib: 1, branch_limit: 1, checkpoint_at: 'ready', ...over } });

describe('whether other seeds can start from a moment', () => {
  it('goes by the target, not by the flag of its backend', () => {
    for (const snapshot_branch of [true, false]) {
      const capabilities = { ...none, snapshot_branch };
      expect(fromMomentText(target({ ...dhyve({ branch_points: true }), capabilities }))).toBe('yes: other seeds can be run from a moment of a trial (experimental)');
      expect(fromMomentText(target({ ...dhyve(), capabilities }))).toBe('not switched on for this target: its entry in hairspring.toml has no branch_points = true');
    }
  });
  it('goes by what the target says itself, whatever engine runs it', () => {
    expect(fromMomentText(target({ backend: 'another', branch_points: true }))).toBe('yes: other seeds can be run from a moment of a trial (experimental)');
  });
  it('does not say yes for an engine that could, when the target has it switched off', () => {
    const capabilities = { ...none, snapshot_branch: true };
    expect(fromMomentText(target({ backend: 'another', capabilities }))).toBe('not switched on for this target: its entry in hairspring.toml has no branch_points = true');
  });
  it('names the backend that cannot, and says when it is not known', () => {
    expect(fromMomentText(target({}))).toBe('no: the hermit backend cannot');
    expect(fromMomentText(target({ capabilities: null }))).toBe('not known: this server does not have the backend');
    expect(fromMomentText(target({ backend: undefined, capabilities: undefined }))).toBeUndefined();
  });
});

describe('whether its runs can have faults', () => {
  it('names the kinds in words, with the level', () => {
    expect(faultsText(target({ kind: 'compose', faults: ['cut', 'pause'], ...dhyve({ faults: { level: 'low' } }) }))).toBe('yes: cut a network link, pause a service; level low (experimental)');
    expect(faultsText(target({ kind: 'compose', faults: ['cut'], ...dhyve({ faults: { level: 'off' } }) }))).toBe('yes: cut a network link; only for services that are named (experimental)');
    expect(faultsText(target({ kind: 'compose', faults: ['cut'], backend: 'dhyve', capabilities: null }))).toBe('yes: cut a network link (experimental)');
  });
  it('tells none configured from one program and from a backend that cannot', () => {
    for (const fault_injection of [true, false]) {
      const capabilities = { ...none, fault_injection };
      expect(faultsText(target({ kind: 'compose', ...dhyve(), capabilities }))).toBe('none are configured for this target');
      expect(faultsText(target({ ...dhyve(), capabilities: none }))).toBe('no: it runs one program, and faults come between services');
    }
    expect(faultsText(target({ backend: 'sim', kind: 'sim' }))).toBe('no: the sim backend cannot');
    expect(faultsText(target({ capabilities: null }))).toBe('not known: this server does not have the backend');
    expect(faultsText(target({ backend: undefined, capabilities: undefined }))).toBeUndefined();
  });
});
