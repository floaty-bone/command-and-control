import type { SVGProps } from 'react'

/*
 * The interface's icons, in one grammar (UI_LANGUAGE_PLAN step 3): each drawn at the size it is shown, one unit to
 * one pixel, so a 1px line on a half-pixel lands on exactly one row of pixels. Lines are 1px with butt caps and
 * mitred joins; a part that is solid is a filled square or triangle, never a rounded one. Odd sizes put the centre
 * on a half-pixel, so a cross or a stem is crisp. Map symbols (NATO frames), instruments and charts are not icons
 * and are drawn by their own components.
 */

type P = SVGProps<SVGSVGElement>

const line = { fill: 'none', stroke: 'currentColor', strokeWidth: 1, strokeLinecap: 'butt', strokeLinejoin: 'miter' } as const

function Svg({ size, w = size, h = size, children, ...rest }: P & { size: number; w?: number; h?: number }) {
  return (
    <svg width={w} height={h} viewBox={`0 0 ${w} ${h}`} aria-hidden="true" {...rest}>
      {children}
    </svg>
  )
}

/** Add: a cross on an odd box, 11px in a header, 7px inline. */
export function IconPlus({ size = 11, ...rest }: P & { size?: number }) {
  const c = size / 2
  return (
    <Svg size={size} {...rest}>
      <path {...line} d={`M${c} 1V${size - 1}M1 ${c}H${size - 1}`} />
    </Svg>
  )
}

/** Remove or close: two diagonals corner to corner. */
export function IconClose({ size = 8, ...rest }: P & { size?: number }) {
  const a = 1.5
  const b = size - 1.5
  return (
    <Svg size={size} {...rest}>
      <path {...line} d={`M${a} ${a}L${b} ${b}M${b} ${a}L${a} ${b}`} />
    </Svg>
  )
}

/** A disclosure chevron pointing right; its owner turns it (open, sort direction) with CSS. */
export function IconChevron(rest: P) {
  return (
    <Svg size={8} {...rest}>
      <path {...line} d="M2.5 1.5 5 4 2.5 6.5" />
    </Svg>
  )
}

/** A chevron pointing up, for a sorted column; `--desc` turns it. */
export function IconSort(rest: P) {
  return (
    <Svg size={7} {...rest}>
      <path {...line} d="M1 4.5 3.5 2 6 4.5" />
    </Svg>
  )
}

/** A solid triangle pointing right (a submenu) or down (a select, an open group). */
export function IconTriangle({ dir = 'right', ...rest }: P & { dir?: 'right' | 'down' }) {
  return dir === 'right' ? (
    <Svg size={7} w={4} h={7} {...rest}>
      <path fill="currentColor" d="M0 0v7l4-3.5z" />
    </Svg>
  ) : (
    <Svg size={7} w={7} h={4} {...rest}>
      <path fill="currentColor" d="M0 0h7L3.5 4z" />
    </Svg>
  )
}

/** Search: a ring and its handle. */
export function IconSearch(rest: P) {
  return (
    <Svg size={11} {...rest}>
      <circle {...line} cx="4.5" cy="4.5" r="3.5" />
      <path {...line} d="M7 7l3.5 3.5" />
    </Svg>
  )
}

/** Delete: a bin, square-cornered, its lid a line across the top. */
export function IconTrash({ size = 11, ...rest }: P & { size?: number }) {
  const r = size - 1.5
  return (
    <Svg size={size} {...rest}>
      <path {...line} d={`M1 2.5H${size - 1}M${size / 2 - 1} 2.5V.5h2v2M2.5 2.5V${r}H${size - 2.5}V2.5`} />
    </Svg>
  )
}

/** A time: a ring and two hands. */
export function IconClock({ size = 11, ...rest }: P & { size?: number }) {
  const c = size / 2
  return (
    <Svg size={size} {...rest}>
      <circle {...line} cx={c} cy={c} r={c - 1} />
      <path {...line} d={`M${c} ${c - (c - 2.5)}V${c}H${c + 2}`} />
    </Svg>
  )
}

/** Stop: a solid square. */
export function IconStop({ size = 8, ...rest }: P & { size?: number }) {
  // two pixels in from each edge, so both edges land on whole pixels at any size
  const side = size - 4
  return (
    <Svg size={size} {...rest}>
      <rect fill="currentColor" x={(size - side) / 2} y={(size - side) / 2} width={side} height={side} />
    </Svg>
  )
}

/** Run: a solid triangle. */
export function IconPlay(rest: P) {
  return (
    <Svg size={8} {...rest}>
      <path fill="currentColor" d="M2 1v6l5-3z" />
    </Svg>
  )
}

/** Done: a check, mitred at its corner. */
export function IconCheck(rest: P) {
  return (
    <Svg size={10} w={10} h={8} {...rest}>
      <path {...line} d="M1 4 3.5 6.5 9 1" />
    </Svg>
  )
}

/** A star: five points with mitred tips, 9px; outlined, or solid when `filled` (a row's star, the high-value flag). */
export function IconStar({ filled, ...rest }: P & { filled?: boolean }) {
  return (
    <Svg size={9} {...rest}>
      <path {...line} fill={filled ? 'currentColor' : 'none'} d="M4.5 .5 5.6 3.4H8.5L6.2 5.3 7 8.5 4.5 6.6 2 8.5 2.8 5.3.5 3.4H3.4Z" />
    </Svg>
  )
}

/** Map layers: three plates stacked. */
export function IconLayers(rest: P) {
  return (
    <Svg size={11} {...rest}>
      <path {...line} d="M5.5 1 10 3.5 5.5 6 1 3.5Z" />
      <path {...line} d="M1 5.5 5.5 8 10 5.5M1 7.5 5.5 10 10 7.5" />
    </Svg>
  )
}

/** Settings: three sliders with solid caps, the rail's settings glyph at 11px. */
export function IconSettings(rest: P) {
  return (
    <Svg size={11} {...rest}>
      <path {...line} d="M0 2.5h11M0 5.5h11M0 8.5h11" />
      <path fill="currentColor" d="M2 1h2v3H2zM6 4h2v3H6zM4 7h2v3H4z" />
    </Svg>
  )
}

/** Instruments: a dial's arc and its needle. */
export function IconGauge(rest: P) {
  return (
    <Svg size={11} {...rest}>
      <path {...line} d="M1.5 8.5a4 4 0 1 1 8 0M5.5 8.5 8 5" />
    </Svg>
  )
}

/** Duplicate: one square behind another. */
export function IconCopy(rest: P) {
  return (
    <Svg size={11} {...rest}>
      <path {...line} d="M3.5 3.5h7v7h-7zM1.5 7.5v-7h7" />
    </Svg>
  )
}

/** A route: a climbing zigzag. */
export function IconRoute({ size = 10, ...rest }: P & { size?: number }) {
  return (
    <Svg size={size} {...rest}>
      <path {...line} d={`M1 ${size - 1.5} 4 3.5l2.5 3L${size - 1} 1.5`} />
    </Svg>
  )
}

/** A sounding: a ring round a solid point. */
export function IconSounding(rest: P) {
  return (
    <Svg size={11} {...rest}>
      <circle {...line} cx="5.5" cy="5.5" r="4.5" />
      <rect fill="currentColor" x="4.5" y="4.5" width="2" height="2" />
    </Svg>
  )
}
