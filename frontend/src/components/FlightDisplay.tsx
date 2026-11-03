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
  /** The width it has, in whole pixels. */
  width: number
}

/**
 * The display's proportions, at its reference width. It is laid out at the width it is given, every
 * size scaled by the same factor and rounded to whole pixels, so it keeps an instrument's shape at any
 * width (the attitude indicator about as tall as it is wide, as on a 737's display) while every line
 * and figure lands on the pixel grid and stays sharp. Past `MAX_W` it stops growing.
 */
const REF_W = 264
const REF_H = 176
export const MAX_W = 440
/** The speed and altitude tapes, the same width so the sides match. */
const TAPE_W = 46
const VSI_W = 12
const GAP = 4
/** Left of the speed tape, as wide as the vertical speed scale right of the altitude tape: the two sides
    match, so the attitude indicator sits at the display's centre. */
const PAD = VSI_W
const HDG_H = 22
const TOP = 6

/** Type sizes at the reference width: scale labels, and the boxed readouts. Small and regular, hairline
    strokes and no frames around the figures. */
const LABEL_PX = 11
const READOUT_PX = 11

/** Units per reference pixel on each scale. */
const PX_PER_DEG_PITCH = 3.2
const PX_PER_KN = 2.2
const PX_PER_M = 0.55
const PX_PER_DEG_HDG = 3
/** The vertical speed scale's full deflection, metres a second. */
const VSI_MAX = 10

/** Sizes for one width: `n` scales a reference length to whole pixels, `line` to the centre of one. */
interface Grid {
  k: number
  n: (v: number) => number
  line: (v: number) => number
  /** A font size: the UI's 11px at full size, shrinking with the display when narrow (never below 8px). */
  font: (v: number) => number
}

const gridFor = (width: number): Grid => {
  const k = width / REF_W
  return {
    k,
    n: (v) => Math.round(v * k),
    line: (v) => Math.round(v * k) + 0.5,
    font: (v) => Math.min(v, Math.max(8, Math.round(v * k))),
  }
}

/**
 * The flight picture as a glass cockpit's primary flight display lays it out: attitude in the middle,
 * speed on a tape to its left, altitude on a tape to its right with vertical speed beside it, and
 * heading along the bottom. White symbols on a dark field; the sky and ground muted, so the picture is
 * read rather than noticed.
 */
export default function FlightDisplay({ attitude, speed, alt, heading, width: given }: Props) {
  const id = useId().replace(/:/g, '')
  const width = Math.min(MAX_W, Math.max(REF_W / 2, Math.floor(given)))
  const g = gridFor(width)
  const height = g.n(REF_H)
  const adiX = g.n(PAD + TAPE_W + GAP)
  const adiW = width - 2 * adiX
  const top = g.n(TOP)
  const hdgH = g.n(HDG_H)
  const adiH = height - top - hdgH - g.n(GAP)
  const cx = adiX + Math.round(adiW / 2)
  const cy = top + Math.round(adiH / 2)
  const tapeW = g.n(TAPE_W)
  const speedX = g.n(PAD)
  const altX = adiX + adiW + g.n(GAP)
  const vsiX = altX + tapeW
  const hdgY = height - hdgH

  return (
    <svg className="pfd" width={width} height={height} viewBox={`0 0 ${width} ${height}`} aria-label="Flight display">
      <defs>
        <clipPath id={`${id}-adi`}>
          <rect x={adiX} y={top} width={adiW} height={adiH} />
        </clipPath>
        <clipPath id={`${id}-spd`}>
          <rect x={speedX} y={top} width={tapeW} height={adiH} />
        </clipPath>
        <clipPath id={`${id}-alt`}>
          <rect x={altX} y={top} width={tapeW} height={adiH} />
        </clipPath>
        <clipPath id={`${id}-hdg`}>
          <rect x={adiX} y={hdgY} width={adiW} height={hdgH} />
        </clipPath>
      </defs>

      <Adi g={g} clip={`url(#${id}-adi)`} attitude={attitude} x={adiX} y={top} w={adiW} h={adiH} cx={cx} cy={cy} />
      <Tape
        g={g}
        clip={`url(#${id}-spd)`}
        x={speedX}
        y={top}
        w={tapeW}
        h={adiH}
        cy={cy}
        value={speed}
        pxPer={PX_PER_KN}
        tick={10}
        label={20}
        side="left"
        floor={0}
      />
      <Tape g={g} clip={`url(#${id}-alt)`} x={altX} y={top} w={tapeW} h={adiH} cy={cy} value={alt} pxPer={PX_PER_M} tick={20} label={100} side="right" />
      <Vsi g={g} x={vsiX} cy={cy} h={adiH} vs={attitude.verticalSpeed} />
      <HeadingTape g={g} clip={`url(#${id}-hdg)`} x={adiX} y={hdgY} w={adiW} h={hdgH} heading={heading} />
    </svg>
  )
}

