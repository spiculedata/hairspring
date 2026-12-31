import { describe, expect, it } from 'vitest';
import { events, planned, SHOP_EVENTS, SHOP_PLAN } from './fixtures';
import { atTheEnd, becameOf, ownEnds, percent, seconds, stepOf, tickDigits, ticksOf, timelineOf } from './model';
import { isFaultPlan, isTrialEvents } from './types';

const lane = (t: ReturnType<typeof timelineOf>, service: string) => t.lanes.find((l) => l.service === service);

describe('timelineOf', () => {
  it('has a lane for each service, the test first, and the faults on theirs', () => {
    const t = timelineOf(SHOP_EVENTS, SHOP_PLAN, ['web', 'orders', 'queue', 'db']);
    expect(t.lanes.map((l) => l.service)).toEqual(['tests', 'web', 'orders', 'queue', 'db']);
    expect(lane(t, 'queue')?.faults).toMatchObject([{ number: 1, kind: 'cut', from: 1.2e9, to: 2.05e9 }, { number: 3, kind: 'pause' }]);
    expect(t).toMatchObject({ carriedOut: 3, planned: 3, last: 6.31e9, quiet: [{ from: 5e9 }] });
    expect(atTheEnd(t)).toEqual({ active: [], killed: [], since: 6.31e9 - 4.7e9 });
  });

  it('keeps a fault without an end open, and does not count one that was left out', () => {
    const list = events([[0, 'start', 'a'], [5, 'pause', 'b', { fault: 1, detail: 'on:1' }], [6, 'cut', 'c', { network: 'n', fault: 2, detail: 'skip:2' }], [9, 'healthy', 'a']]);
    const t = timelineOf(list, { window_ns: 1, planned: [planned(1, 'pause', 'b', 5, 5), planned(2, 'cut', 'c', 6, 1, 'n'), planned(4, 'cut', 'd', 9, 9, 'n')] }, []);
    expect(t).toMatchObject({ carriedOut: 1, planned: 3 });
    expect(atTheEnd(t).active.map((f) => f.number)).toEqual([1]);
    expect(t.lanes.map((l) => l.service)).toEqual(['a', 'b', 'c', 'd']);
  });

  it('draws a service that ended by itself as away until it is started again', () => {
    const t = timelineOf(events([[0, 'start', 'a'], [2, 'end', 'db', { detail: '1' }], [4, 'start', 'db'], [6, 'end', 'db', { detail: '1' }]]), undefined, []);
    expect(lane(t, 'db')?.away).toEqual([{ from: 2e6, to: 4e6 }, { from: 6e6 }]);
    expect(t.planned).toBeUndefined();
  });

  it('is not upset by an end without a beginning, or by no events', () => {
    const t = timelineOf(events([[1, 'heal', 'a', { fault: 9, detail: 'off:9' }]]), undefined, []);
    expect(t.carriedOut).toBe(0);
    expect(timelineOf({ list: [], lost: 0 }, undefined, []).end).toBe(1);
  });
});

describe('how a service ended', () => {
  it('is the code of its last end by itself, until something starts it again', () => {
    const list = events([[0, 'start', 'test'], [2, 'end', 'db', { detail: '1' }], [3, 'end', 'web', { detail: '137' }], [4, 'start', 'db', { fault: 1, detail: 'off:1' }], [5, 'stop', 'queue', { fault: 2, detail: 'on:2' }]]);
    expect([...ownEnds(list)]).toEqual([['web', '137']]);
  });

  it('is there without a code when the event has none that can be read', () => {
    expect([...ownEnds(events([[1, 'end', 'db']]))]).toEqual([['db', undefined]]);
  });
});

describe('a kill', () => {
  it('is for good, so it is not a fault that never ended', () => {
    const list = events([[0, 'start', 'test'], [5, 'stop', 'db', { fault: 1, detail: 'on:1' }], [9, 'healthy', 'web']]);
    const t = timelineOf(list, { window_ns: 1, planned: [planned(1, 'kill', 'db', 5, 0)] }, []);
    expect(atTheEnd(t)).toEqual({ active: [], killed: [expect.objectContaining({ number: 1 })], since: undefined });
  });
});

describe('what became of a planned fault', () => {
  const pause = planned(1, 'pause', 'b', 5, 5);
  const plan = [pause, planned(2, 'cut', 'c', 6, 1, 'n'), planned(3, 'pause', 'b', 90, 5), planned(4, 'kill', 'd', 7, 0)];
  const list = events([
    [5, 'pause', 'b', { fault: 1, detail: 'on:1' }], [6, 'cut', 'c', { network: 'n', fault: 2, detail: 'skip:2' }], [7, 'stop', 'd', { fault: 4, detail: 'on:4' }],
  ]);
  const all = (e: Parameters<typeof becameOf>[1]) => plan.map((f) => becameOf(f, e).kind);

  it('is told apart by its events, and is not known where some were lost', () => {
    expect(all(list)).toEqual(['on', 'skipped', 'unmet', 'killed']);
    expect(all({ ...list, lost: 1 })).toEqual(['lost', 'skipped', 'lost', 'lost']);
    expect(all(undefined)).toEqual(['unkept', 'unkept', 'unkept', 'unkept']);
    const over = events([[5, 'pause', 'b', { fault: 1, detail: 'on:1' }], [9, 'resume', 'b', { fault: 1, detail: 'off:1' }]], 3);
    expect(becameOf(pause, over)).toEqual({ kind: 'over', at: 9e6 });
  });
});

describe('a fault of the whole machine', () => {
  it('is on no lane of a service, and counts at the end', () => {
    const t = timelineOf(events([[0, 'start', 'a'], [5, 'clock', undefined, { fault: 1, detail: 'on:1' }]]), undefined, []);
    expect(t.lanes.map((l) => l.service)).toEqual(['a']);
    expect(t.machine).toMatchObject([{ number: 1, kind: 'clock', from: 5e6 }]);
    expect(atTheEnd(t).active.map((f) => f.number)).toEqual([1]);
  });
});

describe('the axis', () => {
  it('has round steps, at most eight', () => {
    expect(ticksOf(6.31e9).map((t) => t / 1e9)).toEqual([0, 1, 2, 3, 4, 5, 6]);
    for (const end of [1, 17, 999, 1.2e6, 3.3e9, 6e11]) expect(ticksOf(end).length).toBeLessThanOrEqual(9);
    expect(seconds(1.5e9, tickDigits(5e8))).toBe('1.5 s');
    expect(seconds(1_204_999_999)).toBe('1.204 s'); // cut, as the command line prints it
    expect(tickDigits(1e9)).toBe(0);
    expect(percent(20, 10)).toBe(100);
  });
});

describe('what the server sends', () => {
  it('is checked before it is drawn', () => {
    expect(isTrialEvents(SHOP_EVENTS) && isFaultPlan(SHOP_PLAN)).toBe(true);
    expect(isTrialEvents({ list: [{ seq: 1, at_ns: '0', kind: 'go' }], lost: 0 })).toBe(false);
    expect(isTrialEvents({ list: [] })).toBe(false);
    expect(isFaultPlan({ window_ns: 1, planned: [{ number: 1 }] })).toBe(false);
  });

  it('takes a fault with an unknown detail as its beginning', () => {
    expect(stepOf({ seq: 1, at_ns: 0, kind: 'cut', fault: 1 })).toBe('begins');
    expect(stepOf({ seq: 1, at_ns: 0, kind: 'go' })).toBeUndefined();
  });
});
