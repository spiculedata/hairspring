import { useEffect } from 'react';
import { api } from '../api';
import {
  LADDER_HEADING, NO_ANSWER_KEEPS_TEXT, NO_ANSWER_TEXT, NO_CHECKS_HINT, NO_CHECKS_HINT_SLOW, NO_CHECKS_TEXT, noChecksCommand,
} from '../confirmationWording';
import { Term } from '../glossary/Term';
import { usePolling } from '../usePolling';
import { CheckTable } from './CheckTable';
import { ConfirmationLadder } from './ConfirmationLadder';
import { ConfirmRun } from './ConfirmRun';
import { Loading, LoadFailed } from './Notices';
import { UpdatedAt } from './UpdatedAt';

const POLL_MS = 30_000;

/**
 * The confirmation section of a failure page: where the failure stands and the checks that say so, from
 * `GET /api/failures/{id}/checks` only. It reads and shows; it starts nothing itself (`ConfirmRun` does, for a caller the
 * server allows). A failed load names what was loading and
 * why, and is never shown as "no checks". `refusal` says why this failure's backend has no checks to run; the command and
 * the button are then left out. `wallSecs` is the backend's own time limit, when it states one. `onFinding` is told where the
 * failure stands, each time that changes.
 */
export function FailureConfirmation({ failureId, refusal, wallSecs, onFinding }: { failureId: string; refusal?: string; wallSecs?: number; onFinding?: (finding: string) => void }) {
  const checks = usePolling(() => api.failureChecks(failureId), POLL_MS);
  const data = checks.data;
  const finding = data?.finding;
  useEffect(() => {
    if (finding !== undefined) onFinding?.(finding);
  }, [finding, onFinding]);
  if (data === undefined) {
    return checks.error === undefined ? (
      <Loading what="confirmation checks" />
    ) : (
      <LoadFailed what="the confirmation checks" message={checks.error} network={checks.networkError} retries={!checks.notFound} />
    );
  }
  const noAnswer = data.latest_without_answer !== undefined && data.latest_without_answer !== null;
  // With no checks to run and none stored, there is nothing to climb: the reason stands alone, and no ladder is drawn.
  if (refusal !== undefined && data.checks.length === 0) {
    return (
      <section aria-labelledby="confirmation-heading">
        <Term term="confirmation" heading={{ id: 'confirmation-heading' }}>
          {LADDER_HEADING}
        </Term>
        <p>{refusal}</p>
      </section>
    );
  }
  return (
    <>
      {checks.error !== undefined && <LoadFailed what="the confirmation checks" message={checks.error} network={checks.networkError} retries={!checks.notFound} />}
      <ConfirmationLadder finding={data.finding} environmentPinned={data.environment_pinned} />
      {noAnswer && (
        <p role="note">
          {NO_ANSWER_TEXT}
          {data.confirmation_id !== null && data.confirmation_id !== data.latest_without_answer && ` ${NO_ANSWER_KEEPS_TEXT}`}
        </p>
      )}
      {refusal === undefined && <ConfirmRun failureId={failureId} wallSecs={wallSecs} onFinished={checks.reload} />}
      {data.checks.length === 0 ? (
        <>
          <p>{NO_CHECKS_TEXT}</p>
          <p className="muted">{wallSecs === undefined ? NO_CHECKS_HINT : NO_CHECKS_HINT_SLOW}</p>
          <pre className="state">{noChecksCommand(failureId)}</pre>
        </>
      ) : (
        <CheckTable checks={data.checks} confirmationId={data.confirmation_id} />
      )}
      <UpdatedAt at={checks.updatedAt} />
    </>
  );
}
