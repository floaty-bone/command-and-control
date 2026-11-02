import { ALERT_LEVEL_LABEL, isActive, worstLevel, type Alert } from '../data/alerts'
import type { Asset } from '../data/assets'
import { ruleOf, ruleWatches, type Rule } from '../data/rules'
import type { Task } from '../data/tasks'
import type { Team } from '../data/teams'
import { ago, type Track } from '../data/tracks'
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
  /** Asks, in a popover at the point given, whether to delete it. */
  onDelete: (x: number, y: number) => void
  /** The rules on this zone, and the orders they have given. */
  rules: Rule[]
  /** Who a rule can name to send. */
  teams: Team[]
  tasks: Task[]
  time: number
  onSetRule: (rule: Rule) => void
  onDeleteRule: (id: string) => void
  /** Set by a context-menu pick: focus the name. */
  intent: { type: 'rename'; n: number } | null
}

/**
 * The right panel for a selected zone. Mounted per zone and per menu request (App keys it by both), so the name draft
 * never carries over from one zone to the next. Delete is a tool in the header; it asks once, beside the tool.
 */
export default function ZoneDetail(props: Props) {
  const { zone, assets, tracks, alerts, onSelect, onRename, onSetKind, onDelete, intent } = props
  const { rules, teams, tasks, time, onSetRule, onDeleteRule } = props
  const active = alerts.filter((a) => a.zoneId === zone.id && isActive(a))
  const inside = [
    ...assets.filter((a) => contains(zone, a.lat, a.lon)).map((a) => ({ id: a.id, name: a.callsign })),
    ...tracks.filter((t) => contains(zone, t.lat, t.lon)).map((t) => ({ id: t.id, name: t.name })),
  ]

  // What its rules have sent, newest first: the firings, each one click from the asset it sent.
  const ids = new Set(rules.map((r) => r.id))
  const fired = tasks
    .filter((t) => ids.has(ruleOf(t) ?? ''))
    .reverse()
    .slice(0, 6)
  const callsign = (id: string) => assets.find((a) => a.id === id)?.callsign ?? '—'
  const addRule = () => onSetRule({ id: `r-${crypto.randomUUID()}`, zoneId: zone.id, hostileOnly: false, airOnly: false, enabled: true, responderId: '' })
  // Who a rule sends: the nearest, or an asset or team by name. One named and since gone reads so, and acts as nearest.
  const who = (r: Rule) => {
    const named = [...teams.map((t) => ({ value: t.id, label: t.name })), ...assets.filter((a) => !a.source).map((a) => ({ value: a.id, label: a.callsign }))]
    const gone = r.responderId && !named.some((o) => o.value === r.responderId) ? [{ value: r.responderId, label: 'Gone · Nearest' }] : []
    return [{ value: '', label: 'Nearest' }, ...gone, ...named]
  }
  const whoName = (r: Rule) => who(r).find((o) => o.value === r.responderId)?.label ?? 'Nearest'

  return (
    <aside className="inspector">
      <InspectorHead
        icon={<ZoneGlyph kind={zone.kind} level={worstLevel(active)} />}
        name={zone.name}
        sub={ZONE_KIND_LABEL[zone.kind]}
        rename={{ max: ZONE_NAME_MAX, onRename, focus: intent?.n }}
      >
        <Tool
          label="Delete zone (Del)"
          danger
          onClick={(e) => {
            const r = e.currentTarget.getBoundingClientRect()
            onDelete(r.right - 220, r.bottom + 4)
          }}
        >
          <TrashIcon />
        </Tool>
      </InspectorHead>

      <Section title="Zone">
        <Prop label="Kind">
          <Select id="zone-kind" value={zone.kind} options={KINDS.map((k) => ({ value: k, label: ZONE_KIND_LABEL[k] }))} onChange={onSetKind} />
        </Prop>
        <Prop label="Shape">{shapeSummary(zone)}</Prop>
        <Prop label="Area">{areaKm2(zone).toFixed(2)} km²</Prop>
      </Section>

      {/* Standing orders: a track entering sends the nearest asset that can to investigate it. */}
      <Section
        title="Rules"
        tools={
          <RowButton onClick={addRule} title="When a track enters, send an asset to investigate">
            Add
          </RowButton>
        }
      >
        {rules.length ? (
          rules.map((r) => (
            <div key={r.id} className="rule">
              <button
                className="rule__light"
                aria-pressed={r.enabled}
                aria-label={r.enabled ? 'Switch rule off' : 'Switch rule on'}
                title={r.enabled ? 'On: switch off' : 'Off: switch on'}
                onClick={() => onSetRule({ ...r, enabled: !r.enabled })}
              />
              <span
                className={`rule__text${r.enabled ? '' : ' rule__text--off'}`}
                title={`${ruleWatches(r)} entering send ${r.responderId ? `${whoName(r)}, or the nearest if it can't go,` : 'the nearest asset that can'} to investigate`}
              >
                {ruleWatches(r)}
              </span>
              <Select
                className={`rule__who${r.responderId ? ' rule__who--set' : ''}`}
                title="Who it sends: the nearest that can go, or an asset or team (a team's nearest free member)"
                value={r.responderId}
                options={who(r)}
                onChange={(responderId) => onSetRule({ ...r, responderId })}
              />
              <button className="rule__filter" aria-pressed={r.hostileOnly} title="Only tracks classified hostile" onClick={() => onSetRule({ ...r, hostileOnly: !r.hostileOnly })}>
                Hostile
              </button>
              <button className="rule__filter" aria-pressed={r.airOnly} title="Only tracks in the air" onClick={() => onSetRule({ ...r, airOnly: !r.airOnly })}>
                Air
              </button>
              <button className="team-member__remove rule__remove" aria-label="Delete rule" title="Delete rule" onClick={() => onDeleteRule(r.id)}>
                <svg width="8" height="8" viewBox="0 0 8 8" aria-hidden="true">
                  <path d="M1 1l6 6M7 1L1 7" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" />
                </svg>
              </button>
            </div>
          ))
        ) : (
          <p className="prop-empty">None</p>
        )}
        {fired.map((t) => (
          <button key={t.id} className="prop-pick" onClick={() => onSelect(t.assetId)} title={`${t.name}, given by a rule`}>
            {t.spec.type === 'investigate' ? t.spec.trackName : ''} <span className="prop-meta">→</span> {callsign(t.assetId)}
            <span className="prop-meta">{t.history?.[0] ? ago(time, t.history[0].at) : ''}</span>
          </button>
        ))}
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
