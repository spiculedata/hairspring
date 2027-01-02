import { Link } from '../components/Layout';
import { isRunId, START_PATH, startPath } from '../router';
import type { Run } from '../types';
import { readRequest } from './request';
import { AGAIN, AGAIN_TARGET_ONLY } from './requestWording';

/** Leads to the start form filled in from the run. The form says why when this run cannot be started again. */
export function AgainLink({ run }: { run: Run }) {
  if (readRequest(run) === undefined || !isRunId(run.id)) return <Link to={startPath(run.target)}>{AGAIN_TARGET_ONLY}</Link>;
  return <Link to={`${START_PATH}?from=${run.id}`}>{AGAIN}</Link>;
}
