import { useId } from 'react'
import type { Attitude } from '../data/vehicleTelemetry'
import './FlightDisplay.css'

interface Props {
  attitude: Attitude
  /** Knots. */
  speed: number
  /** Metres. */
  alt: number
  /** Degrees from north. */
  heading: number
}

/**
 * The display is drawn at one size and scaled evenly to the width it is given, so it keeps an
 * instrument's proportions however wide the panel or window is: the attitude indicator about as tall as
 * it is wide, as on a 737's display, never stretched.
 */
const WIDTH = 264
const HEIGHT = 176
const SPEED_W = 46
const ALT_W = 46
const VSI_W = 12
const GAP = 4
/** Left of the speed tape, as wide as the vertical speed scale right of the altitude tape: the two sides
    match, so the attitude indicator sits at the display's centre. */
const PAD = VSI_W
const HDG_H = 22
const TOP = 6

/** Pixels per unit on each scale. */
const PX_PER_DEG_PITCH = 3.2
const PX_PER_KN = 2.2
const PX_PER_M = 0.55
const PX_PER_DEG_HDG = 3
/** The vertical speed scale's full deflection, metres a second. */
const VSI_MAX = 10

/**
 * The flight picture as a glass cockpit's primary flight display lays it out: attitude in the middle,
 * speed on a tape to its left, altitude on a tape to its right with vertical speed beside it, and
 * heading along the bottom. White symbols on a dark field; the sky and ground muted, so the picture is
 * read rather than noticed.
 */
export default function FlightDisplay({ attitude, speed, alt, heading }: Props) {
  const width = WIDTH
  const id = useId().replace(/:/g, '')
  const adiX = PAD + SPEED_W + GAP
  const adiW = width - 2 * adiX
  const adiH = HEIGHT - TOP - HDG_H - GAP
  const cx = adiX + adiW / 2
  const cy = TOP + adiH / 2
  const altX = adiX + adiW + GAP
  const vsiX = altX + ALT_W
  const hdgY = HEIGHT - HDG_H

  return (
    <svg className="pfd" viewBox={`0 0 ${width} ${HEIGHT}`} aria-label="Flight display">
      <defs>
        <clipPath id={`${id}-adi`}>
          <rect x={adiX} y={TOP} width={adiW} height={adiH} rx="3" />
        </clipPath>
        <clipPath id={`${id}-spd`}>
          <rect x={PAD} y={TOP} width={SPEED_W} height={adiH} />
        </clipPath>
        <clipPath id={`${id}-alt`}>
          <rect x={altX} y={TOP} width={ALT_W} height={adiH} />
        </clipPath>
        <clipPath id={`${id}-hdg`}>
          <rect x={adiX} y={hdgY} width={adiW} height={HDG_H} />
        </clipPath>
      </defs>

      <Adi clip={`url(#${id}-adi)`} attitude={attitude} x={adiX} w={adiW} cx={cx} cy={cy} h={adiH} />
      <Tape clip={`url(#${id}-spd)`} x={PAD} w={SPEED_W} cy={cy} h={adiH} value={speed} pxPer={PX_PER_KN} tick={10} label={20} side="left" floor={0} />
      <Tape clip={`url(#${id}-alt)`} x={altX} w={ALT_W} cy={cy} h={adiH} value={alt} pxPer={PX_PER_M} tick={20} label={100} side="right" />
      <Vsi x={vsiX} cy={cy} h={adiH} vs={attitude.verticalSpeed} />
      <HeadingTape clip={`url(#${id}-hdg)`} x={adiX} y={hdgY} w={adiW} heading={heading} />
    </svg>
  )
}

/** The attitude indicator: the horizon rolled by bank and moved by pitch behind a fixed aircraft symbol. */
function Adi({ clip, attitude, x, w, cx, cy, h }: { clip: string; attitude: Attitude; x: number; w: number; cx: number; cy: number; h: number }) {
  const shift = attitude.pitch * PX_PER_DEG_PITCH
  const big = Math.max(w, h) * 3
  const rungs = []
  for (let p = -30; p <= 30; p += 5) {
    if (p === 0) continue
    const y = cy - p * PX_PER_DEG_PITCH
    const half = p % 10 === 0 ? 18 : 8
    rungs.push(
      <g key={p}>
        <line x1={cx - half} y1={y} x2={cx + half} y2={y} />
        {p % 10 === 0 && (
          <>
            <text x={cx - half - 3} y={y + 3} textAnchor="end">
              {Math.abs(p)}
            </text>
            <text x={cx + half + 3} y={y + 3}>
              {Math.abs(p)}
            </text>
          </>
        )}
      </g>,
    )
  }
  const bankR = Math.min(w, h) / 2 - 6
  return (
    <g clipPath={clip}>
      {/* The world: rotated by the bank about the centre, then moved by the pitch. */}
      <g transform={`rotate(${-attitude.roll} ${cx} ${cy}) translate(0 ${shift})`}>
        <rect className="pfd__sky" x={cx - big} y={cy - big} width={big * 2} height={big} />
        <rect className="pfd__ground" x={cx - big} y={cy} width={big * 2} height={big} />
        <line className="pfd__horizon" x1={cx - big} y1={cy} x2={cx + big} y2={cy} />
        <g className="pfd__ladder">{rungs}</g>
      </g>
      {/* The bank scale stays fixed; its pointer turns with the sky, as a Boeing's does. */}
      <g className="pfd__bank">
        {[-60, -45, -30, -20, -10, 0, 10, 20, 30, 45, 60].map((b) => (
          <line key={b} x1={cx} y1={cy - bankR} x2={cx} y2={cy - bankR + (b % 30 === 0 ? 7 : 4)} transform={`rotate(${b} ${cx} ${cy})`} />
        ))}
        <path className="pfd__bank-pointer" d={`M${cx} ${cy - bankR + 1} l-4 7 h8z`} transform={`rotate(${-attitude.roll} ${cx} ${cy})`} />
      </g>
      {/* The aircraft: two wing bars and a centre square, fixed. */}
      <g className="pfd__aircraft">
        <path d={`M${cx - 34} ${cy - 1.5} h20 v6 h-4 v-2.5 h-16z`} />
        <path d={`M${cx + 34} ${cy - 1.5} h-20 v6 h4 v-2.5 h16z`} />
        <rect x={cx - 2} y={cy - 2} width="4" height="4" />
      </g>
      <rect className="pfd__frame" x={x + 0.5} y={TOP + 0.5} width={w - 1} height={h - 1} rx="3" />
    </g>
  )
}

