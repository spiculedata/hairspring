import { Link } from './Layout';

/**
 * A run or a failure in a list: the name of its target, which a reader looks for, with its id on one line under it. Both
 * are in one link, so links to several runs of one target do not read alike. Without an address it is plain text.
 */
export function RecordLink({ to, target, id }: { to: string | undefined; target: string; id: string }) {
  const words = (
    <>
      <span className="record-target">{target}</span> <code className="record-id">{id}</code>
    </>
  );
  return to === undefined ? <span className="record">{words}</span> : <Link className="record" to={to}>{words}</Link>;
}
