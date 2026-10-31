import { useEffect, useRef, useState } from 'react'
import type { DrawShape, DraftState } from '../map/ZoneDrawer'
import './ZoneDraftPanel.css'

interface Props {
  draft: DraftState
  onShape: (shape: DrawShape) => void
  onSetNode: (i: number, lat: number, lon: number) => void
  onInsertAfter: (i: number) => void
  onRemove: (i: number) => void
  onSelect: (i: number | null) => void
  onSetRadius: (radiusM: number) => void
  onFinish: () => void
  onCancel: () => void
}

/** Five decimals is about a metre: as exact as a coordinate off a map or a brief ever is. */
const DEG = (v: number) => v.toFixed(5)

const km = (m: number) => (m < 1000 ? `${Math.round(m)} m` : `${(m / 1000).toFixed(m < 10_000 ? 2 : 1)} km`)
const km2 = (m2: number) => {
  const v = m2 / 1e6
  return v < 0.01 ? `${Math.round(m2).toLocaleString()} m²` : `${v.toFixed(v < 10 ? 2 : 1)} km²`
}

/**
 * One editable degree value. Typing is local until it is committed (Enter or leaving the field), so
 * a half-typed "-7." is never parsed, and the value snaps back to the draft's if the edit is
 * refused — the draft stays the single source of truth.
 */
function DegreeField({
  value,
  label,
  onCommit,
  onFocus,
}: {
  value: number
  label: string
  onCommit: (v: number) => void
  onFocus: () => void
}) {
  const [text, setText] = useState(() => DEG(value))
  const editing = useRef(false)
  // Follow the draft whenever it moves underneath us — unless the operator is mid-edit.
  useEffect(() => {
    if (!editing.current) setText(DEG(value))
  }, [value])

  const commit = () => {
    editing.current = false
    const v = Number(text)
    if (Number.isFinite(v)) onCommit(v)
    else setText(DEG(value))
  }
  return (
    <input
      className="field draft__deg"
      aria-label={label}
      inputMode="decimal"
      value={text}
      onFocus={() => {
        editing.current = true
        onFocus()
      }}
      onChange={(e) => setText(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === 'Enter') {
          e.preventDefault()
          commit()
          e.currentTarget.blur()
        } else if (e.key === 'Escape') {
          editing.current = false
          setText(DEG(value))
          e.currentTarget.blur()
        }
        // Enter finishes the zone and Backspace drops a corner while the map has focus; neither
        // should happen while a number is being typed.
        e.stopPropagation()
      }}
    />
  )
}

/**
 * The draft being drawn, by the numbers: every node's exact coordinates, what the shape measures,
 * and the two ways out. It takes the right panel while drawing, and the zone's details take it after.
 *
 * Deliberately a view of `DraftState` only: it holds no copy of the shape, so a corner clicked on
 * the map and one typed here are the same edit through the same validation.
 */
