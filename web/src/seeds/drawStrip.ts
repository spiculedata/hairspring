import type { StripBin, StripCode } from './strip';
import { layoutBars } from './stripLayout';

/**
 * CSS variable that colours each class. Colour only adds emphasis: height, the table and the words say the same. A trial
 * that did not fail is steel, not green: a green mark would read as "this is fine", which one trial does not show.
 */
const COLOUR_VARS: Readonly<Record<StripCode, string>> = {
  v: '--bad',
  x: '--gap',
  u: '--gap',
  i: '--gap',
  e: '--border-strong',
  '-': '--line',
  p: '--border-strong',
};
const ACTIVE_VAR = '--fg';
const HERE_VAR = '--accent';
/** Used only when a token is missing; the canvas resolves it against its own text colour. */
const FALLBACK_COLOUR = 'currentColor';

/** The widest a mark is drawn. Marks with more room than this stand apart, so 20 failures are 20 marks and not a wall. */
const TICK_PX = 3;
/** A group's mark: the space to the next one, and the upright that says at least one of its trials failed. */
const GROUP_GAP_PX = 3;
const GROUP_POST_PX = 2;
/** A failure carries a round head when its place is at least this wide, which sets it apart by shape as well. */
const HEAD_MIN_PX = 9;
const HEAD_RADIUS = 4;
/** The post that marks the trial the page is about: its least and greatest width, and the height of its solid foot. */
const HERE_MIN_PX = 12;
const HERE_MAX_PX = 22;
const HERE_FOOT_PX = 4;

function colour(style: CSSStyleDeclaration, name: string): string {
  return style.getPropertyValue(name).trim() || FALLBACK_COLOUR;
}

export interface DrawOptions {
  readonly width: number;
  readonly height: number;
  /** The mark the pointer or the keyboard is on. */
  readonly active?: number;
  /** The mark of the trial the page is about. */
  readonly here?: number;
}

/** Draws the trace: one upright for each bin, as tall as its class. The base line is the element's border. */
export function drawStrip(canvas: HTMLCanvasElement, bins: readonly StripBin[], { width, height, active, here }: DrawOptions): void {
  const ratio = window.devicePixelRatio || 1;
  canvas.width = Math.max(1, Math.round(width * ratio));
  canvas.height = Math.round(height * ratio);
  const ctx = canvas.getContext('2d');
  if (!ctx) return;
  ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
  ctx.clearRect(0, 0, width, height);
  const style = getComputedStyle(canvas);
  const bars = layoutBars(bins, width, height);
  const at = here === undefined ? undefined : bars[here];
  if (at) {
    const w = Math.min(Math.max(at.w, HERE_MIN_PX), HERE_MAX_PX);
    const x = Math.min(Math.max(0, at.x + at.w / 2 - w / 2), width - w);
    ctx.fillStyle = colour(style, HERE_VAR);
    ctx.globalAlpha = 0.18;
    ctx.fillRect(x, 0, w, height);
    ctx.globalAlpha = 1;
    ctx.fillRect(x, height - HERE_FOOT_PX, w, HERE_FOOT_PX);
  }
  // Every trial has a mark of its own, or every mark stands for a group and is wide enough to show a share.
  const grouped = bins.some((b) => b.end - b.start > 1);
  for (const bar of bars) {
    const wide = Math.max(1, bar.w - GROUP_GAP_PX);
    if (bar.share !== undefined) {
      ctx.fillStyle = colour(style, COLOUR_VARS[bar.code]);
      ctx.fillRect(bar.x + (bar.w - GROUP_POST_PX) / 2, 0, GROUP_POST_PX, height);
      ctx.fillRect(bar.x + (bar.w - wide) / 2, height - bar.share, wide, bar.share);
      continue;
    }
    const w = grouped ? wide : Math.min(Math.max(1, bar.w - 1), TICK_PX);
    ctx.fillStyle = colour(style, COLOUR_VARS[bar.code]);
    ctx.fillRect(bar.x + (bar.w - w) / 2, height - bar.h, w, bar.h);
    if (bar.code === 'v' && bar.w >= HEAD_MIN_PX) {
      ctx.beginPath();
      ctx.arc(bar.x + bar.w / 2, HEAD_RADIUS, HEAD_RADIUS, 0, 2 * Math.PI);
      ctx.fill();
    }
  }
  const mark = active === undefined ? undefined : bars[active];
  if (mark) {
    ctx.strokeStyle = colour(style, ACTIVE_VAR);
    ctx.lineWidth = 2;
    ctx.strokeRect(Math.max(1, mark.x - 1), 1, Math.min(mark.w + 2, width - 2), height - 2);
  }
}
