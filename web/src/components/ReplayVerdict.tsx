import type { ReplayAnswer } from '../statusMap';
import type { ReplayResult } from '../types';
import { REPLAY_CAVEAT, REPLAY_NO_ANSWER_CAVEAT, REPLAY_OTHERWISE_CAVEAT } from '../wording';
import { GuestText } from './GuestText';
import { StatusBadge } from './StatusBadge';

type Replay = Pick<ReplayResult, 'reproduced' | 'inconclusive' | 'other_failure'>;

const CAVEATS: Readonly<Record<ReplayAnswer, string>> = {
  failedAgain: REPLAY_CAVEAT,
  didNotFail: REPLAY_CAVEAT,
  failedOtherwise: REPLAY_OTHERWISE_CAVEAT,
  noAnswer: REPLAY_NO_ANSWER_CAVEAT,
};

/** The server sets `inconclusive` with `other_failure`, for a reader that knows only the first, so the second is asked first. */
function answerOf(r: Replay): ReplayAnswer {
  if (r.reproduced) return 'failedAgain';
  if (r.other_failure !== undefined) return 'failedOtherwise';
  return r.inconclusive === undefined ? 'didNotFail' : 'noAnswer';
}

/**
 * The result of replaying a bundle once: the badge, why there is no plain answer when there is none, and what the result
 * does not show. The server's confirmation checks are the only place a failure is called confirmed. The caveat is in the
 * neutral text colour, so it does not read as part of the verdict. The reason can quote the program under test.
 */
export function ReplayVerdict({ replay }: { replay: Replay }) {
  const answer = answerOf(replay);
  const reason = replay.reproduced ? undefined : (replay.other_failure ?? replay.inconclusive);
  return (
    <div role="status">
      <p>
        <StatusBadge kind="replay" answer={answer} />
      </p>
      {reason !== undefined && (
        <p>
          <GuestText text={reason} />
        </p>
      )}
      <p className="muted">{CAVEATS[answer]}</p>
    </div>
  );
}
