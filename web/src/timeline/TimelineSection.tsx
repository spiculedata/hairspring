import { GuestText } from '../components/GuestText';
import { ScrollRegion } from '../components/ScrollRegion';
import { seconds, timelineOf } from './model';
import './timeline.css';
import { TimelineChart } from './TimelineChart';
import * as w from './timelineWording';
import type { FaultPlan, ServiceEnd, TrialEvent, TrialEvents } from './types';

const NAME_CHARS = 128;
const DETAIL_CHARS = 200;
const TABLE_MAX_HEIGHT = 480;
/** A longer table starts closed: the drawing and the sentences come first. */
const OPEN_ROWS = 20;

const Name = ({ text }: { text: string }) => <GuestText text={text} max={NAME_CHARS} expandable={false} />;

function Row({ event: e }: { event: TrialEvent }) {
  const name = w.eventName(e);
  const detail = w.ownDetail(e);
  return (
    <tr>
      <td className="num">{seconds(e.at_ns)}</td>
      <td>{name ?? <Name text={e.kind} />}</td>
      <td>{e.service === undefined ? '–' : <Name text={e.service} />}</td>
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

function EventTable({ events }: { events: TrialEvents }) {
  const n = events.list.length;
  return (
    <details open={n <= OPEN_ROWS}>
      <summary>{events.lost > 0 ? w.keptSummary(n) : w.tableSummary(n)}</summary>
      <ScrollRegion label={w.TABLE_LABEL} hint={w.TABLE_HINT} maxHeight={TABLE_MAX_HEIGHT}>
        <table>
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

function Ends({ ends }: { ends: readonly ServiceEnd[] }) {
  if (ends.length === 0) return null;
  return (
    <p>
      {w.ENDS_LEAD}
      {ends.map((e, i) => (
        <span key={e.name}>
          {i > 0 && ', '}
          <Name text={e.name} />
          {` (${w.endOf(e)})`}
        </span>
      ))}
      .
    </p>
  );
}

export interface Happenings {
  readonly events?: TrialEvents;
  readonly faults?: FaultPlan;
  readonly ends?: readonly ServiceEnd[];
}

export const hasHappenings = (h: Happenings): boolean => (h.events?.list.length ?? 0) > 0 || (h.faults?.planned.length ?? 0) > 0 || (h.ends?.length ?? 0) > 0;

/**
 * What happened to the services of a trial, as the guest reported it, and what was done to them. Left out for a trial that has
 * none of it. No verdict rests on any of this.
 */
export function TimelineSection({ events, faults, ends = [], services }: Happenings & { services: readonly string[] }) {
  if (!hasHappenings({ events, faults, ends })) return null;
  const drawn = events !== undefined && events.list.length > 0;
  const t = timelineOf(events ?? { list: [], lost: 0 }, faults, services);
  const end = drawn ? w.endText(t, events.lost) : undefined;
  return (
    <section aria-labelledby="timeline-title" className="timeline-section">
      <h2 id="timeline-title" tabIndex={-1}>{w.TITLE}</h2>
      {drawn ? (
        <>
          <p>
            {w.carriedOutText(t)}
            {end !== undefined && ` ${end}`}
          </p>
          <TimelineChart timeline={t} />
          <p className="muted">{w.KEY}</p>
          {events.lost > 0 && <p className="note">{w.lostText(events.lost)}</p>}
          <EventTable events={events} />
        </>
      ) : (
        (faults?.planned.length ?? 0) > 0 && <p className="muted">{w.NOT_KEPT}</p>
      )}
      <Ends ends={ends} />
    </section>
  );
}
