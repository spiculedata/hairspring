import { request, requestText, unreadableAnswer } from '../api';
import { isTrialDetail, isTrialPage, type StreamName, type TrialDetailResponse } from './types';

const runBase = (runId: string): string => `/api/runs/${encodeURIComponent(runId)}`;

export const trialUrl = (runId: string, seq: number): string => `${runBase(runId)}/trials/${seq}`;
export const outputUrl = (runId: string, seq: number, stream: StreamName, service = 0): string =>
  `${trialUrl(runId, seq)}/output/${stream}${service === 0 ? '' : `?service=${service}`}`;
/** One trial by its exact seed. The seed is a decimal string the route has already checked. */
export const trialBySeedUrl = (runId: string, seed: string): string => `${runBase(runId)}/trials?seed=${encodeURIComponent(seed)}&limit=1`;

export const trialApi = {
  detail: async (runId: string, seq: number, signal?: AbortSignal): Promise<TrialDetailResponse> => {
    const body = await request<unknown>(trialUrl(runId, seq), { signal });
    if (!isTrialDetail(body)) throw unreadableAnswer('the trial');
    return body;
  },

  /** The sequence number of the trial that ran `seed`, or undefined if the run has no such trial. */
  seqOfSeed: async (runId: string, seed: string, signal?: AbortSignal): Promise<number | undefined> => {
    const body = await request<unknown>(trialBySeedUrl(runId, seed), { signal });
    if (!isTrialPage(body)) throw unreadableAnswer('the trial');
    return body.trials[0]?.seq;
  },

  output: (runId: string, seq: number, stream: StreamName, service = 0, signal?: AbortSignal): Promise<string> =>
    requestText(outputUrl(runId, seq, stream, service), { signal }),
};
