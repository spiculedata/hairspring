/** What a run was asked for, as the server stored it. */
import type { Run } from './types';

export const isObject = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);

/** The stored request; empty when the server did not send one that can be read. */
export function runConfig(run: Pick<Run, 'config_json'>): Record<string, unknown> {
  try {
    const config: unknown = JSON.parse(run.config_json ?? '');
    return isObject(config) ? config : {};
  } catch {
    return {};
  }
}

/** Whether the run is one seed of a target with faults that was run again with none of them. */
export const ranWithoutFaults = (run: Pick<Run, 'config_json'>): boolean => runConfig(run).without_faults === true;
