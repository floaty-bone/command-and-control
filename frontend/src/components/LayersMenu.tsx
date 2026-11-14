import { useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import type { MapDisplay, MapLayers } from '../lib/useMapStyle'
import type { Layers } from '../lib/useLayers'
import { ageText, groupsOf, isOld, MAP_GROUP, runName, sourceState, stateText, type LayerItem, type Source } from '../data/sources'
import type { WeatherSettings } from '../lib/useWeather'
import { carries, FIELDS } from '../map/weather/wxFields'
import { hazardRunsOf, isObservation, runsOf } from '../map/weather/wxData'

interface Props {
  /** The map's own detail: the menu's first group. */
  display: MapDisplay
  onDisplay: (d: MapDisplay) => void
  /** The terrain style draws the map's own detail; satellite imagery has its own baked in. */
  terrain: boolean
  sources: Source[]
  layers: Layers
  /** The weather drawn: wind and one field, from the models' grids (WEATHER_PLAN.md step 2). */
  weather: WeatherSettings
  onWeather: (change: Partial<WeatherSettings>) => void
  /** Seconds, on the node's clock, for each source's age. */
  time: number
  /** Opens a source, or an item found by the filter, in the inspector. */
  onSelect: (id: string) => void
}

/** The map's own detail, as today's map settings had it (DATA_SOURCES_PLAN decision 1). */
const MAP_LAYERS: { key: keyof MapLayers; label: string }[] = [
  { key: 'places', label: 'Place names' },
  { key: 'peaks', label: 'Peaks' },
  { key: 'roads', label: 'Roads' },
  { key: 'rivers', label: 'Rivers' },
  { key: 'builtUp', label: 'Built-up areas' },
  { key: 'buildings', label: 'Buildings' },
  { key: 'contours', label: 'Contour lines' },
]

/** Items the filter lists at most, below the layers it matches. */
const FOUND_MAX = 8

/** Three sheets stacked: what is drawn on the map. */
const LayersIcon = () => (
  <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden>
    <path d="M6 1.5 11 4 6 6.5 1 4Z" fill="none" stroke="currentColor" strokeLinejoin="round" />
    <path d="M1 6.25 6 8.75 11 6.25M1 8.5 6 11 11 8.5" fill="none" stroke="currentColor" strokeLinejoin="round" strokeLinecap="round" />
  </svg>
)

/** A small square that shows its own state: hollow off, filled with a tick on, a bar when some are. */
const Check = ({ on }: { on: boolean | 'some' }) => (
  <svg className="map-settings__check" width="10" height="10" viewBox="0 0 10 10" aria-hidden data-on={on !== false}>
    <rect x="0.5" y="0.5" width="9" height="9" rx="1.5" />
    {on === true && <path d="M2.5 5.2l1.6 1.6 3.4-3.6" />}
    {on === 'some' && <path d="M2.75 5h4.5" />}
  </svg>
)

/**
 * Which groups the operator has folded, by name, kept across reloads; `/sources` after a group's name is its
 * Sources line. The map's own detail, terrain and every Sources line start folded: looked at once, not every day.
 */
const FOLD_KEY = 'layers-menu-folded'
const FOLDED_FIRST = new Set([MAP_GROUP, 'Terrain'])
function readFolds(): Record<string, boolean> {
  try {
    const v = JSON.parse(localStorage.getItem(FOLD_KEY) ?? '{}')
    return v && typeof v === 'object' ? v : {}
  } catch {
    return {}
  }
}

/** A fold's chevron, pointing down when open. */
const Chevron = ({ open }: { open: boolean }) => (
  <svg className="layers-menu__chevron" width="8" height="8" viewBox="0 0 8 8" aria-hidden data-open={open}>
    <path d="M2 1.5 5 4 2 6.5" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" />
  </svg>
)

const Fold = ({ open, label, onClick }: { open: boolean; label: string; onClick: () => void }) => (
  <button className="layers-menu__fold" aria-expanded={open} aria-label={`${open ? 'Fold' : 'Unfold'} ${label}`} onClick={onClick}>
    <Chevron open={open} />
  </button>
)

const all = (keys: boolean[]): boolean | 'some' => (keys.every(Boolean) ? true : keys.some(Boolean) ? 'some' : false)

/**
 * The Layers menu in the map strip: every layer the map can draw, grouped, each one line (tick, name, count, age),
 * nothing outside drawn until ticked. The map's own detail is the first group; then each group of outside sources.
 * A filter at the top narrows the layers, and lists the ticked layers' items it finds by name.
 */
export default function LayersMenu({ display, onDisplay, terrain, sources, layers, weather, onWeather, time, onSelect }: Props) {
  const button = useRef<HTMLButtonElement>(null)
  const [rect, setRect] = useState<DOMRect | null>(null)
  const [filter, setFilter] = useState('')
  const open = rect !== null
  const [folds, setFolds] = useState(readFolds)

  useEffect(() => {
    if (!open) return
    const close = () => setRect(null)
    const onDown = (e: PointerEvent) => {
      const target = e.target as Element
      if (!target.closest('.layers-menu') && !button.current?.contains(target)) close()
    }
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && close()
    window.addEventListener('pointerdown', onDown)
    window.addEventListener('keydown', onKey)
    window.addEventListener('resize', close)
    return () => {
      window.removeEventListener('pointerdown', onDown)
      window.removeEventListener('keydown', onKey)
      window.removeEventListener('resize', close)
    }
  }, [open])

  const q = filter.trim().toLowerCase()
  // While filtering, everything that matches is shown, folded or not.
  const isOpen = (key: string) => !!q || !(folds[key] ?? (FOLDED_FIRST.has(key) || key.endsWith('/sources')))
  const toggleFold = (key: string) => {
    const next = { ...folds, [key]: isOpen(key) }
    setFolds(next)
    try {
      localStorage.setItem(FOLD_KEY, JSON.stringify(next))
    } catch {
      // Remembering the folds is a convenience; without storage they reset on reload.
    }
  }
  const shows = (name: string, group: string) => !q || name.toLowerCase().includes(q) || group.toLowerCase().includes(q)
  const groups = useMemo(() => groupsOf(sources), [sources])
  const items = layers.items
  const found: LayerItem[] = []
  if (q.length >= 2) {
    for (const i of items) {
      if (i.name.toLowerCase().includes(q) || i.tags.some(([, v]) => v.toLowerCase() === q)) found.push(i)
      if (found.length >= FOUND_MAX) break
    }
  }
  const layerName = (key: string) => {
    for (const s of sources) for (const l of s.layers) if (l.key === key) return l.name
    return ''
  }

  const lit = layers.ticked.size > 0 || weather.wind || weather.field !== null
  // The weather's own layers draw from whichever model is held; a field no held model carries can't be ticked.
  const runs = runsOf(sources)
  const run = runs.find((r) => r.model === weather.model) ?? runs[0]
  // The regional grids read over the model (DAFS, the radars) carry fields of their own.
  const hazardFields = hazardRunsOf(sources).flatMap((r) => r.fields)
  const carried = new Set([...runs.flatMap((r) => r.fields), ...hazardFields])
  // Radar is fetched for what is looked at: tickable wherever a radar source is up, before any picture is held.
  const radarUp = sources.some((s) => RADAR_FORMATS.includes(s.format) && drawable(sourceState(s, time)))
  const wxRows = [
    // ForeFlight's order: what is there now first, then the forecast.
    ...FIELDS.filter((f) => f.id === 'radar').map((f) => ({ id: f.id, label: f.label, needs: f.needs, derived: f.derived })),
    { id: 'wind', label: 'Winds', needs: 'u10' },
    ...FIELDS.filter((f) => f.id !== 'radar').map((f) => ({ id: f.id, label: f.label, needs: f.needs, derived: f.derived })),
  ]
  const mapRows = MAP_LAYERS.filter((l) => shows(l.label, MAP_GROUP))

  return (
    <>
      <button
        ref={button}
        className="btn btn--quiet btn--icon"
        aria-label="Layers"
        title="Layers"
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-pressed={lit}
        onClick={() => setRect(open ? null : button.current!.getBoundingClientRect())}
      >
        <LayersIcon />
      </button>
      {rect &&
        createPortal(
          <div className="map-settings layers-menu" role="dialog" aria-label="Layers" style={{ top: rect.bottom + 4, right: window.innerWidth - rect.right }}>
            <div className="layers-menu__filter">
              <input
                autoFocus
                className="field layers-menu__field"
                type="search"
                placeholder="Filter layers, find items"
                aria-label="Filter layers"
                value={filter}
                onChange={(e) => setFilter(e.target.value)}
              />
            </div>
            <div className="layers-menu__body">
              {mapRows.length > 0 && (
                <>
                  <div className="map-settings__group layers-menu__head" title={terrain ? undefined : 'Terrain style only: satellite imagery has its own'}>
                    <Fold open={isOpen(MAP_GROUP)} label={MAP_GROUP} onClick={() => toggleFold(MAP_GROUP)} />
                    <span className="layers-menu__group">
                      <span className="layers-menu__nocheck" />
                      {MAP_GROUP}
                    </span>
                    <span className="layers-menu__summary">{`${MAP_LAYERS.filter((l) => display[l.key]).length} on`}</span>
                  </div>
                  {isOpen(MAP_GROUP) && mapRows.map(({ key, label }) => (
                    <button
                      key={key}
                      className="map-settings__row map-settings__toggle"
                      role="menuitemcheckbox"
                      aria-checked={display[key]}
                      disabled={!terrain}
                      onClick={() => onDisplay({ ...display, [key]: !display[key] })}
                    >
                      <Check on={display[key]} />
                      <span>{label}</span>
                    </button>
                  ))}
                </>
              )}
              {groups.map(({ group, sources: list }) => {
                const rows = list.flatMap((s) => s.layers.filter((l) => shows(l.name, group) || shows(s.name, group)).map((l) => ({ s, l })))
                // A model's grids: a source to read, not a layer to draw (the weather's own layers draw from it).
                const grids = list.filter((s) => s.shape === 'grid' && shows(s.name, group))
                if (!rows.length && !grids.length) return null
                const usable = rows.filter(({ s }) => drawable(sourceState(s, time)))
                const merged: { name: string; entries: typeof rows }[] = []
                for (const r of rows) {
                  const held = merged.find((m) => m.name === r.l.name)
                  if (held) held.entries.push(r)
                  else merged.push({ name: r.l.name, entries: [r] })
                }
                const keys = usable.map(({ l }) => l.key)
                // The models' own layers: wind, and one field at a time (ticking one unticks the other).
                // Terrain is a grid too (WEATHER_PLAN.md step 3), held on board, but nothing the weather draws from.
                const models = grids.filter((s) => !s.terrain)
                const wx = models.length > 0 ? wxRows.filter((w) => shows(w.label, group) || models.some((s) => shows(s.name, group))) : []
                const state = all(keys.map((k) => layers.ticked.has(k)))
                const groupState = all([...keys.map((k) => layers.ticked.has(k)), ...(wx.length ? [weather.wind, weather.field !== null] : [])])
                const anyOn = groupState !== false
                const groupOpen = isOpen(group)
                const sourcesKey = `${group}/sources`
                // A group with layers keeps its sources on one folded line; one with none (terrain) lists them.
                const foldSources = grids.length > 0 && (merged.length > 0 || wx.length > 0)
                const onCount =
                  merged.filter(({ entries }) => entries.every((e) => layers.ticked.has(e.l.key))).length + (wx.length ? Number(weather.wind) + Number(weather.field !== null) : 0)
                // What is true of every weather row is said once, here: no model run held yet.
                const summary = wx.length && !run ? 'No run yet' : onCount ? `${onCount} on` : ''
                return (
                  <div key={group}>
                    <div className="map-settings__group layers-menu__head">
                      <Fold open={groupOpen} label={group} onClick={() => toggleFold(group)} />
                    <button
                      className="layers-menu__group"
                      role="menuitemcheckbox"
                      aria-checked={groupState === 'some' ? 'mixed' : groupState}
                      disabled={!keys.length && !(wx.length && run)}
                      onClick={() => {
                        if (keys.length) layers.setAll(keys, state !== true)
                        // The group's tick: everything off if anything is on, else wind and the field last drawn.
                        if (wx.length && run) onWeather(anyOn ? { wind: false, field: null } : { wind: true })
                      }}
                    >
                      {keys.length > 0 || (wx.length > 0 && run) ? <Check on={groupState} /> : <span className="layers-menu__nocheck" />}
                      <span>{group}</span>
                    </button>
                      <span className="layers-menu__summary">{summary}</span>
                    </div>
                    {groupOpen && merged.map(({ name, entries }) => {
                      // One row per name: a layer two sources feed (lightning from two satellites) is one tick.
                      const keys = entries.map((e) => e.l.key)
                      const states = entries.map((e) => sourceState(e.s, time))
                      const usable = entries.filter((_, k) => drawable(states[k]))
                      const st = states.find((x) => x === 'ok') ?? states[0]
                      const note = stateText(st)
                      const fetched = Math.max(...entries.map((e) => e.s.fetchedAt))
                      const age = fetched > 0 ? ageText(time - fetched) : ''
                      // Past its tier's limit (CRITICAL_DATA_PLAN.md step 1): every source feeding the row.
                      const old = entries.every((e) => isOld(e.s, time))
                      const on = keys.every((k) => layers.ticked.has(k))
                      const busy = on && keys.some((k) => layers.loading.has(k))
                      const broke = on && keys.some((k) => layers.failed.has(k))
                      const count = usable.reduce((n, e) => n + e.l.count, 0)
                      const first = entries[0].s
                      return (
                        <div key={keys.join('|')} className="layers-menu__row" title={entries.map((e) => `${e.s.name} · ${e.s.attribution} · ${e.s.licence}`).join(' / ')}>
                          <button
                            className="map-settings__row map-settings__toggle layers-menu__toggle"
                            role="menuitemcheckbox"
                            aria-checked={on}
                            disabled={!usable.length}
                            onClick={() => (keys.length === 1 ? layers.toggle(keys[0]) : layers.setAll(keys, !on))}
                          >
                            <Check on={on} />
                            <span className="layers-menu__name">{name}</span>
                            {usable.length > 0 && <span className="layers-menu__count">{count.toLocaleString()}</span>}
                            <span className="layers-menu__age" data-tone={broke || old || st === 'stale' || st === 'unreachable' ? 'caution' : undefined}>
                              {busy ? 'Loading' : broke ? 'Failed' : st === 'stale' ? age : note && st === 'unreachable' ? `${note}${age ? ` · ${age}` : ''}` : (note ?? age)}
                            </span>
                          </button>
                          <button className="layers-menu__info" aria-label={`${first.name}: source details`} title="Source details" onClick={() => onSelect(first.id)}>
                            i
                          </button>
                        </div>
                      )
                    })}
                    {groupOpen && wx.map((w) => {
                      const on = w.id === 'wind' ? weather.wind : weather.field === w.id
                      const has = !!run && (carries(carried, w.needs) || (w.id === 'radar' && radarUp))
                      const inModel = !!run && (carries([...run.fields, ...hazardFields], w.needs) || (w.id === 'radar' && radarUp))
                      return (
                        <div key={w.id} className="layers-menu__row" title={'derived' in w && w.derived ? "Worked out from the models' fields" : undefined}>
                          <button
                            className="map-settings__row map-settings__toggle layers-menu__toggle"
                            role="menuitemcheckbox"
                            aria-checked={on}
                            disabled={!has}
                            onClick={() => onWeather(w.id === 'wind' ? { wind: !on } : { field: on ? null : (w.id as WeatherSettings['field']) })}
                          >
                            <Check on={on} />
                            <span className="layers-menu__name">{w.label}</span>
                            <span className="layers-menu__age" data-tone={on && !inModel ? 'caution' : undefined}>
                              {!run ? '' : !has ? 'Not in the models' : !inModel ? `Not in ${run.model}` : ''}
                            </span>
                          </button>
                        </div>
                      )
                    })}
                    {groupOpen && wx.length > 0 && runs.length > 1 && (
                      <div className="map-settings__row layers-menu__model">
                        <span className="layers-menu__name">Model</span>
                        <span className="segmented" role="radiogroup" aria-label="Model">
                          {runs.map((r) => (
                            <button key={r.model} className="btn" role="radio" aria-checked={r.model === run?.model} aria-pressed={r.model === run?.model} onClick={() => onWeather({ model: r.model })}>
                              {r.model}
                            </button>
                          ))}
                        </span>
                      </div>
                    )}
                    {groupOpen && foldSources && (
                      <button className="map-settings__row map-settings__toggle layers-menu__sources" aria-expanded={isOpen(sourcesKey)} onClick={() => toggleFold(sourcesKey)}>
                        <Chevron open={isOpen(sourcesKey)} />
                        <span className="layers-menu__name">Sources</span>
                        <span className="layers-menu__count">{grids.length}</span>
                      </button>
                    )}
                    {groupOpen && (!foldSources || isOpen(sourcesKey)) && grids.map((s) => {
                      const st = sourceState(s, time)
                      const w = s.weather
                      const usable = w && st !== 'needsKey' && st !== 'refused'
                      // The model is chosen by the switch above: a source's row only says how it is doing.
                      return (
                        <div key={s.id} className="layers-menu__row" title={`${s.name} · ${s.attribution} · ${s.licence}`}>
                          <div className="map-settings__row layers-menu__toggle layers-menu__source">
                            <span className="layers-menu__name">{s.name}</span>
                            {s.terrain && <span className="layers-menu__count">{`${s.terrain.squares.toLocaleString()} squares`}</span>}
                            {usable && (
                              <span className="layers-menu__count">
                                {isObservation(w) ? clockName(w.runMs) : w.pending > 0 ? `${runName(w.runMs)} · ${w.pending} h to come` : runName(w.runMs)}
                              </span>
                            )}
                            <span className="layers-menu__age" data-tone={isOld(s, time) || st === 'stale' || st === 'unreachable' ? 'caution' : undefined}>
                              {usable ? ageText(time - w.runAt) : (stateText(st) ?? '')}
                            </span>
                          </div>
                          <button className="layers-menu__info" aria-label={`${s.name}: source details`} title="Source details" onClick={() => onSelect(s.id)}>
                            i
                          </button>
                        </div>
                      )
                    })}
                  </div>
                )
              })}
              {sources.length === 0 && !q && <div className="layers-menu__empty">No outside sources: the gateway fetches none.</div>}
              {found.length > 0 && (
                <>
                  <div className="map-settings__group layers-menu__group">
                    <span>Found</span>
                  </div>
                  {found.map((i) => (
                    <button key={i.id} className="map-settings__row map-settings__toggle" onClick={() => onSelect(i.id)}>
                      <span className="layers-menu__name">{i.name || i.kind}</span>
                      <span className="layers-menu__count">{layerName(i.layer)}</span>
                    </button>
                  ))}
                </>
              )}
            </div>
          </div>,
          document.body,
        )}
    </>
  )
}

/** The grid formats that are radar pictures (WEATHER_PLAN.md step 4). */
const RADAR_FORMATS = ['mrms', 'opera', 'hsaf']

/** An observation's time as a clock reads it, UTC: "18:25". */
const clockName = (ms: number) => new Date(ms).toISOString().slice(11, 16)

/** Whether a source's layers can be ticked: it has (or may soon have) something to draw. */
const drawable = (st: ReturnType<typeof sourceState>) => st !== 'needsKey' && st !== 'refused'
