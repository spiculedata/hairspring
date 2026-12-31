import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent, type RefObject } from 'react';
import { stripBinText, STRIP_KEYS_NOTE, stripSummary } from '../wording';
import { drawStrip } from './drawStrip';
import { binStrip, countCodes, keyToBin, marksFor, nextNotableBin, worstTrial, type StripBin } from './strip';
import { STRIP_HEIGHT } from './stripLayout';
import { useCanvasTheme } from './useCanvasTheme';

/** The width of an element in whole pixels, kept up to date. */
export function useWidth(ref: RefObject<HTMLDivElement | null>): number {
  const [width, setWidth] = useState(0);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const read = () => setWidth(Math.floor(el.clientWidth));
    read();
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(read);
    ro.observe(el);
    return () => ro.disconnect();
  }, [ref]);
  return width;
}

interface Props {
  codes: string;
  /** Open the table at this trial (its sequence number). */
  onOpen: (trial: number) => void;
  /** The trial the page is about, marked in the strip. */
  here?: number;
  /** What the keys do, in words. */
  keysNote?: string;
  /** What pressing a mark does, shown after the counts. */
  pressNote?: string;
}

/**
 * The strip, drawn on a canvas: a mark per trial while they stand apart, and past that a mark per group of trials that
 * shows the share that failed. The canvas is decoration; the control is the slider around it, which
 * keyboard users operate and which reads out the same words the counts table below it gives.
 */
export function StripCanvas({ codes, onOpen, here, keysNote = STRIP_KEYS_NOTE, pressNote }: Props) {
  const keysId = useId();
  const theme = useCanvasTheme();
  const wrap = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const width = useWidth(wrap);
  const bins = useMemo(() => binStrip(codes, marksFor(codes.length, width)), [codes, width]);
  const [active, setActive] = useState<number>();
  const current = active === undefined ? undefined : bins[active];

  const hereBin = here === undefined ? -1 : bins.findIndex((b) => here >= b.start && here < b.end);

  useEffect(() => {
    if (canvas.current && bins.length > 0) {
      drawStrip(canvas.current, bins, { width, height: STRIP_HEIGHT, active, here: hereBin < 0 ? undefined : hereBin });
    }
  }, [bins, width, active, hereBin, theme]);

  const textOf = (bin: StripBin | undefined): string =>
    bin === undefined ? stripSummary(countCodes(codes)) : stripBinText(bin.start, bin.end, countCodes(codes.slice(bin.start, bin.end)));

  const open = (bin: StripBin | undefined) => bin && onOpen(worstTrial(codes, bin));
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    const from = active ?? Math.max(0, hereBin);
    if (e.key === 'Enter' || e.key === ' ') {
      open(bins[from]);
    } else if (e.key === 'n' || e.key === 'p') {
      const next = nextNotableBin(bins, active ?? (hereBin >= 0 ? hereBin : e.key === 'n' ? -1 : bins.length), e.key === 'n' ? 1 : -1);
      if (next === undefined) return;
      setActive(next);
    } else {
      const next = keyToBin(e.key, from, bins.length);
      if (next === undefined) return;
      setActive(next);
    }
    e.preventDefault();
  };
  const binAt = (clientX: number): number | undefined => {
    const rect = wrap.current?.getBoundingClientRect();
    if (!rect || bins.length === 0) return undefined;
    return Math.min(bins.length - 1, Math.max(0, Math.floor(((clientX - rect.left) / rect.width) * bins.length)));
  };

  return (
    <>
      <div
        ref={wrap}
        className="strip"
        role="slider"
        tabIndex={0}
        aria-label="Judged trials, in judging order"
        aria-valuemin={0}
        aria-valuemax={Math.max(0, bins.length - 1)}
        aria-valuenow={active ?? Math.max(0, hereBin)}
        aria-valuetext={textOf(current)}
        aria-describedby={keysId}
        style={{ height: STRIP_HEIGHT }}
        onKeyDown={onKeyDown}
        onMouseMove={(e) => setActive(binAt(e.clientX))}
        onMouseLeave={() => setActive(undefined)}
        onClick={(e) => open(bins[binAt(e.clientX) ?? -1])}
      >
        <canvas ref={canvas} aria-hidden="true" height={STRIP_HEIGHT} style={{ width: '100%', height: STRIP_HEIGHT }} />
      </div>
      <p className="muted strip-status" role="status">
        {textOf(current)}
      </p>
      {pressNote !== undefined && <p className="muted strip-press">{pressNote}</p>}
      <p id={keysId} className="muted strip-keys">
        {keysNote}
      </p>
    </>
  );
}
