import type { FaultPlan, PlannedFault, TrialEvent, TrialEvents } from './types';

const MS = 1e6;

/** Events from `[milliseconds, kind, service, rest]`, numbered in order. */
export const events = (rows: readonly (readonly [number, string, string?, Partial<TrialEvent>?])[], lost = 0): TrialEvents => ({
  list: rows.map(([ms, kind, service, rest], i) => ({ seq: i + 1, at_ns: ms * MS, kind, ...(service === undefined ? {} : { service }), ...rest })),
  lost,
});

export const planned = (number: number, kind: string, service: string, fromMs: number, lengthMs: number, network?: string): PlannedFault => ({
  number, kind, service, start_ns: fromMs * MS, length_ns: lengthMs * MS, ...(network === undefined ? {} : { network }),
});

/** The shop of the design: three faults, all carried out and over before the last event. */
export const SHOP_PLAN: FaultPlan = {
  window_ns: 5000 * MS,
  planned: [planned(1, 'cut', 'queue', 1200, 850, 'back'), planned(2, 'delay', 'orders', 2600, 800, 'back'), planned(3, 'pause', 'queue', 3900, 800)],
};

export const SHOP_EVENTS: TrialEvents = events([
  [0, 'start', 'tests'],
  [0.01, 'go'],
  [1200, 'cut', 'queue', { network: 'back', fault: 1, detail: 'on:1' }],
  [2050, 'heal', 'queue', { network: 'back', fault: 1, detail: 'off:1' }],
  [2600, 'delay', 'orders', { network: 'back', fault: 2, detail: 'on:2' }],
  [3400, 'delay', 'orders', { network: 'back', fault: 2, detail: 'off:2' }],
  [3900, 'pause', 'queue', { fault: 3, detail: 'on:3' }],
  [4700, 'resume', 'queue', { fault: 3, detail: 'off:3' }],
  [5000, 'over'],
  [6310, 'healthy', 'queue'],
]);
