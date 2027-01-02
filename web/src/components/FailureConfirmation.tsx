import { useEffect, useRef } from 'react';
import { api } from '../api';
import {
  checksLinkText, COMMAND_SUMMARY, LADDER_HEADING, NO_ANSWER_KEEPS_TEXT, NO_ANSWER_TEXT, NO_CHECKS_HINT, NO_CHECKS_HINT_SLOW, NO_CHECKS_TEXT, noChecksCommand,
} from '../confirmationWording';
import { Term } from '../glossary/Term';
import type { FailureChecks } from '../types';
import { usePolling, type Polled } from '../usePolling';
import { ConfirmationLadder } from './ConfirmationLadder';
import { ConfirmRun } from './ConfirmRun';
import { Loading, LoadFailed } from './Notices';
import { UpdatedAt } from './UpdatedAt';

const POLL_MS = 30_000;

export type StoredChecks = Polled<FailureChecks | undefined>;

/** The stored checks of a failure, and where they put it. It asks nothing while there is no failure to ask about. */
export function useFailureChecks(failureId: string | undefined): StoredChecks {
  const checks = usePolling(
    () => (failureId === undefined ? Promise.resolve(undefined) : api.failureChecks(failureId)),
    POLL_MS,
    (data) => data === undefined,
  );
  const asked = useRef(failureId);
  const { reload } = checks;
  useEffect(() => {
    if (asked.current === failureId) return;
    asked.current = failureId;
    reload();
  }, [failureId, reload]);
  return checks;
}

interface Props {
  readonly failureId: string;
  readonly checks: StoredChecks;
  /** Why this failure's backend has no checks to run; the command and the button are then left out. */
  readonly refusal?: string;
  /** The backend's own time limit, when it states one. */
  readonly wallSecs?: number;
}

/**
 * Where a failure stands, from `GET /api/failures/{id}/checks` only, and the way to more checks. It reads and shows; it starts
 * nothing itself (`ConfirmRun` does, for a caller the server allows). A failed load names what was loading and why, and is never
 * shown as "no checks". The checks themselves are a table, which needs the width of the page and stands apart (`CheckTable`).
 */
export function FailureConfirmation({ failureId, checks, refusal, wallSecs }: Props) {
  const data = checks.data;
  const failed = checks.error !== undefined && (
    <LoadFailed what="the confirmation checks" message={checks.error} network={checks.networkError} retries={!checks.notFound} />
  );
  if (data === undefined) return failed === false ? <Loading what="confirmation checks" /> : failed;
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
    <div className="confirmation">
      {failed}
      <ConfirmationLadder finding={data.finding} environmentPinned={data.environment_pinned} />
      {noAnswer && (
        <p role="note">
          {NO_ANSWER_TEXT}
          {data.confirmation_id !== null && data.confirmation_id !== data.latest_without_answer && ` ${NO_ANSWER_KEEPS_TEXT}`}
        </p>
      )}
      {data.checks.length === 0 ? <p>{NO_CHECKS_TEXT}</p> : <p><a href="#checks-heading">{checksLinkText(data.checks.length)}</a></p>}
      {refusal === undefined && <ConfirmRun failureId={failureId} wallSecs={wallSecs} onFinished={checks.reload} />}
      {data.checks.length === 0 && (
        <details>
          <summary>{COMMAND_SUMMARY}</summary>
          <p className="muted">{wallSecs === undefined ? NO_CHECKS_HINT : NO_CHECKS_HINT_SLOW}</p>
          <pre className="log-wrap">{noChecksCommand(failureId)}</pre>
        </details>
      )}
      <UpdatedAt at={checks.updatedAt} />
    </div>
  );
}
