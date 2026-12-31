/**
 * The Hairspring mark: an "h" whose arch is a hairspring, fixed to the post at one end and to the collet (the dot) at
 * the other. It takes the colour of the text around it. Below 20 pixels use public/favicon.svg, which has fewer coils.
 * It is decoration beside the name, so it is hidden from assistive technology.
 */
export function Mark({ size = 28 }: { size?: number }) {
  return (
    <svg className="mark" width={size} height={size} viewBox="0 0 32 32" aria-hidden="true" focusable="false">
      <path
        d="M4.6 2V28.5M4.6 18.4A11.4 11.4 0 0 1 27.4 18.4A8.8 8.8 0 0 1 9.8 18.4A6.2 6.2 0 0 1 22.2 18.4A3.6 3.6 0 0 1 15 18.4"
        fill="none"
        stroke="currentColor"
        strokeWidth="2.6"
      />
      <circle cx="15" cy="18.4" r="2.7" fill="currentColor" />
    </svg>
  );
}