/** An angle to a tenth of a degree, signed, with a true minus. */
const fig = (deg: number) => `${deg > 0 ? '+' : deg < 0 ? '−' : ''}${Math.abs(deg).toFixed(1)}°`

/** The attitude indicator: the horizon rolled by bank and moved by pitch behind a fixed aircraft symbol. */
function Adi(props: { g: Grid; clip: string; attitude: Attitude; x: number; y: number; w: number; h: number; cx: number; cy: number }) {
  const { g, clip, attitude, x, y, w, h, cx, cy } = props
  const perDeg = PX_PER_DEG_PITCH * g.k
  const big = Math.max(w, h) * 3
  const label = g.font(LABEL_PX)
  const rungs = []
  for (let p = -30; p <= 30; p += 5) {
    if (p === 0) continue
    // Rungs sit on half pixels in the unrolled picture, so level flight draws them sharp.
    const ry = Math.round(cy - p * perDeg) + 0.5
    const half = g.n(p % 10 === 0 ? 18 : 8)
    rungs.push(
      <g key={p}>
        <line x1={cx - half} y1={ry} x2={cx + half} y2={ry} />
        {p % 10 === 0 && (
          <text x={cx + half + g.n(4)} y={ry + Math.round(label * 0.35)} fontSize={label}>
            {Math.abs(p)}
          </text>
        )}
      </g>,
    )
  }
  const bankR = Math.min(w, h) / 2 - g.n(6)
  const wing = g.n(34)
  const wingIn = g.n(14)
  const bar = Math.max(4, g.n(5))
  return (
    <g clipPath={clip}>
      {/* The world: rotated by the bank about the centre, then moved by the pitch. */}
      <g transform={`rotate(${-attitude.roll} ${cx} ${cy}) translate(0 ${attitude.pitch * perDeg})`}>
        <rect className="pfd__sky" x={cx - big} y={cy - big} width={big * 2} height={big} />
        <rect className="pfd__ground" x={cx - big} y={cy} width={big * 2} height={big} />
        <line className="pfd__horizon" x1={cx - big} y1={cy + 0.5} x2={cx + big} y2={cy + 0.5} />
        <g className="pfd__ladder">{rungs}</g>
      </g>
      {/* The bank scale stays fixed; its pointer turns with the sky, as a Boeing's does. */}
      <g className="pfd__bank">
        {[-60, -45, -30, -20, -10, 0, 10, 20, 30, 45, 60].map((b) => (
          <line key={b} x1={cx + 0.5} y1={cy - bankR} x2={cx + 0.5} y2={cy - bankR + g.n(b % 30 === 0 ? 7 : 4)} transform={`rotate(${b} ${cx} ${cy})`} />
        ))}
        <path
          className="pfd__bank-pointer"
          d={`M${cx + 0.5} ${cy - bankR + 1} l${-g.n(4)} ${g.n(7)} h${g.n(8)}z`}
          transform={`rotate(${-attitude.roll} ${cx} ${cy})`}
        />
      </g>
      {/* Pitch and bank as figures, quiet in the corners, left out when the display is too narrow for them: the sign says which way (nose up, right wing down). */}
      {w >= 150 && (
        <>
          <text className="pfd__attitude" x={x + g.n(6)} y={y + label + g.n(4)} fontSize={label}>
            {`Pitch ${fig(attitude.pitch)}`}
          </text>
          <text className="pfd__attitude" x={x + w - g.n(6)} y={y + label + g.n(4)} textAnchor="end" fontSize={label}>
            {`Roll ${fig(attitude.roll)}`}
          </text>
        </>
      )}
      {/* The aircraft: two hairline wings and a centre square, fixed, drawn on whole pixels. */}
      <g className="pfd__aircraft">
        <path d={`M${cx - wing} ${cy + 0.5} H${cx - wingIn + 0.5} V${cy + bar}`} />
        <path d={`M${cx + wing} ${cy + 0.5} H${cx + wingIn + 0.5} V${cy + bar}`} />
        <rect x={cx - 1} y={cy - 1} width="3" height="3" />
      </g>
    </g>
  )
}

