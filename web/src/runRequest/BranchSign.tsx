import type { Run } from '../types';
import { readRequest } from './request';
import { branchOfText, IS_A_BRANCH } from './requestWording';

/** One short line in a list that says a run is a branch, and of what; nothing for any other run. */
export function BranchSign({ run }: { run: Run }) {
  const request = readRequest(run);
  if (request?.kind !== 'from-a-moment') return null;
  return <span className="muted branch-sign">{request.from === undefined ? IS_A_BRANCH : branchOfText(request.from.trial, request.from.runId)}</span>;
}
