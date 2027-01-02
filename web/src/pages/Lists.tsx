import { abilitiesText, kindText, limitsText, machineLines } from '../abilities';
import { api } from '../api';
import { Link } from '../components/Layout';
import { LoadFailed } from '../components/Notices';
import { ScrollRegion } from '../components/ScrollRegion';
import { WikiLink } from '../components/WikiLink';
import { UpdatedAt } from '../components/UpdatedAt';
import { startPath, targetPath } from '../router';
import { usePolling } from '../usePolling';

const TABLE_MAX_HEIGHT = 640;
const SCROLL_HINT = 'Scroll to see more of the table.';

const TARGETS_INTRO = 'A target is something Hairspring can test: a program of yours, a built-in example or, as an experiment, several services together. Your own are written in the server’s hairspring.toml; to add one, edit that file and start the server again.';

export function Targets() {
  const t = usePolling(api.targets, 60_000);
  return (
    <>
      <h1>Targets</h1>
      <p>{TARGETS_INTRO} The wiki shows how: <WikiLink page="Running-Your-Own-Software">Running your own software</WikiLink>.</p>
      {t.error && <LoadFailed what="targets" message={t.error} network={t.networkError} />}
      <UpdatedAt at={t.updatedAt} />
      <ScrollRegion label="Targets" hint={SCROLL_HINT} maxHeight={TABLE_MAX_HEIGHT}>
        <table>
          <thead>
            <tr><th>Name</th><th>Kind</th><th>Backend</th><th>What the backend can do</th><th>Limits of one run</th><th>Description</th></tr>
          </thead>
          <tbody>
            {(t.data ?? []).map((x) => (
              <tr key={x.name}>
                <td className="target-name">
                  <strong><Link to={targetPath(x.name)}>{x.name}</Link></strong>
                  <div><Link to={startPath(x.name)}>Start a run<span className="sr-only">{` of ${x.name}`}</span></Link></div>
                </td>
                <td>{kindText(x.kind)}</td>
                <td>
                  {x.backend}
                  {x.dhyve !== undefined && machineLines(x.dhyve).map((line) => <div key={line} className="muted">{line}</div>)}
                </td>
                <td>{abilitiesText(x.capabilities)}</td>
                <td className="muted">{limitsText(x)}</td>
                <td>{x.description}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </ScrollRegion>
    </>
  );
}
