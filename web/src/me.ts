import { MAX_WALL_SECS } from './startRun';

/** Who the server says the caller is (`GET /api/me`). The role is never worked out from a failed request. */
export type RoleName = 'read' | 'run' | 'admin';

export interface Me {
  readonly role: RoleName;
  /** The server has no API tokens and accepts only same-origin local requests; every caller is then an admin. */
  readonly open_mode: boolean;
  /** `confirm` is absent from a server that predates confirming from the browser; that is the same as false. */
  readonly can: { readonly read: boolean; readonly run: boolean; readonly admin: boolean; readonly confirm?: boolean; readonly exec?: boolean };
  readonly roles: readonly string[];
  /** The operator's name for the caller's token, when it has one. */
  readonly label?: string;
  /** The longest time limit a run may be given; absent for a caller who may not start one, and from an older server. */
  readonly run?: { readonly max_wall_secs: number };
  /** What one confirmation costs, present only when `can.confirm` is true. */
  readonly confirm?: ConfirmLimits;
  /** The limits of an experiment, present only when `can.exec` is true: the server's switch is on and the caller is an admin. */
  readonly exec?: ExecLimits;
}

/** The server's limits on a command run, or a file read, in a copy of a trial's machine. */
export interface ExecLimits {
  readonly max_time_ms: number;
  readonly max_output_kib: number;
  readonly max_file_bytes: number;
  readonly answer_kept_secs: number;
}

/** The server's bounds on a confirmation it runs: its whole wall-clock budget, and how many may run at once. */
export interface ConfirmLimits {
  readonly wall_secs: number;
  readonly max_running: number;
}

/** What the page knows about the caller. `unavailable` means the question could not be answered (an older server, an error). */
export type MeState = { readonly status: 'loading' } | { readonly status: 'ready'; readonly me: Me } | { readonly status: 'unavailable' };

const ROLE_NAMES: readonly string[] = ['read', 'run', 'admin'];

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);

/** Checks the parts of a `/api/me` response the UI reads, so a wrong-shaped body is an error and not a guess. */
export function isMe(v: unknown): v is Me {
  if (!isObject(v) || typeof v.role !== 'string' || !ROLE_NAMES.includes(v.role)) return false;
  if (typeof v.open_mode !== 'boolean' || !Array.isArray(v.roles) || !isObject(v.can)) return false;
  if (typeof v.can.read !== 'boolean' || typeof v.can.run !== 'boolean' || typeof v.can.admin !== 'boolean') return false;
  if (v.label !== undefined && typeof v.label !== 'string') return false;
  // The confirm part is an extra: when it is malformed the role still stands and confirming is simply not offered
  // (`confirmAccess` checks it again), so a bad value there cannot lock the page out of its role.
  return true;
}

const isCount = (v: unknown): v is number => typeof v === 'number' && Number.isInteger(v) && v > 0;

/** The longest time limit, in seconds, that a run may be given here. A server that does not say holds every run to 600. */
export function longestRunSecs(state: MeState): number {
  const said = state.status === 'ready' ? state.me.run?.max_wall_secs : undefined;
  return isCount(said) ? said : MAX_WALL_SECS;
}

function isConfirmLimits(v: unknown): v is ConfirmLimits {
  return isObject(v) && isCount(v.wall_secs) && isCount(v.max_running);
}

/**
 * What a confirmation costs, when the server will let this caller start one; otherwise `undefined` and the page shows
 * nothing new. While the role is loading, or when it cannot be fetched, nothing is assumed.
 */
export function confirmAccess(state: MeState): ConfirmLimits | undefined {
  if (state.status !== 'ready' || state.me.can.confirm !== true) return undefined;
  return isConfirmLimits(state.me.confirm) ? state.me.confirm : undefined;
}

function isExecLimits(v: unknown): v is ExecLimits {
  return isObject(v) && [v.max_time_ms, v.max_output_kib, v.max_file_bytes, v.answer_kept_secs].every(isCount);
}

/** The limits of an experiment, when the server says that this caller may start one; otherwise `undefined`, and nothing is shown. */
export function execAccess(state: MeState): ExecLimits | undefined {
  if (state.status !== 'ready' || state.me.can.exec !== true) return undefined;
  return isExecLimits(state.me.exec) ? state.me.exec : undefined;
}

/** An admin of a server that starts no experiment. The records of those made before can still be read. */
export const experimentsAreOff = (state: MeState): boolean => state.status === 'ready' && state.me.can.admin && state.me.can.exec !== true;

/** Whether an action is offered, and the one line that says why not. */
export interface Access {
  readonly canStart: boolean;
  readonly note?: string;
}

export const CHECKING_ROLE = 'Checking what your role allows…';

export function cannotStartNote(role: RoleName): string {
  return `Your role (${role}) cannot start runs or sweeps. Ask an administrator for the run role.`;
}

/**
 * Starting a run or a sweep needs the run role. While the role is being fetched the button waits. If the role cannot
 * be fetched nothing is assumed: the button stays available and the server still decides.
 */
export function startAccess(state: MeState): Access {
  if (state.status === 'loading') return { canStart: false, note: CHECKING_ROLE };
  if (state.status === 'unavailable' || state.me.can.run) return { canStart: true };
  return { canStart: false, note: cannotStartNote(state.me.role) };
}
