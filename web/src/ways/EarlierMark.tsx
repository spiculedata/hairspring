import { GuestText } from '../components/GuestText';
import { Link } from '../components/Layout';
import { StatusBadge } from '../components/StatusBadge';
import { runPath } from '../router';
import type { EarlierWays } from './earlierApi';
import * as w from './earlierWording';

const TEXT_CHARS = 400;

export function GuestNames({ lead, names }: { lead: string; names: readonly string[] }) {
  if (names.length === 0) return null;
  return (
    <>
      <p>{lead}</p>
      <ul>
        {names.map((n) => (
          <li key={n}>
            <GuestText text={n} max={TEXT_CHARS} expandable={false} />
          </li>
        ))}
      </ul>
    </>
  );
}

/** Whether the earlier runs of the target failed in this way. Nothing when there is no answer for it. */
export function EarlierMark({ way, earlier }: { way: string; earlier: EarlierWays }) {
  const mark = earlier.ways.find((m) => m.way === way);
  if (mark === undefined || mark.seen === null) return null;
  const [firstBefore, firstAfter] = w.firstText(mark, earlier);
  const words = [w.seenText(mark, earlier), w.comparedText(mark)].filter((t) => t !== '').join(' ');
  return (
    <>
      <p>
        <StatusBadge kind="seen" seen={mark.seen} />{' '}
        {mark.first_seen !== null && (
          <>
            {firstBefore} <Link to={runPath(mark.first_seen.run_id)}>{mark.first_seen.run_id}</Link>
            {firstAfter}{' '}
          </>
        )}
        {words}
      </p>
      <GuestNames lead={w.NOT_BEFORE} names={mark.guest.not_before} />
      {mark.seen === 'part' && mark.guest.not_before.length === 0 && <p className="muted">{w.PART_UNNAMED}</p>}
    </>
  );
}
