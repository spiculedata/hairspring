import type { Target } from '../types';
import { FAULTS, FROM_A_MOMENT, faultsText, fromMomentText } from './words';

/** Rows for a list of facts about a target. */
export function AbilityRows({ target }: { target: Target }) {
  const rows = [
    { name: FROM_A_MOMENT, text: fromMomentText(target) },
    { name: FAULTS, text: faultsText(target) },
  ];
  return rows.map(
    ({ name, text }) =>
      text !== undefined && (
        <div key={name} className="facts-pair">
          <dt>{name}</dt>
          <dd>{text}</dd>
        </div>
      ),
  );
}
