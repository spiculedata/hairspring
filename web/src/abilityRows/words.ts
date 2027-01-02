/**
 * Two things that depend on the target and not only on its backend: whether other seeds can start from a moment of its trials,
 * and whether its runs can have faults. The target's own fields are asked first; the backend's flags only where those are silent.
 * Each answer is a sentence of its own for "yes", "not switched on", "cannot" and "not known".
 */
import { ABILITIES_NOT_KNOWN, hasBranchPoints } from '../abilities';
import { faultKindsText } from '../services/servicesWording';
import { SEVERAL_SERVICES, type Target } from '../types';

export const FROM_A_MOMENT = 'Start from a moment';
export const FAULTS = 'Faults';
const YES_FROM_A_MOMENT = 'yes: other seeds can be run from a moment of a trial (experimental)';
const NOT_SWITCHED_ON = 'not switched on for this target: its entry in hairspring.toml has no branch_points = true';
const NONE_CONFIGURED = 'none are configured for this target';
const ONE_PROGRAM = 'no: it runs one program, and faults come between services';
const cannot = (backend: string): string => `no: the ${backend} backend cannot`;

/** Undefined for a server too old to say what its backends can do. */
export function fromMomentText(t: Target): string | undefined {
  if (hasBranchPoints(t)) return YES_FROM_A_MOMENT;
  if (t.dhyve !== undefined) return NOT_SWITCHED_ON;
  if (t.capabilities === null) return ABILITIES_NOT_KNOWN;
  if (t.backend === undefined || t.capabilities === undefined) return undefined;
  return t.capabilities.snapshot_branch ? YES_FROM_A_MOMENT : cannot(t.backend);
}

/** The level a target's faults have, when it says one. "off" still leaves the services that have a level of their own. */
export function levelText(level: string | undefined): string {
  if (level === undefined) return '';
  return level === 'off' ? '; only for services that are named' : `; level ${level}`;
}

export function faultsText(t: Target): string | undefined {
  const kinds = faultKindsText(t.faults);
  if (kinds !== undefined) return `yes: ${kinds}${levelText(t.dhyve?.faults?.level)} (experimental)`;
  if (t.capabilities === null) return ABILITIES_NOT_KNOWN;
  if (t.kind === SEVERAL_SERVICES) return NONE_CONFIGURED;
  if (t.dhyve !== undefined) return ONE_PROGRAM;
  if (t.backend === undefined || t.capabilities === undefined) return undefined;
  return t.capabilities.fault_injection ? NONE_CONFIGURED : cannot(t.backend);
}
