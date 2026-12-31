/** What the output search endpoints answer. Text from the program under test is only ever under `guest`. */
import type { StreamName, TrialClass } from '../trial/types';

export type TrialGroup = 'failed' | 'passed' | 'other';
export type TextState = 'present' | 'absent' | 'unknown';

export interface OutputRun {
  state: string;
  finished: boolean;
  trials_run: number;
  trials_stored: number;
  /** Why the stored trials may not be all that ran; null when they are. */
  incomplete: string | null;
}

export interface OutputRead {
  trials: number;
  searched: number;
  searched_in_part: number;
  not_kept: number;
  over_allowance: number;
  unreadable: number;
}

export interface OutputContextLine {
  line: number;
  text: string;
  cut: boolean;
}

export interface OutputHit {
  seq: number;
  seed: string;
  class: TrialClass;
  group: TrialGroup;
  /** The number of the service that printed the line; absent for the program under test or the test service. */
  service?: number;
  stream: StreamName;
  line: number;
  matches: number;
  guest: {
    /** The service's name. Untrusted. */
    service?: string;
    before: string;
    matched: string;
    after: string;
    before_cut: boolean;
    after_cut: boolean;
    context_before: OutputContextLine[];
    context_after: OutputContextLine[];
  };
}

export interface OutputTrial {
  seq: number;
  seed: string;
  group: TrialGroup;
  text: TextState;
  why: string | null;
  lines: number;
  first: { service?: number; stream: StreamName; line: number } | null;
}

interface OutputPage {
  run: OutputRun;
  read: OutputRead;
  next_cursor: string | null;
  stopped: string | null;
}

export interface OutputHitsPage extends OutputPage {
  hits: OutputHit[];
}

export interface OutputSeedsPage extends OutputPage {
  trials: OutputTrial[];
  /** Why this page cannot say that no trial has the text; null when all that was asked for was read. The server decides. */
  unread: string | null;
}

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const isCount = (v: unknown): v is number => typeof v === 'number' && Number.isSafeInteger(v) && v >= 0;
const isStream = (v: unknown): v is StreamName => v === 'stdout' || v === 'stderr';
const isGroup = (v: unknown): v is TrialGroup => v === 'failed' || v === 'passed' || v === 'other';
const isText = (v: unknown): v is TextState => v === 'present' || v === 'absent' || v === 'unknown';
const isContext = (v: unknown): boolean =>
  Array.isArray(v) && v.every((l) => isObject(l) && isCount(l.line) && typeof l.text === 'string' && typeof l.cut === 'boolean');

const READ_KEYS = ['trials', 'searched', 'searched_in_part', 'not_kept', 'over_allowance', 'unreadable'];

function isPage(v: unknown): v is Record<string, unknown> {
  if (!isObject(v) || !isObject(v.run) || !isObject(v.read)) return false;
  const { run, read } = v;
  if (typeof run.finished !== 'boolean' || !isCount(run.trials_run) || !isCount(run.trials_stored) || !isReason(run.incomplete)) return false;
  return READ_KEYS.every((k) => isCount(read[k])) && (v.next_cursor === null || typeof v.next_cursor === 'string');
}

const isReason = (v: unknown): boolean => v === null || typeof v === 'string';

const isService = (v: unknown): boolean => v === undefined || isCount(v);

const isRow = (v: unknown): v is Record<string, unknown> => isObject(v) && isCount(v.seq) && typeof v.seed === 'string' && isGroup(v.group);

function isHit(v: unknown): boolean {
  if (!isRow(v) || !isStream(v.stream) || !isCount(v.line) || !isCount(v.matches) || !isObject(v.guest)) return false;
  const g = v.guest;
  if (!isService(v.service) || !(g.service === undefined || typeof g.service === 'string')) return false;
  const texts = [g.before, g.matched, g.after].every((t) => typeof t === 'string');
  return texts && isContext(g.context_before) && isContext(g.context_after);
}

function isTrial(v: unknown): boolean {
  if (!isRow(v) || !isText(v.text) || !isCount(v.lines)) return false;
  return v.first === null || (isObject(v.first) && isStream(v.first.stream) && isCount(v.first.line) && isService(v.first.service));
}

export const isHitsPage = (v: unknown): v is OutputHitsPage => isPage(v) && Array.isArray(v.hits) && v.hits.every(isHit);
export const isSeedsPage = (v: unknown): v is OutputSeedsPage => isPage(v) && isReason(v.unread) && Array.isArray(v.trials) && v.trials.every(isTrial);
