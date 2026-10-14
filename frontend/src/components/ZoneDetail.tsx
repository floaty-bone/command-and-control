import { useEffect, useRef, useState } from 'react'
import { ALERT_LEVEL_LABEL, isActive, worstLevel, type Alert } from '../data/alerts'
import type { Asset } from '../data/assets'
import type { Track } from '../data/tracks'
import {
  areaKm2,
  contains,
  shapeSummary,
  ZONE_KIND_LABEL,
  ZONE_NAME_MAX,
  type Zone,
  type ZoneKind,
} from '../data/zones'
import Select from './Select'
import ZoneGlyph from './ZoneGlyph'
import './DetailPanel.css'

const KINDS: ZoneKind[] = ['keepIn', 'keepOut', 'watch', 'loiter']

interface Props {
  zone: Zone
  assets: Asset[]
  tracks: Track[]
  alerts: Alert[]
  /** Selects something listed as inside the zone. */
  onSelect: (id: string) => void
  onRename: (name: string) => void
  onSetKind: (kind: ZoneKind) => void
  onDelete: () => void
  /** Set by a context-menu pick: focus the name, or open the delete confirmation. */
  intent: { type: 'rename' | 'delete'; n: number } | null
}

/**
 * The right panel for a selected zone. Mounted per zone and per menu request (App keys it by both), so the name draft and
 * the delete confirmation never carry over from one zone to the next.
 */
export default function ZoneDetail({ zone, assets, tracks, alerts, onSelect, onRename, onSetKind, onDelete, intent }: Props) {
  const [name, setName] = useState(zone.name)
  const [confirming, setConfirming] = useState(intent?.type === 'delete')
  const nameField = useRef<HTMLInputElement>(null)
  useEffect(() => {
    if (intent?.type !== 'rename') return
    nameField.current?.focus()
    nameField.current?.select()
  }, [intent])
  const active = alerts.filter((a) => a.zoneId === zone.id && isActive(a))
  const inside = [
    ...assets.filter((a) => contains(zone, a.lat, a.lon)).map((a) => ({ id: a.id, name: a.callsign })),
    ...tracks.filter((t) => contains(zone, t.lat, t.lon)).map((t) => ({ id: t.id, name: t.name })),
  ]

  // Committed on Enter or leaving the field; Esc puts it back. An empty name isn't a name.
  const commit = () => {
    const next = name.trim()
    if (next && next !== zone.name) onRename(next)
    else setName(zone.name)
  }

  return (
    <aside className="inspector">
      <div className="inspector__head">
        <ZoneGlyph kind={zone.kind} level={worstLevel(active)} />
        <div className="inspector__title">
          <h2 className="inspector__name">{zone.name}</h2>
          <p className="inspector__sub">{ZONE_KIND_LABEL[zone.kind]}</p>
        </div>
      </div>

      <div className="inspector__section">
        <label className="section-label" htmlFor="zone-name">
          Name
        </label>
        <input
          id="zone-name"
          ref={nameField}
          className="field"
          value={name}
          maxLength={ZONE_NAME_MAX}
          spellCheck={false}
          onChange={(e) => setName(e.target.value)}
          onBlur={commit}
          onKeyDown={(e) => {
            if (e.key === 'Enter') e.currentTarget.blur()
            if (e.key === 'Escape') {
              setName(zone.name)
              e.currentTarget.blur()
            }
          }}
        />
        <label className="section-label" htmlFor="zone-kind">
          Kind
        </label>
        <Select
          id="zone-kind"
          value={zone.kind}
          options={KINDS.map((k) => ({ value: k, label: ZONE_KIND_LABEL[k] }))}
          onChange={onSetKind}
        />
      </div>

      <dl className="inspector__rows">
        <div className="inspector__row">
          <dt>Shape</dt>
          <dd className="mono">{shapeSummary(zone)}</dd>
        </div>
        <div className="inspector__row">
          <dt>Area</dt>
          <dd className="mono">{areaKm2(zone).toFixed(2)} km²</dd>
        </div>
        <div className="inspector__row inspector__row--list">
          <dt>Inside</dt>
          <dd>
            {inside.length
              ? inside.map((x) => (
                  <button key={x.id} className="inspector__link mono" onClick={() => onSelect(x.id)}>
                    {x.name}
                  </button>
                ))
              : <span className="mono">Nothing</span>}
          </dd>
        </div>
        <div className="inspector__row inspector__row--list">
          <dt>Alerts</dt>
          <dd>
            {active.length
              ? active.map((a) => (
                  <button key={a.id} className="inspector__link mono" onClick={() => onSelect(a.subjectId)}>
                    {ALERT_LEVEL_LABEL[a.level]} · {a.subject}
                  </button>
                ))
              : <span className="mono">None</span>}
          </dd>
        </div>
      </dl>

      <div className="inspector__actions inspector__actions--stacked">
        {confirming ? (
          <>
            <p className="inspector__note">
              Delete {zone.name}? Its alerts clear with it. This can't be undone.
            </p>
            <div className="inspector__buttons">
              <button className="btn" onClick={() => setConfirming(false)}>
                Cancel
              </button>
              <button className="btn btn--destructive" onClick={onDelete}>
                Delete
              </button>
            </div>
          </>
        ) : (
          <button className="btn btn--quiet-destructive" onClick={() => setConfirming(true)}>
            Delete Zone
          </button>
        )}
      </div>
    </aside>
  )
}
