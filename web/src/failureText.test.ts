import { describe, expect, it } from 'vitest';
import { failureText } from './failureText';

const WORD = 'reproduced';

describe('failureText', () => {
  it('puts what failed first, and says what the count of reruns counts', () => {
    const what = "always 'orders.paid_once' was false 1 time(s) (proc p1, thread t1, ordinal 1): orders paid_once";
    expect(failureText(`property violated at sched-seed 3 (${what}); ${WORD} 3/3`)).toEqual({
      what,
      how: 'Seed 3. It failed in the same way, with the same standard output, in 3 of 3 reruns.',
      reruns: { same: 3, of: 3 },
    });
  });

  it('never says that the other reruns did not fail, as they can have failed with other output', () => {
    const t = failureText(`property violated at sched-seed 18446744073709551615 (exit code 1); ${WORD} 0/3 - not reproducible: the program or its environment is non-deterministic under hermit`);
    expect(t.what).toBe('exit code 1');
    expect(t.how).toBe(
      'Seed 18446744073709551615. It failed in the same way, with the same standard output, in 0 of 3 reruns' +
        ' - not reproducible: the program or its environment is non-deterministic under hermit.' +
        ' The rest did not fail, failed differently or gave no answer.',
    );
  });

  it('still says that it was a deadlock', () => {
    expect(failureText(`deadlock at sched-seed 7 (no progress); ${WORD} 2/3`).what).toBe('deadlock: no progress');
  });

  it('takes the last frame, so a program cannot end its own text early', () => {
    expect(failureText(`property violated at sched-seed 1 (a); ${WORD} 9/9 (b); ${WORD} 1/3`).what).toBe(`a); ${WORD} 9/9 (b`);
  });

  it('leaves any other message as it is', () => {
    for (const m of ['order 17 was paid twice', '', 'property violated at step 4', `x ${WORD} 3/3`]) expect(failureText(m)).toEqual({ what: m, how: undefined, reruns: undefined });
  });
});
