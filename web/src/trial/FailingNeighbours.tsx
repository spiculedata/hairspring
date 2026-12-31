import { Link } from '../components/Layout';
import { trialPath } from '../router';

const FAILED_CODE = 'v';

/** The failing trials on either side of `seq` in a run's strip codes, where a trial's place is its sequence number. */
export function failingNeighbours(codes: string, seq: number): { previous: number | undefined; next: number | undefined } {
  const before = seq > 0 ? codes.lastIndexOf(FAILED_CODE, seq - 1) : -1;
  const after = codes.indexOf(FAILED_CODE, seq + 1);
  return { previous: before < 0 ? undefined : before, next: after < 0 ? undefined : after };
}

/** Links to the previous and the next failing trial of the run. Nothing when this is the only one. */
export function FailingNeighbours({ runId, codes, seq }: { runId: string; codes: string; seq: number }) {
  const { previous, next } = failingNeighbours(codes, seq);
  const link = (label: string, trial: number | undefined) => {
    const to = trial === undefined ? undefined : trialPath(runId, trial);
    return to === undefined ? null : (
      <li>
        <Link to={to}>{`${label}: trial ${trial}`}</Link>
      </li>
    );
  };
  if (previous === undefined && next === undefined) return null;
  return (
    <nav aria-label="Failing trials of this run">
      <ul className="trial-steps">
        {link('Previous failing', previous)}
        {link('Next failing', next)}
      </ul>
    </nav>
  );
}
