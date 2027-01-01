import { describe, expect, it } from 'vitest';
import { planned, events } from '../timeline/fixtures';
import type { Target } from '../types';
import { SHOP_SERVICES } from './experimentFixtures';
import { choicesOf, servicesOf } from './serviceChoice';

const shop = (services: unknown): Target => ({ name: 'shop', kind: 'compose', description: '', services }) as unknown as Target;
const services = servicesOf(shop(SHOP_SERVICES));

describe('servicesOf', () => {
  it('reads the services in the order of the project', () => {
    expect(services.map((s) => s.name)).toEqual(['migrate', 'db', 'web', 'check']);
  });

  it.each([[undefined], [null], ['db'], [[]], [[{ name: 7 }, null, { name: '' }]]])('has none in %j', (list) => {
    expect(servicesOf(shop(list))).toEqual([]);
  });

  it('keeps a service whose waits cannot be read', () => {
    expect(servicesOf(shop([{ name: 'db', after: 'x' }, { name: 'web', after: [null, { service: 'db', until: 'later' }] }])).map((s) => s.name)).toEqual(['db', 'web']);
  });
});

describe('choicesOf', () => {
  const standing = (trial: Parameters<typeof choicesOf>[1]) => Object.fromEntries(choicesOf(services, trial).map((c) => [c.name, c.standing]));

  it('tells one that had ended before every moment from one that ended at some time of the trial', () => {
    const ends = [{ name: 'migrate', code: 0 }, { name: 'web', signal: 9 }, { name: 'check', code: 1 }];
    expect(standing({ ends })).toEqual({
      migrate: { kind: 'before', end: { code: 0 } },
      db: { kind: 'none' },
      web: { kind: 'during', end: { signal: 9 } },
      // Its end is the end of the trial, which every moment comes before.
      check: { kind: 'test' },
    });
  });

  it.each([[undefined], ['x'], [[{ name: 'migrate' }, null, { name: 'web', code: 'x' }]]])('says of no service that it ended when the trial has %j', (ends) => {
    expect(standing({ ends })).toEqual({ migrate: { kind: 'none' }, db: { kind: 'none' }, web: { kind: 'none' }, check: { kind: 'test' } });
  });

  it('tells one that a fault killed, which is not started again, from one that was restarted', () => {
    const faults = { window_ns: 1e9, planned: [planned(1, 'kill', 'db', 1, 0), planned(2, 'restart', 'web', 1, 5)] };
    const list = events([[0, 'start', 'check'], [1, 'kill', 'db', { fault: 1, detail: 'on:9' }], [1, 'kill', 'web', { fault: 2, detail: 'on:9' }], [6, 'start', 'web', { fault: 2, detail: 'off:2' }]]);
    expect(standing({ ends: [], events: list, faults })).toMatchObject({ db: { kind: 'killed' }, web: { kind: 'none' } });
  });

  it('marks the test', () => {
    expect(choicesOf(services, {}).filter((c) => c.standing.kind === 'test').map((c) => c.name)).toEqual(['check']);
  });
});