/** A moving scale with the current value boxed at its middle, as the speed and altitude tapes are. */
function Tape(props: {
  g: Grid
  clip: string
  x: number
  y: number
  w: number
  h: number
  cy: number
  value: number
  pxPer: number
  tick: number
  label: number
  side: 'left' | 'right'
  floor?: number
}) {
  const { g, clip, x, y, w, h, cy, value, pxPer, tick, label, side, floor } = props
  const perUnit = pxPer * g.k
  const span = h / 2 / perUnit
  const font = g.font(LABEL_PX)
  const marks = []
  for (let v = Math.ceil((value - span) / tick) * tick; v <= value + span; v += tick) {
    if (floor !== undefined && v < floor) continue
    const my = Math.round(cy - (v - value) * perUnit) + 0.5
    // Clear of the current value, so it needs no box to stand on.
    if (Math.abs(my - cy) < g.n(11)) continue
    const labelled = v % label === 0
    // The ticks sit on the side facing the attitude indicator.
    const edge = side === 'left' ? x + w - 0.5 : x + 0.5
    const len = g.n(labelled ? 6 : 3)
    marks.push(
      <g key={v}>
        <line x1={edge} y1={my} x2={side === 'left' ? edge - len : edge + len} y2={my} />
        {labelled && (
          <text
            x={side === 'left' ? x + w - g.n(9) : x + g.n(9)}
            y={my + Math.round(font * 0.35)}
            textAnchor={side === 'left' ? 'end' : 'start'}
            fontSize={font}
          >
            {v}
          </text>
        )}
      </g>,
    )
  }
  const readout = g.font(READOUT_PX)
  return (
    <g className="pfd__tape">
      <rect className="pfd__tape-bg" x={x} y={y} width={w} height={h} />
      <g clipPath={clip}>{marks}</g>
      <path
        className="pfd__pointer"
        d={side === 'left' ? `M${x + w} ${cy + 0.5} l${-g.n(4)} ${-g.n(3)} v${g.n(6)}z` : `M${x} ${cy + 0.5} l${g.n(4)} ${-g.n(3)} v${g.n(6)}z`}
      />
      <text
        className="pfd__readout-text"
        x={side === 'left' ? x + w - g.n(5) : x + g.n(5)}
        y={cy + Math.round(readout * 0.36)}
        textAnchor={side === 'left' ? 'end' : 'start'}
        fontSize={readout}
      >
        {Math.round(value)}
      </text>
    </g>
  )
}

/** Vertical speed: a needle from the centre, up for climbing, its scale ±10 m/s. */
function Vsi({ g, x, cy, h, vs }: { g: Grid; x: number; cy: number; h: number; vs: number }) {
  const half = h / 2 - g.n(8)
  const y = cy - (Math.max(-VSI_MAX, Math.min(VSI_MAX, vs)) / VSI_MAX) * half
  return (
    <g className="pfd__vsi">
      {[-10, -5, 0, 5, 10].map((v) => {
        const ty = Math.round(cy - (v / VSI_MAX) * half) + 0.5
        return <line key={v} x1={x + g.n(2)} y1={ty} x2={x + g.n(v === 0 ? 7 : 5)} y2={ty} />
      })}
      <line className="pfd__vsi-needle" x1={x + g.n(2)} y1={cy + 0.5} x2={x + g.n(10)} y2={y} />
    </g>
  )
}

/** Heading along the bottom: a tape with the heading boxed at its centre, as the other tapes have theirs. */
function HeadingTape({ g, clip, x, y, w, h, heading }: { g: Grid; clip: string; x: number; y: number; w: number; h: number; heading: number }) {
  const cx = x + Math.round(w / 2)
  const perDeg = PX_PER_DEG_HDG * g.k
  const span = w / 2 / perDeg
  const font = g.font(LABEL_PX)
  const marks = []
  for (let d = Math.ceil((heading - span) / 5) * 5; d <= heading + span; d += 5) {
    const deg = ((d % 360) + 360) % 360
    const hx = Math.round(cx + (d - heading) * perDeg) + 0.5
    const labelled = deg % 30 === 0
    if (Math.abs(hx - cx) < g.n(24)) continue
    const name = deg === 0 ? 'N' : deg === 90 ? 'E' : deg === 180 ? 'S' : deg === 270 ? 'W' : String(deg / 10)
    marks.push(
      <g key={d}>
        <line x1={hx} y1={y} x2={hx} y2={y + g.n(labelled ? 5 : deg % 10 === 0 ? 4 : 2)} />
        {labelled && (
          <text x={hx} y={y + g.n(15)} textAnchor="middle" fontSize={font}>
            {name}
          </text>
        )}
      </g>,
    )
  }
  const readout = g.font(READOUT_PX)
  return (
    <g className="pfd__hdg">
      <rect className="pfd__tape-bg" x={x} y={y} width={w} height={h} />
      <g clipPath={clip}>{marks}</g>
      <text className="pfd__readout-text" x={cx} y={y + g.n(2) + Math.round((h - g.n(5)) / 2 + readout * 0.36)} textAnchor="middle" fontSize={readout}>
        {String(Math.round(((heading % 360) + 360) % 360)).padStart(3, '0')}°
      </text>
    </g>
  )
}
