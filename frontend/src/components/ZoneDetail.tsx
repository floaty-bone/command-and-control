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
import { InspectorHead, Prop, RowButton, Section, Tool, TrashIcon } from './Inspector'
import Select from './Select'
import ZoneGlyph from './ZoneGlyph'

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

/** Whether a key press is someone typing, which no shortcut should take. */
const typing = (e: KeyboardEvent) => e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement

/**
 * The right panel for a selected zone. Mounted per zone and per menu request (App keys it by both), so the name draft and
 * the delete confirmation never carry over from one zone to the next.
 *
 * Delete is a tool in the header, and the Delete key, as in any editor; either asks once in a strip
 * under the header, where Enter confirms and Esc keeps the zone.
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
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (typing(e)) return
      if (!confirming && e.key === 'Delete') setConfirming(true)
      else if (confirming && e.key === 'Enter') onDelete()
      else if (confirming && e.key === 'Escape') setConfirming(false)
      else return
      e.preventDefault()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [confirming, onDelete])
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
      <InspectorHead icon={<ZoneGlyph kind={zone.kind} level={worstLevel(active)} />} name={zone.name} sub={ZONE_KIND_LABEL[zone.kind]}>
        <Tool label="Delete zone (Del)" danger pressed={confirming} onClick={() => setConfirming(!confirming)}>
          <TrashIcon />
        </Tool>
      </InspectorHead>
      {confirming && (
        <div className="inspector__strip inspector__strip--danger" role="alertdialog" aria-label="Delete zone">
          <span className="inspector__strip-text">
            Delete <strong>{zone.name}</strong>? Its alerts clear with it.
          </span>
          <RowButton onClick={() => setConfirming(false)} title="Keep it (Esc)">
            Cancel
          </RowButton>
          <button className="btn prop-button prop-button--danger" title="Delete (Enter)" onClick={onDelete}>
            Delete
          </button>
        </div>
      )}

      <Section title="Zone">
        <Prop label="Name">
          <input
            id="zone-name"
            ref={nameField}
            className="field"
            aria-label="Name"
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
        </Prop>
        <Prop label="Kind">
          <Select id="zone-kind" value={zone.kind} options={KINDS.map((k) => ({ value: k, label: ZONE_KIND_LABEL[k] }))} onChange={onSetKind} />
        </Prop>
        <Prop label="Shape">{shapeSummary(zone)}</Prop>
        <Prop label="Area">{areaKm2(zone).toFixed(2)} km²</Prop>
      </Section>

      {/* What's in it and what it's raising, each one click from being selected. */}
      <Section title="Inside">
        {inside.length ? (
          inside.map((x) => (
            <button key={x.id} className="prop-pick" onClick={() => onSelect(x.id)}>
              {x.name}
            </button>
          ))
        ) : (
          <p className="prop-empty">Nothing</p>
        )}
      </Section>

      <Section title="Alerts">
        {active.length ? (
          active.map((a) => (
            <button key={a.id} className="prop-pick" onClick={() => onSelect(a.subjectId)}>
              {a.subject}
              <span className="prop-meta">{ALERT_LEVEL_LABEL[a.level]}</span>
            </button>
          ))
        ) : (
          <p className="prop-empty">None</p>
        )}
      </Section>
    </aside>
  )
}
