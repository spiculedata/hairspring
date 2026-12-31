import { useEffect, useMemo, useRef } from 'react';
import { navigate, trialPath } from '../router';
import { noTraceText, stripSummary, TRACE_KEYS_NOTE, TRACE_PRESS_NOTE, tracePartialText } from '../wording';
import { drawStrip } from './drawStrip';
import { binStrip, countCodes, marksFor } from './strip';
import { StripCanvas, useWidth } from './StripCanvas';
import './trace.css';
import { useCanvasTheme } from './useCanvasTheme';
import { useStrip, type StripModel } from './useStrip';

const GLANCE_HEIGHT = 24;

type Loaded = Pick<StripModel, 'strip' | 'loading' | 'error'>;

const partialOf = ({ strip, loading, error }: Loaded): string | undefined =>
  tracePartialText({ shown: strip.codes.length, loading, truncated: strip.truncated, error });

/**
 * The trace of a run under its title, or above one of its trials (`here`): one mark for each judged trial, which opens
 * that trial. It is the strip of the Seeds tab without the table. Nothing is drawn for a run with no stored trials.
 * Counts of a part of the run are never shown without saying so.
 */
export function Trace({ runId, model, here }: { runId: string; model: Loaded; here?: number }) {
  const { codes } = model.strip;
  const partial = partialOf(model);
  if (codes.length === 0) return partial === undefined ? null : <p className="trace-partial">{partial}</p>;
  const open = (trial: number) => {
    const to = trialPath(runId, trial);
    if (to !== undefined) navigate(to);
  };
  return (
    <div className="trace">
      <StripCanvas codes={codes} onOpen={open} here={here} keysNote={TRACE_KEYS_NOTE} pressNote={TRACE_PRESS_NOTE} />
      {partial !== undefined && <p className="trace-partial">{partial}</p>}
    </div>
  );
}

/** A finished run's trace in one line of a list, with its counts in words. It loads once. A run with none says so in words. */
export function TraceGlance({ runId, trials }: { runId: string; trials: number }) {
  const model = useStrip(runId, false);
  const { strip, loading, error } = model;
  const partial = partialOf(model);
  const theme = useCanvasTheme();
  const wrap = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const width = useWidth(wrap);
  const bins = useMemo(() => binStrip(strip.codes, marksFor(strip.codes.length, width)), [strip.codes, width]);
  useEffect(() => {
    if (canvas.current && bins.length > 0) drawStrip(canvas.current, bins, { width, height: GLANCE_HEIGHT });
  }, [bins, width, theme]);
  const empty = strip.codes.length === 0;
  return (
    <div className="trace-glance">
      {empty && !loading && error === undefined && <span className="muted">{noTraceText(trials)}</span>}
      <div ref={wrap} className="trace-glance-line" hidden={empty}>
        <canvas ref={canvas} aria-hidden="true" height={GLANCE_HEIGHT} style={{ width: '100%', height: GLANCE_HEIGHT }} />
      </div>
      {!empty && <span className="muted">{stripSummary(countCodes(strip.codes))}</span>}
      {partial !== undefined && <span className="trace-partial">{partial}</span>}
    </div>
  );
}
