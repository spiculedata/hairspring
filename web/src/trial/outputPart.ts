import type { OutputPart, TrialDetailResponse } from './types';

const NOTHING: OutputPart = { output_streams: [], output_omitted_bytes: { stdout: 0, stderr: 0 } };

/** What a trial kept of one service's output, by its number: 0 is the test service, or the only program. */
export function outputPart(detail: TrialDetailResponse, service: number): OutputPart {
  return service === 0 ? detail : (detail.output_services?.find((s) => s.service === service) ?? NOTHING);
}
