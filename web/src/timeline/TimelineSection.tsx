import { Fragment } from 'react';
import { GuestText } from '../components/GuestText';
import { ScrollRegion } from '../components/ScrollRegion';
import { becameOf, neverAsked, quietTimes, seconds, timelineOf } from './model';
import './timeline.css';
import { TimelineChart } from './TimelineChart';
import * as w from './timelineWording';
import type { FaultPlan, PlannedFault, TrialEvent, TrialEvents } from './types';

const NAME_CHARS = 128;
const DETAIL_CHARS = 200;
const TABLE_MAX_HEIGHT = 480;

const Name = ({ text }: { text: string }) => <GuestText text={text} max={NAME_CHARS} expandable={false} />;

function Row({ event: e }: { event: TrialEvent }) {
  const name = w.eventName(e);
  const detail = w.ownDetail(e);
  return (
    <tr>
      <td className="num">{seconds(e.at_ns)}</td>
      <td>{name ?? <Name text={e.kind} />}</td>
      <td>{e.service === undefined ? w.NONE : <Name text={e.service} />}</td>
      <td>{w.faultCell(e)}</td>
      <td>
        {e.network !== undefined && (
          <>
            {'network '}
            <Name text={e.network} />{' '}
          </>
        )}
        {w.isExitCode(e) && 'exit code '}
        {detail !== undefined && <GuestText text={detail} max={DETAIL_CHARS} expandable={false} />}
      </td>
    </tr>
  );
}

const Names = ({ of }: { of: readonly string[] }) => (
  <>
    {of.map((name, i) => (
      <Fragment key={name}>
        {i > 0 && ', '}
        <Name text={name} />
      </Fragment>
    ))}
  </>
);

function Whom({ fault: f }: { fault: PlannedFault }) {
  if (f.groups === undefined) return f.service === undefined ? w.MACHINE : <Name text={f.service} />;
  return (
    <>
      <Names of={f.groups[0]} />
      {' from '}
      <Names of={f.groups[1]} />
    </>
  );
}

function PlanTable({ plan, events }: { plan: FaultPlan; events: TrialEvents | undefined }) {
  const quiet = quietTimes(events);
  return (
    <details>
      <summary>{w.planSummary(plan.planned.length)}</summary>
      <p>{w.windowText(plan)}</p>
      {quiet.length > 0 && <p>{w.quietText(quiet, events?.lost ?? 0)}</p>}
      <ScrollRegion label={`${w.PLAN_LABEL}, scrollable`} hint={w.TABLE_HINT} maxHeight={TABLE_MAX_HEIGHT}>
        <table aria-label={w.PLAN_LABEL}>
          <thead>
            <tr>
              <th scope="col">Fault</th>
              <th scope="col">Planned to</th>
              <th scope="col">Service</th>
              <th scope="col">At</th>
              <th scope="col">Length</th>
              <th scope="col">Strength</th>
              <th scope="col">What became of it</th>
            </tr>
          </thead>
          <tbody>
            {plan.planned.map((f) => (
              <tr key={f.number}>
                <td>{f.number}</td>
                <td>{w.faultPlanned(f.kind) ?? <Name text={f.kind} />}</td>
                <td>
                  <Whom fault={f} />
                  {f.network !== undefined && (
                    <>
                      {' on '}
                      <Name text={f.network} />
                    </>
                  )}
                </td>
                <td className="num">{seconds(f.start_ns)}</td>
                <td className="num">{f.kind === 'kill' ? w.NONE : seconds(f.length_ns)}</td>
                <td>{w.strengthText(f) ?? w.NONE}</td>
                <td>{w.becameText(becameOf(f, events, plan))}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </ScrollRegion>
    </details>
  );
}

function EventTable({ events }: { events: TrialEvents }) {
  const n = events.list.length;
  return (
    <details>
      <summary>{events.lost > 0 ? w.keptSummary(n) : w.tableSummary(n)}</summary>
      <ScrollRegion label={`${w.TABLE_LABEL}, scrollable`} hint={w.TABLE_HINT} maxHeight={TABLE_MAX_HEIGHT}>
        <table aria-label={w.TABLE_LABEL}>
          <thead>
            <tr>
              <th scope="col">Time</th>
              <th scope="col">Event</th>
              <th scope="col">Service</th>
              <th scope="col">Fault</th>
              <th scope="col">Detail</th>
            </tr>
          </thead>
          <tbody>
            {events.list.map((e) => (
              <Row key={e.seq} event={e} />
            ))}
          </tbody>
        </table>
      </ScrollRegion>
    </details>
  );
}

export interface Happenings {
  readonly events?: TrialEvents;
  readonly faults?: FaultPlan;
}

export const hasHappenings = (h: Happenings): boolean => (h.events?.list.length ?? 0) > 0 || (h.faults?.planned.length ?? 0) > 0;

/**
 * What happened to the services of a trial, as the guest reported it, and what was done to them. Left out for a trial that has
 * none of it. No verdict rests on any of this.
 */
export function TimelineSection({ events, faults, services }: Happenings & { services: readonly string[] }) {
  if (!hasHappenings({ events, faults })) return null;
  const isPlanned = faults !== undefined && faults.planned.length > 0;
  const drawn = events !== undefined && events.list.length > 0;
  const t = timelineOf(events ?? { list: [], lost: 0 }, faults, services);
  const end = drawn ? w.endText(t, events.lost) : undefined;
  return (
    <section aria-labelledby="timeline-title" className="timeline-section">
      <h2 id="timeline-title" tabIndex={-1}>{w.TITLE}</h2>
      {drawn ? (
        <>
          <p>
            {neverAsked(faults, events) ? w.NEVER_ASKED : w.carriedOutText(t)}
            {end !== undefined && ` ${end}`}
          </p>
          {t.lanes.length + t.machine.length > 0 && (
            <>
              <TimelineChart timeline={t} />
              <p className="muted">{w.KEY}</p>
            </>
          )}
          {events.lost > 0 && <p className="note">{w.lostText(events.lost)}</p>}
          {isPlanned && <PlanTable plan={faults} events={events} />}
          <EventTable events={events} />
        </>
      ) : (
        isPlanned && (
          <>
            <p className="muted">{w.NOT_KEPT}</p>
            <PlanTable plan={faults} events={undefined} />
          </>
        )
      )}
    </section>
  );
}
