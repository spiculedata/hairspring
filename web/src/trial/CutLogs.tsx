import { GuestText } from '../components/GuestText';
import { seconds } from '../timeline/model';
import { LOG_CUT_AFTER, TEST_SERVICE } from '../wording';
import type { TrialDetailResponse } from './types';

/** Whose log was cut, and from when. Shown whichever service is chosen, because the trial's answer stands beside it. */
export function CutLogs({ detail }: { detail: TrialDetailResponse }) {
  const rows = [
    { service: 0, name: undefined, at: detail.output_cut_at_ns },
    ...(detail.output_services ?? []).map((s) => ({ service: s.service, name: s.guest.name, at: s.output_cut_at_ns })),
  ];
  return rows.map(
    ({ service, name, at }) =>
      at !== undefined && (
        <p key={service} className="note cut-logs">
          The log of {name === undefined ? `the ${TEST_SERVICE.toLowerCase()}` : <GuestText text={name} max={128} expandable={false} />} was cut at{' '}
          {seconds(at)} of the test. {LOG_CUT_AFTER}
        </p>
      ),
  );
}
