import { GuestText } from '../components/GuestText';
import { percent, seconds, tickDigits, ticksOf, type Away, type FaultSpan, type Lane, type Timeline } from './model';
import { faultDone, isSlowed, MACHINE } from './timelineWording';

const NAME_CHARS = 40;
const NETWORK_CHARS = 24;
/** A label is written out where it has room at the narrowest width the chart is drawn at; else it is the fault's number. */
const NARROWEST_PX = 436;
const LETTER_PX = 7;
const SPACE_PX = 6;

const place = (from: number, to: number, end: number) => ({ left: `${percent(from, end)}%`, width: `${percent(to, end) - percent(from, end)}%` });

const groupOf = (f: FaultSpan): string => (f.group === undefined ? '' : `, group ${f.group}`);

function wordsOf(f: FaultSpan): string {
  return `${f.number}: ${faultDone(f.kind) ?? f.kind}${groupOf(f)}`;
}

function Fault({ fault, room, end }: { fault: FaultSpan; room: number; end: number }) {
  const length = wordsOf(fault).length + (fault.network === undefined ? 0 : 6 + Math.min(fault.network.length, NETWORK_CHARS));
  const written = (percent(room, end) / 100) * NARROWEST_PX >= length * LETTER_PX + SPACE_PX;
  const slowed = isSlowed(fault.kind);
  return (
    <span className={`tl-fault${slowed ? ' tl-slowed' : ''}${fault.to === undefined ? ' tl-open' : ''}`} style={place(fault.from, fault.to ?? end, end)}>
      <span className="tl-label">
        {written ? (
          <>
            {`${fault.number}: `}
            {faultDone(fault.kind) ?? <GuestText text={fault.kind} max={NETWORK_CHARS} expandable={false} />}
            {groupOf(fault)}
            {fault.network !== undefined && (
              <>
                {' on '}
                <GuestText text={fault.network} max={NETWORK_CHARS} expandable={false} />
              </>
            )}
          </>
        ) : (
          fault.number
        )}
      </span>
    </span>
  );
}

function Track({ lane, end }: { lane: Pick<Lane, 'faults' | 'away'>; end: number }) {
  return (
    <span className="tl-track">
      <span className="tl-line" />
      {lane.away.map((a) => (
        <span key={`a${a.from}`} className="tl-away" style={place(a.from, a.to ?? end, end)} />
      ))}
      {lane.faults.map((f) => {
        const next = lane.faults.filter((o) => o.from > f.from).reduce((least, o) => Math.min(least, o.from), end);
        return <Fault key={f.number} fault={f} room={next - f.from} end={end} />;
      })}
    </span>
  );
}

const Quiet = ({ quiet, end }: { quiet: readonly Away[]; end: number }) => (
  <>
    {quiet.map((q) => (
      <span key={q.from} className="tl-quiet" style={place(q.from, q.to ?? end, end)} />
    ))}
  </>
);

/** One line for each service. The table under it says the same in words, so the drawing is hidden from a screen reader. */
export function TimelineChart({ timeline: t }: { timeline: Timeline }) {
  const ticks = ticksOf(t.end);
  const digits = tickDigits(ticks[1] ?? t.end);
  return (
    <div className="tl-scroll" aria-hidden="true">
      <div className="tl">
        <div className="tl-under">
          <Quiet quiet={t.quiet} end={t.end} />
          {ticks.map((at) => (
            <span key={at} className="tl-tick" style={{ left: `${percent(at, t.end)}%` }}>
              <span>{seconds(at, digits)}</span>
            </span>
          ))}
        </div>
        {t.lanes.map((lane) => (
          <div key={lane.service} className="tl-lane">
            <span className="tl-name">
              <GuestText text={lane.service} max={NAME_CHARS} expandable={false} />
            </span>
            <Track lane={lane} end={t.end} />
          </div>
        ))}
        {t.machine.length > 0 && (
          <div className="tl-lane">
            <span className="tl-name">{MACHINE}</span>
            <Track lane={{ faults: t.machine, away: [] }} end={t.end} />
          </div>
        )}
      </div>
    </div>
  );
}
