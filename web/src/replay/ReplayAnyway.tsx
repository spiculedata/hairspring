import { ApiError, request } from '../api';
import { GuestText } from '../components/GuestText';
import type { ReplayResult } from '../types';
import './replay.css';

/** The server's code for a replay it refused because the machine, or the software on it that a run depends on, changed since the recording. */
const MACHINE_CHANGED_CODE = 'environment_mismatch';

/** Why the server refused the replay, when that was because the machine changed; undefined for any other error. */
export const machineChangedReason = (e: unknown): string | undefined =>
  e instanceof ApiError && e.code === MACHINE_CHANGED_CODE ? e.message : undefined;

export const replayAnyway = (bundle: string): Promise<ReplayResult> =>
  request<ReplayResult>('/api/replay', { method: 'POST', body: JSON.stringify({ bundle, allow_environment_change: true }) });

/** What the page shows in place of an error when the machine changed: that nothing ran, why, and a way to replay all the same. */
export function ReplayAnyway({ reason, pending, onReplay }: { reason: string; pending: boolean; onReplay: () => void }) {
  return (
    <div className="note" role="group" aria-label="Replay refused">
      <div role="status">
        <p>Nothing was run: this machine, or the software on it, is not as it was when the failure was recorded.</p>
        <p className="muted">
          The server says: <GuestText text={reason} />
        </p>
      </div>
      <p>You can replay it here all the same. If the failure does not come back then, that shows nothing: the change can be the cause.</p>
      <button type="button" className="secondary" aria-disabled={pending} onClick={onReplay}>
        {pending ? 'Replaying…' : 'Replay all the same'}
      </button>
    </div>
  );
}

/** Stands beside the verdict of a replay that ran although the machine or its software changed; nothing for any other. */
export function OtherMachineNote({ replay }: { replay: ReplayResult }) {
  if (replay.environment_changed !== true) return null;
  const warnings = replay.warnings ?? [];
  return (
    <div className="note">
      <p>
        {replay.reproduced
          ? 'The machine, or the software on it, is not as it was when the failure was recorded.'
          : 'The machine, or the software on it, is not as it was when the failure was recorded, so this does not show that the failure is fixed.'}
      </p>
      {warnings.length > 0 && (
        <ul>
          {warnings.map((text, i) => (
            <li key={`${i}-${text}`}>
              <GuestText text={text} />
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