export default function ZoneDraftPanel({
  draft,
  onShape,
  onSetNode,
  onInsertAfter,
  onRemove,
  onSelect,
  onSetRadius,
  onFinish,
  onCancel,
}: Props) {
  const { shape, nodes, legs, selected } = draft
  const leg = selected !== null ? legs[selected] : undefined

  return (
    <section className="draft" aria-label="Zone draft">
      <header className="draft__head">
        <span className="section-label">New zone</span>
        <div className="segmented draft__shape" role="group" aria-label="Zone shape">
          <button className="btn" aria-pressed={shape === 'polygon'} onClick={() => onShape('polygon')}>
            Polygon
          </button>
          <button className="btn" aria-pressed={shape === 'circle'} onClick={() => onShape('circle')}>
            Circle
          </button>
        </div>
      </header>

      {nodes.length === 0 ? (
        // Nothing to list yet: say what the first click does, and nothing else.
        <p className="draft__empty">{draft.status.text}</p>
      ) : (
        <>
          <div className="draft__grid">
            <span className="draft__col" />
            <span className="draft__col">Latitude</span>
            <span className="draft__col">Longitude</span>
            <span className="draft__col" />
            {nodes.map((n, i) => (
              <Row
                key={i}
                index={i}
                lat={n.lat}
                lon={n.lon}
                label={shape === 'circle' ? 'C' : String(i + 1)}
                selected={selected === i}
                removable={shape === 'polygon'}
                onSelect={() => onSelect(i)}
                onSetNode={onSetNode}
                onRemove={() => onRemove(i)}
              />
            ))}
          </div>

          {shape === 'circle' ? (
            <label className="draft__radius">
              <span className="draft__col">Radius</span>
              <RadiusField value={draft.radiusM} onCommit={onSetRadius} />
              <span className="draft__unit">m</span>
            </label>
          ) : (
            <button className="btn btn--quiet draft__add" onClick={() => onInsertAfter(nodes.length - 1)}>
              + Add corner
            </button>
          )}
        </>
      )}

      <footer className="draft__foot">
        <p className="draft__stats">
          {shape === 'circle'
            ? draft.radiusM
              ? `${km2(draft.areaM2)} · ${km(draft.perimeterM)} around`
              : '—'
            : nodes.length >= 3
              ? `${km2(draft.areaM2)} · ${km(draft.perimeterM)} perimeter`
              : `${nodes.length} of 3 corners`}
          {/* Only the selected node's leg: the other twenty are noise until one is being moved. */}
          {leg && ` · leg ${Math.round(leg.bearing).toString().padStart(3, '0')}° ${km(leg.lengthM)}`}
        </p>
        {/* With nothing placed the hint already stands where the list would be; don't say it twice. */}
        {(nodes.length > 0 || draft.status.error) && (
          <p className={`draft__hint${draft.status.error ? ' draft__hint--error' : ''}`}>{draft.status.text}</p>
        )}
        <div className="draft__actions">
          <button className="btn" title="Cancel (Esc)" onClick={onCancel}>
            Cancel
          </button>
          <button className="btn btn--primary" title="Finish (Enter)" disabled={!draft.canFinish} onClick={onFinish}>
            Finish
          </button>
        </div>
      </footer>
    </section>
  )
}

function Row({
  index,
  lat,
  lon,
  label,
  selected,
  removable,
  onSelect,
  onSetNode,
  onRemove,
}: {
  index: number
  lat: number
  lon: number
  label: string
  selected: boolean
  removable: boolean
  onSelect: () => void
  onSetNode: (i: number, lat: number, lon: number) => void
  onRemove: () => void
}) {
  return (
    <>
      <button
        className={`draft__n${selected ? ' draft__n--selected' : ''}`}
        onClick={onSelect}
        aria-label={`Node ${label}`}
        aria-pressed={selected}
      >
        {label}
      </button>
      <DegreeField value={lat} label={`Latitude of node ${label}`} onFocus={onSelect} onCommit={(v) => onSetNode(index, v, lon)} />
      <DegreeField value={lon} label={`Longitude of node ${label}`} onFocus={onSelect} onCommit={(v) => onSetNode(index, lat, v)} />
      {removable ? (
        <button className="btn btn--quiet btn--icon draft__drop" aria-label={`Remove node ${label}`} onClick={onRemove}>
          −
        </button>
      ) : (
        <span />
      )}
    </>
  )
}

/** The circle's radius in whole metres. Empty until the cursor or a typed value gives it one. */
function RadiusField({ value, onCommit }: { value: number | null; onCommit: (m: number) => void }) {
  const [text, setText] = useState(() => (value === null ? '' : String(Math.round(value))))
  const editing = useRef(false)
  useEffect(() => {
    if (!editing.current) setText(value === null ? '' : String(Math.round(value)))
  }, [value])
  const commit = () => {
    editing.current = false
    const v = Number(text)
    if (Number.isFinite(v) && v > 0) onCommit(v)
    else setText(value === null ? '' : String(Math.round(value)))
  }
  return (
    <input
      className="field draft__deg"
      aria-label="Radius in metres"
      inputMode="numeric"
      value={text}
      onFocus={() => (editing.current = true)}
      onChange={(e) => setText(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === 'Enter') {
          e.preventDefault()
          commit()
          e.currentTarget.blur()
        }
        e.stopPropagation()
      }}
    />
  )
}
