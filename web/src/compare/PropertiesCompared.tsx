import { useMemo, useState } from 'react';
import { GuestText } from '../components/GuestText';
import { RateCell } from '../components/RateCell';
import { ScrollRegion } from '../components/ScrollRegion';
import { StatusBadge } from '../components/StatusBadge';
import type { PropertyRow } from '../types';
import { pairProperties, type PropertyPair, type Side } from './compareModel';
import * as w from './compareWording';

const STEP = 100;
const MAX_HEIGHT = 560;
const ID_CHARS = 96;

function Cell({ property }: { property: PropertyRow | undefined }) {
  if (property === undefined) return <td className="muted">{w.NOT_LISTED}</td>;
  return (
    <td>
      <StatusBadge kind="property" status={property.status} />
      <RateCell cell={property.rate} />
    </td>
  );
}

/** Why the statuses of two rows cannot be compared, in a few words. */
function whyNot({ a, b, match }: PropertyPair): string | undefined {
  if (match !== 'cannot_tell') return undefined;
  if (!a || !b) return w.whyText.not_read;
  return a.kind !== b.kind || a.must_hit !== b.must_hit ? w.DECLARED_TWO_WAYS : w.UNRATED_WHY;
}

function Row({ pair }: { pair: PropertyPair }) {
  const why = whyNot(pair);
  return (
    <tr>
      <th scope="row">
        <GuestText text={pair.id} max={ID_CHARS} expandable={false} />
      </th>
      <Cell property={pair.a} />
      <Cell property={pair.b} />
      <td>
        {w.matchLabel[pair.match]}
        {why !== undefined && <div className="compare-detail muted">{why}</div>}
      </td>
    </tr>
  );
}

/** The named properties of both runs, matched by id. */
export function PropertiesCompared({ a, b }: { a: Side<PropertyRow>; b: Side<PropertyRow> }) {
  const pairs = useMemo(() => pairProperties(a, b), [a, b]);
  const [limit, setLimit] = useState(STEP);
  if (pairs.length === 0) return <p className="muted">{w.NO_PROPERTIES_EITHER}</p>;
  return (
    <>
      <p className="muted">{w.PROPERTIES_NOTE}</p>
      <ScrollRegion label={w.PROPERTIES_TITLE} hint={w.SCROLL_HINT} maxHeight={MAX_HEIGHT}>
        <table className="compare" aria-label={w.PROPERTIES_TABLE}>
          <thead>
            <tr>
              <th scope="col">Property</th>
              <th scope="col">Run A</th>
              <th scope="col">Run B</th>
              <th scope="col">Compared</th>
            </tr>
          </thead>
          <tbody>
            {pairs.slice(0, limit).map((p) => (
              <Row key={p.id} pair={p} />
            ))}
          </tbody>
        </table>
      </ScrollRegion>
      {pairs.length > limit && (
        <p>
          <button type="button" className="secondary" onClick={() => setLimit(limit + STEP)}>
            {w.showMore(limit, pairs.length)}
          </button>
        </p>
      )}
    </>
  );
}
