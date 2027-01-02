import { useCallback, useEffect, useState } from 'react';
import { getToken, onAdmitted, onUnauthorized } from './api';
import { Layout } from './components/Layout';
import { NotFound } from './components/Notices';
import { TokenPrompt } from './components/TokenPrompt';
import { ComparePage } from './compare/ComparePage';
import { FailurePage } from './pages/FailurePage';
import { FailuresPage } from './pages/FailuresPage';
import { GlossaryPage } from './glossary/GlossaryPage';
import { Targets } from './pages/Lists';
import { WorkersPage } from './workers/WorkersPage';
import { OverviewPage } from './pages/OverviewPage';
import { RunPage } from './pages/RunPage';
import { Runs } from './pages/Runs';
import { StartPage } from './pages/StartPage';
import { MissingPageContext, PageSubjectContext } from './PageStatus';
import { pageTitle, SIGN_IN_TITLE } from './pageTitle';
import { matchRoute, usePath } from './router';
import { useOrganisation } from './shell/useOrganisation';
import { TargetPage } from './pages/TargetPage';
import { SeedPage, TrialPage } from './trial/TrialPage';
import { useDocumentTitle } from './useDocumentTitle';

export function App() {
  const path = usePath();
  const organisation = useOrganisation();
  const [needsToken, setNeedsToken] = useState(false);
  const [epoch, setEpoch] = useState(0);
  const enter = useCallback(() => {
    setNeedsToken(false);
    setEpoch((e) => e + 1);
  }, []);
  useEffect(() => onUnauthorized(() => setNeedsToken(true)), []);
  useEffect(() => onAdmitted(enter), [enter]);
  const route = matchRoute(path);
  const isRun = route.name === 'run' || route.name === 'seeds';
  const validTrial = route.name !== 'trial' || Number.isSafeInteger(Number(route.seq));
  // A page that finds its run, trial or failure missing says so for this path; the title then says the page does not exist.
  const [missingPath, setMissingPath] = useState<string>();
  const reportMissing = useCallback((missing: boolean) => setMissingPath(missing ? window.location.pathname : undefined), []);
  const missing = missingPath === path;
  const [subject, setSubject] = useState<string>();
  const shown = validTrial && !missing ? route : ({ name: 'notfound' } as const);
  const title = needsToken ? SIGN_IN_TITLE : pageTitle(shown);
  // What a screen reader hears on arrival stays `title`: the subject comes later, and would be read as another page.
  useDocumentTitle(needsToken ? title : pageTitle(shown, subject));

  if (needsToken) {
    return (
      <Layout path={path} announcement={title} organisation={organisation} signedOut>
        <TokenPrompt
          refused={getToken() !== null}
          onDone={enter}
        />
      </Layout>
    );
  }

  return (
    <Layout path={path} announcement={title} organisation={organisation}>
      <MissingPageContext.Provider value={reportMissing}>
      <PageSubjectContext.Provider value={setSubject}>
      {/* A run's page and its seeds are one page with tabs, so moving between them keeps what is loaded. */}
      <div key={`${isRun ? `run ${route.id}` : path}:${epoch}`}>
        {route.name === 'overview' && <OverviewPage />}
        {route.name === 'runs' && <Runs />}
        {route.name === 'start' && <StartPage />}
        {isRun && <RunPage id={route.id} seeds={route.name === 'seeds'} />}
        {route.name === 'failures' && <FailuresPage />}
        {route.name === 'failure' && <FailurePage id={route.id} />}
        {route.name === 'trial' &&
          (validTrial ? <TrialPage runId={route.id} seq={Number(route.seq)} /> : <NotFound what="page" />)}
        {route.name === 'seed' && <SeedPage runId={route.id} seed={route.seed} />}
        {route.name === 'targets' && <Targets />}
        {route.name === 'target' && <TargetPage name={route.target} />}
        {route.name === 'workers' && <WorkersPage />}
        {route.name === 'glossary' && <GlossaryPage />}
        {route.name === 'compare' && <ComparePage />}
        {route.name === 'notfound' && <NotFound what="page" />}
      </div>
      </PageSubjectContext.Provider>
      </MissingPageContext.Provider>
    </Layout>
  );
}
