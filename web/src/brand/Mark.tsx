/**
 * The Hairspring mark: an "h" drawn as a hairspring. The upright is the post; one line leaves the open right leg, makes
 * the arch, and coils in to the collet (the dot). It takes the colour of the text around it, and its foot stands one
 * thirty-second above the edge of its box. Below 24 pixels it is drawn with fewer coils, as in public/favicon.svg.
 * It is decoration beside the name, so it is hidden from assistive technology.
 */
const FULL = {
  d: 'M6.5 1V31M26 31V18.6A9.75 9.75 0 0 0 6.5 18.6A6.75 6.75 0 0 0 20 18.6A3.7 3.7 0 0 0 12.6 18.6',
  width: 2.6,
  dot: { cx: 12.6, cy: 18.6, r: 2.3 },
};
const SMALL = {
  d: 'M6 1V31M26.5 31V19A10.25 10.25 0 0 0 6 19A5.7 5.7 0 0 0 17.4 19',
  width: 3.2,
  dot: { cx: 17.4, cy: 19, r: 3.2 },
};
const FULL_FROM_PX = 24;

export function Mark({ size = 28 }: { size?: number }) {
  const shape = size < FULL_FROM_PX ? SMALL : FULL;
  return (
    <svg className="mark" width={size} height={size} viewBox="0 0 32 32" aria-hidden="true" focusable="false">
      <path d={shape.d} fill="none" stroke="currentColor" strokeWidth={shape.width} />
      <circle {...shape.dot} fill="currentColor" />
    </svg>
  );
}
