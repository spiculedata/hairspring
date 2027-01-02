import { describe, expect, it } from 'vitest';
import { failureText, headline } from './failureText';

const WORD = 'reproduced';

describe('failureText', () => {
  it('puts what failed first, and says what the count of reruns counts', () => {
    const what = "always 'orders.paid_once' was false 1 time(s) (proc p1, thread t1, ordinal 1): orders paid_once";
    expect(failureText(`property violated at sched-seed 3 (${what}); ${WORD} 3/3`)).toEqual({ what, how: 'Seed 3. It failed in the same way, with the same standard output, in 3 of 3 reruns.', reruns: { same: 3, of: 3 }, saysMore: false });
  });

  it('never says that the other reruns did not fail, as they can have failed with other output', () => {
    const t = failureText(`property violated at sched-seed 18446744073709551615 (exit code 1); ${WORD} 0/3 - not reproducible: the program or its environment is non-deterministic under hermit`);
    expect(t.what).toBe('exit code 1');
    expect(t.saysMore).toBe(true);
    expect(t.how).toBe('Seed 18446744073709551615. It failed in the same way, with the same standard output, in 0 of 3 reruns - not reproducible: the program or its environment is non-deterministic under hermit. The rest did not fail, failed differently or gave no answer.');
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

describe('headline', () => {
  const at = '(proc main, thread writer#1, ordinal 2301)';
  it.each([
    [`always 'orders.paid_once' was false 1 time(s) ${at}: an order is paid once`, 'orders.paid_once did not hold: an order is paid once'],
    ["always 'a.b' was false 12 time(s)", 'a.b did not hold'],
    [`unreachable 'pay.twice' was reached 2 time(s) ${at}: paid twice`, 'pay.twice was reached, and should not be: paid twice'],
    ["always 'x' has conflicting declarations 1 time(s)", "always 'x' has conflicting declarations 1 time(s)"],
    ['service web ended with code 3: "no space"', 'service web ended with code 3: "no space"'],
    ['', ''],
  ])('of %s', (text, want) => expect(headline(text)).toBe(want));
});
