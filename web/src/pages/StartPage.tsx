import { api } from '../api';
import { Crumbs } from '../components/Crumbs';
import { LoadFailed, Loading } from '../components/Notices';
import { StartRunForm } from '../components/StartRunForm';
import { longestRunSecs, startAccess } from '../me';
import { useMe } from '../meStore';
import { navigate, useSearch } from '../router';
import { FromRun } from '../runRequest/FromRun';
import { START_INTRO, START_NO_TARGETS } from '../startRunWording';
import { usePolling } from '../usePolling';

/**
 * The form that starts a search or a sweep. `?target=` in the address chooses the target, when the server lists one of that name;
 * `?from=` names a run whose settings are filled in.
 */
export function StartPage() {
  const targets = usePolling(api.targets, 60_000);
  const me = useMe();
  const maxSeconds = longestRunSecs(me);
  const search = useSearch();
  const wanted = new URLSearchParams(search).get('target') ?? undefined;
  return (
    <>
      <Crumbs trail={[{ label: 'Runs', to: '/runs' }, { label: 'Start a run' }]} />
      <h1>Start a run</h1>
      <p className="muted">{START_INTRO}</p>
      {targets.error && <LoadFailed what="targets" message={targets.error} network={targets.networkError} />}
      {targets.data === undefined && targets.error === undefined && <Loading what="targets" />}
      {targets.data?.length === 0 && <p>{START_NO_TARGETS}</p>}
      {targets.data !== undefined && targets.data.length > 0 && (
        <FromRun search={search} targets={targets.data} maxSeconds={me.status === 'loading' ? undefined : maxSeconds}>
          {(asked) => (
            <StartRunForm targets={targets.data ?? []} asked={asked} initialTarget={wanted} start={api.startRun} onStarted={navigate} access={startAccess(me)} maxSeconds={maxSeconds} />
          )}
        </FromRun>
      )}
    </>
  );
}
