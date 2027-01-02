import type { SeedFilters } from './filters';

const MARKS = [
  { key: 'degraded', label: 'Degraded: the property report is missing, in part or whole, or does not fit' },
  { key: 'perturbing', label: 'Perturbing: its eval lines change the schedule' },
] as const;

/** Two marks a trial can carry beside its verdict. A box that is off asks for nothing: it does not leave such trials out. */
export function MarkFilters({ filters, onChange }: { filters: SeedFilters; onChange: (next: SeedFilters) => void }) {
  return (
    <fieldset className="mark-filters">
      <legend>Only trials that are</legend>
      {MARKS.map(({ key, label }) => (
        <label key={key} className="inline-check">
          <input type="checkbox" checked={filters[key] === true} onChange={(e) => onChange({ ...filters, [key]: e.target.checked ? true : undefined })} />
          {label}
        </label>
      ))}
    </fieldset>
  );
}
