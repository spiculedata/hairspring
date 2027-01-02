/** The backends whose failures are a list of steps that was made shorter. Another one stores how the program ended, which is no count of steps. */
const STEPWISE: ReadonlySet<string> = new Set(['sim', 'wasm']);
/** The backend that writes its own words, and the count of its reruns, round what the program said. */
const FRAMING = 'hermit';

const backendOf = (bundle: string): string | undefined => /^backend=(.*)$/m.exec(bundle)?.[1];

export const isStepwise = (backend: string): boolean => STEPWISE.has(backend);
export const hasSteps = (bundle: string): boolean => isStepwise(backendOf(bundle) ?? '');
/** A bundle that names no backend is an old one, and may have the frame. */
export const isFramed = (backend: string | undefined): boolean => backend === undefined || backend === FRAMING;
export const hasFrame = (bundle: string): boolean => isFramed(backendOf(bundle));