/** A moving scale with the current value boxed at its middle, as the speed and altitude tapes are. */
function Tape(props: { clip: string; x: number; w: number; cy: number; h: number; value: number; pxPer: number; tick: number; label: number; side: 'left' | 'right'; floor?: number }) {
  const { clip, x, w, cy, h, value, pxPer, tick, label, side, floor } = props
  const span = h / 2 / pxPer
  const first = Math.ceil((value - span) / tick) * tick
  const marks = []
  for (let v = first; v <= value + span; v += tick) {
    if (floor !== undefined && v < floor) continue
    const y = cy - (v - value) * pxPer
    const labelled = v % label === 0
    // The ticks sit on the side facing the attitude indicator.
    const tx = side === 'left' ? x + w : x
    const len = labelled ? 6 : 3
    marks.push(
      <g key={v}>
        <line x1={tx} y1={y} x2={side === 'left' ? tx - len : tx + len} y2={y} />
        {labelled && (
          <text x={side === 'left' ? x + w - 9 : x + 9} y={y + 3.5} textAnchor={side === 'left' ? 'end' : 'start'}>
            {v}
          </text>
        )}
      </g>,
    )
  }
  const boxH = 16
  return (
    <g className="pfd__tape">
      <rect className="pfd__tape-bg" x={x} y={TOP} width={w} height={h} />
      <g clipPath={clip}>{marks}</g>
      <rect className="pfd__readout" x={x + 0.5} y={cy - boxH / 2 + 0.5} width={w - 1} height={boxH - 1} />
      <text className="pfd__readout-text" x={side === 'left' ? x + w - 5 : x + 5} y={cy + 4} textAnchor={side === 'left' ? 'end' : 'start'}>
        {Math.round(value)}
      </text>
    </g>
  )
}

/** Vertical speed: a needle from the centre, up for climbing, its scale ±10 m/s. */
function Vsi({ x, cy, h, vs }: { x: number; cy: number; h: number; vs: number }) {
  const half = h / 2 - 8
  const y = cy - (Math.max(-VSI_MAX, Math.min(VSI_MAX, vs)) / VSI_MAX) * half
  return (
    <g className="pfd__vsi">
      {[-10, -5, 0, 5, 10].map((v) => (
        <line key={v} x1={x + 2} y1={cy - (v / VSI_MAX) * half} x2={x + (v === 0 ? 7 : 5)} y2={cy - (v / VSI_MAX) * half} />
      ))}
      <line className="pfd__vsi-needle" x1={x + 2} y1={cy} x2={x + 10} y2={y} />
    </g>
  )
}

/** Heading along the bottom: a tape with the heading boxed at its centre, as the other tapes have theirs. */
function HeadingTape({ clip, x, y, w, heading }: { clip: string; x: number; y: number; w: number; heading: number }) {
  const cx = x + w / 2
  const span = w / 2 / PX_PER_DEG_HDG
  const marks = []
  for (let d = Math.ceil((heading - span) / 5) * 5; d <= heading + span; d += 5) {
    const deg = ((d % 360) + 360) % 360
    const hx = cx + (d - heading) * PX_PER_DEG_HDG
    const labelled = deg % 30 === 0
    const name = deg === 0 ? 'N' : deg === 90 ? 'E' : deg === 180 ? 'S' : deg === 270 ? 'W' : String(deg / 10)
    marks.push(
      <g key={d}>
        <line x1={hx} y1={y} x2={hx} y2={y + (labelled ? 5 : deg % 10 === 0 ? 3.5 : 2)} />
        {labelled && (
          <text x={hx} y={y + 15} textAnchor="middle">
            {name}
          </text>
        )}
      </g>,
    )
  }
  return (
    <g className="pfd__hdg">
      <rect className="pfd__tape-bg" x={x} y={y} width={w} height={HDG_H} />
      <g clipPath={clip}>{marks}</g>
      <rect className="pfd__readout" x={cx - 17.5} y={y + 2.5} width="35" height={HDG_H - 5} />
      <text className="pfd__readout-text" x={cx} y={y + 15} textAnchor="middle">
        {String(Math.round(((heading % 360) + 360) % 360)).padStart(3, '0')}°
      </text>
    </g>
  )
}
