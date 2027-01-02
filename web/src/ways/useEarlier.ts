import { useEffect, useRef, useState } from 'react';
import { ApiError } from '../api';
import { usePolling } from '../usePolling';
import { earlierApi, type EarlierWays } from './earlierApi';

const REFRESH_MS = 30_000;
/** While earlier runs are left to look at, and after a failure: each answer goes on with them. */
const GO_ON_MS = 3_000;
/** Arrow keys on the list choose each run on the way, and the server answers only a few requests at once. */
export const SETTLE_MS = 400;
const BAD_REQUEST = 400;

/** An answer with the choice it was asked for. Without `ways`, the server refused the run that was chosen. */
interface Answer {
  readonly asked: string | undefined;
  readonly ways?: EarlierWays;
}

export interface EarlierModel {
  /** What the earlier runs say of each way, which no choice changes. Kept while another comparison is loaded. */
  readonly marks: EarlierWays | undefined;
  /** Undefined until the answer for the run that is chosen now is there. */
  readonly data: EarlierWays | undefined;
  /** The run that is chosen cannot be compared with, and asking again does not help. */
  readonly refused: boolean;
  readonly error: string | undefined;
  readonly networkError: boolean;
  /** The server does not have this answer. */
  readonly notFound: boolean;
  readonly chosen: string | undefined;
  /** Somebody made a choice on this page. */
  readonly hasChosen: boolean;
  readonly choose: (runId: string | undefined) => void;
}

async function ask(runId: string, asked: string | undefined): Promise<Answer> {
  try {
    return { asked, ways: await earlierApi.earlier(runId, asked) };
  } catch (e) {
    if (asked !== undefined && e instanceof ApiError && e.status === BAD_REQUEST) return { asked };
    throw e;
  }
}

/** The marks without what they say of a run that is no longer the one compared with. */
const withoutCompared = (e: EarlierWays): EarlierWays => ({ ...e, ways: e.ways.map((w) => ({ ...w, in_compared: null })) });

/** The run beside the earlier ones of its target, and which of them it is compared with. */
export function useEarlier(runId: string, live: boolean): EarlierModel {
  const [chosen, setChosen] = useState<string>();
  const [hasChosen, setHasChosen] = useState(false);
  const [asked, setAsked] = useState<string>();
  const [goOn, setGoOn] = useState(false);
  const [marks, setMarks] = useState<EarlierWays>();
  const failedFor = useRef<string | undefined>(undefined);
  const answer = usePolling(
    () =>
      ask(runId, asked).catch((e: unknown) => {
        failedFor.current = asked;
        throw e;
      }),
    live && !goOn ? REFRESH_MS : GO_ON_MS,
    (a) => a.ways === undefined || (!live && !a.ways.earlier.goes_on),
  );
  const { data, reload } = answer;
  const ways = data?.ways;
  useEffect(() => {
    if (ways === undefined) return;
    setMarks(ways);
    setGoOn(ways.earlier.goes_on);
  }, [ways]);
  useEffect(() => {
    if (asked === chosen) return undefined;
    const timer = setTimeout(() => {
      setAsked(chosen);
      reload();
    }, SETTLE_MS);
    return () => clearTimeout(timer);
  }, [asked, chosen, reload]);
  const isForChosen = data !== undefined && data.asked === chosen;
  const isErrorForChosen = asked === chosen && failedFor.current === chosen;
  return {
    marks: isForChosen && ways !== undefined ? ways : marks && withoutCompared(marks),
    data: isForChosen ? ways : undefined,
    refused: isForChosen && ways === undefined,
    error: isErrorForChosen ? answer.error : undefined,
    networkError: answer.networkError,
    notFound: answer.notFound,
    chosen,
    hasChosen,
    choose: (id) => {
      setHasChosen(true);
      setChosen(id);
    },
  };
}
