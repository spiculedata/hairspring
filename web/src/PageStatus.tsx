import { createContext, useContext, useEffect } from 'react';

/** Lets a page tell the app that the thing it is about does not exist, so the title says so. */
export const MissingPageContext = createContext<(missing: boolean) => void>(() => undefined);

/** Lets a page tell the app what it is about, once that has loaded: the name that a reader knows, which the address has not. */
export const PageSubjectContext = createContext<(subject: string | undefined) => void>(() => undefined);

export function useReportSubject(subject: string | undefined): void {
  const report = useContext(PageSubjectContext);
  useEffect(() => {
    report(subject);
    return () => report(undefined);
  }, [subject, report]);
}

export function useReportMissing(missing: boolean): void {
  const report = useContext(MissingPageContext);
  useEffect(() => {
    report(missing);
    return () => report(false);
  }, [missing, report]);
}
