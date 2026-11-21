import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from 'react'
import ContextMenu, { type MenuItem } from './components/ContextMenu'
import DetailPanel from './components/DetailPanel'
import SoundingDetail from './components/SoundingDetail'
import { soundingAt } from './data/sounding'
import HoverCard from './components/HoverCard'
import IconRail, { RAIL_TABS, type RailTab } from './components/IconRail'
import type { MapHandle, MapTrail } from './components/MapView'
import MapStylePicker from './components/MapStylePicker'
import MapSettings from './components/MapSettings'
import LayersMenu from './components/LayersMenu'
import { FeatureDetail, SourceDetail } from './components/SourceDetail'
import { useLayers } from './lib/useLayers'
import ResizeHandle from './components/ResizeHandle'
import Sidebar from './components/Sidebar'
import { trackMatches, words } from './data/search'
import TopBar from './components/TopBar'
import TeamDetail from './components/TeamDetail'
import TrackDetail from './components/TrackDetail'
import ZoneDetail from './components/ZoneDetail'
import { needsAttention, worstLevel } from './data/alerts'
import { linksDown } from './data/assets'
import { addZone, contains, outline, renameZone, setZoneKind, setZoneLimits, zoneCenter, type LatLon, type Zone, type ZoneKind, type ZoneShape } from './data/zones'
import { previewOf } from './data/preview'
import { keepLayout, layout } from './lib/layout'
import OrderDetail from './components/OrderDetail'
import { useWhoCan } from './lib/useWhoCan'
import { usePerformance } from './lib/usePerformance'
import { clearPicked, usePicked } from './lib/pickStore'
import { maskFor, plannedAltM, useViewshed } from './lib/useViewshed'
import { useReach } from './lib/useReach'
import { useAgent } from './lib/useAgent'
import { alertMenu, assetMenu, engageRefusal, assetsMenu, groundMenu, taskMenu, teamMenu, trackMenu, zoneMenu, type GroundPoint, type MenuActions, type MenuTarget } from './lib/menus'
import { create } from '@bufbuild/protobuf'
import { AgentAuthority } from './gen/c2/v1alpha/api_pb'
import { AltRef, EntitySchema } from './gen/c2/v1alpha/entity_pb'
import { FLAG_PATH, type FlagDecision } from './data/identity'
import type { NodeClient } from './lib/nodeClient'
import { useNodePicture } from './lib/useNodePicture'
import { useTelemetry, type Sample } from './lib/useTelemetry'
import { useActivity } from './lib/useActivity'
import { useTrail } from './lib/useTrail'
import { useMergeSuggestions } from './lib/useMergeSuggestions'
import { DISPOSITION_COLOR, OFFLINE_COLOR } from './lib/tokens'
import { isAirborne } from './data/contacts'
import { AUTO_PLAN, baseOf, BUILTIN, duplicate, NO_AVOIDING_ROUTE, NOT_READY, planStanding, type FlightPoint, type Plan, type RouteTable, type SavedPreset, type StoredRoute } from './data/route'
import PresetDetail from './components/PresetDetail'
import { CONTINGENCY, CORRELATION_PATH, dispositionToProto, DISPOSITION_PATH, HIGH_VALUE_PATH, specToProto, ruleToEntity, TASK_TYPE, teamToEntity, SIGNAL_TRACK_PATH, POINT_STATE_PATH, POINT_TRACK_PATH, planToProto, pointToEntity, presetToEntity, routeTableFromProto, THREAT_PATH, THREAT_RANGE_PATH, THREAT_CEILING_PATH, LINE_OF_SIGHT_PATH, THREAT_ANTENNA_PATH, trackToEntity, zoneToEntity, epoch } from './proto/convert'
import { membersOf, nextTeamName, teamOf, type Team } from './data/teams'
import { liveTeamOrder, teamOrders } from './data/teamOrders'
import type { DrawShape } from './map/ZoneDrawer'
import { isActive, isScheduled, jobFor, lastFailure, orbitRadiusOf, TASK_DEFS, taskFor, type Task, type TaskSpec, type TaskType } from './data/tasks'
import { endAt, NOW, passed, startAt, timeText, whenLabel, type When } from './data/when'
import WhenPopover from './components/WhenPopover'
import ConfirmPopover from './components/ConfirmPopover'
import { timestampFromMs } from '@bufbuild/protobuf/wkt'
import { munitionFor } from './data/supplies'
import { isSignalStale, type Signal } from './data/signals'
import SignalDetail from './components/SignalDetail'
import PointDetail from './components/PointDetail'
import { markedPoint, type Point } from './data/points'
import { PointState } from './gen/c2/v1alpha/entity_pb'
import { fuse, isHeld, manualTrack, type TrackFlag } from './data/tracks'
import type { Disposition } from './data/disposition'
import { useMapDisplay, useMapStyle } from './lib/useMapStyle'
import { usePanelWidth } from './lib/usePanelWidth'
import { useWeather, weatherOn } from './lib/useWeather'
import { hazardRunsOf, isObservation, runsOf, spanOf } from './map/weather/wxData'
import type { Box } from './map/weather/WeatherLayer'
import { AltitudeScale, WeatherControls, WeatherTime } from './components/WeatherStrip'
import { runName } from './data/sources'
import { vehicleOf } from './vehicles'
import './components/ui.css'
import './App.css'

// Cesium and Three.js are heavy: load them after the shell has painted.
const MapView = lazy(() => import('./components/MapView'))

/** A zone drawn round an outside layer's item starts this wide; the operator changes it in the zone's panel. */
const ZONE_AROUND_M = 500

/** An asset with nothing recorded yet. */
const NO_SAMPLES: readonly Sample[] = []

export default function App() {
  // The picture is the node's; everything the operator does is a request to it.
  const { time, assets, tasks: nodeTasks, tracks: sensed, signals, points, zones, teams, rules, presets, alerts, nodeOffline, ready, peers, link, client, sources, features, held, checks } = useNodePicture()
  // Every airfield's latest report, for the weather probe's nearest METAR (WEATHER_PLAN.md step 4).
  const stations = useMemo(() => features.filter((f) => f.layer === 'src-metar/metar'), [features])
  // Outside layers (DATA_SOURCES_PLAN.md): none drawn until the operator ticks one.
  const layers = useLayers(sources, features)
  // Weather (WEATHER_PLAN.md step 2): read through this node from the tiles the gateway makes, none drawn until
  // ticked. The model chosen if it is held, else the first held.
  const [weather, setWeather] = useWeather()
  const wxOn = weatherOn(weather)
  const wxRuns = useMemo(() => runsOf(sources), [sources])
  const wxHazards = useMemo(() => hazardRunsOf(sources), [sources])
  // When radar last observed, for the time scale and the legend: the newest picture of any network.
  const wxObservedMs = useMemo(() => {
    const radar = wxHazards.filter((r) => isObservation(r) && r.fields.includes('dbz'))
    return radar.length ? Math.max(...radar.map((r) => r.runMs)) : null
  }, [wxHazards])
  const wxRun = wxRuns.find((r) => r.model === weather.model) ?? wxRuns[0] ?? null
  // Now to the ten minutes, so the drawn weather is read again only that often while time runs.
  const wxNowMs = Math.floor((time * 1000) / 600_000) * 600_000
  const wxSpan = wxRun ? spanOf(wxRun) : null
  const telemetry = useTelemetry(assets)
  // What the operator just did, shown before the node answers: an order being planned on its asset's node (a row
  // and a line at once, "Planning route" with its seconds), and a stop asked for ("Cancelling" at once). Each gives
  // way to the node's own word as soon as it comes.
  const [sending, setSending] = useState<Task[]>([])
  const [stopping, setStopping] = useState<ReadonlySet<string>>(() => new Set())
  const tasks = useMemo(() => {
    const known = new Set(nodeTasks.map((t) => t.id))
    const shown = stopping.size ? nodeTasks.map((t) => (stopping.has(t.id) && isActive(t) && !t.cancelRequested ? { ...t, cancelRequested: true } : t)) : nodeTasks
    const waiting = sending.filter((t) => !(t.planning?.sentAs && known.has(t.planning.sentAs)))
    return waiting.length ? [...shown, ...waiting] : shown
  }, [nodeTasks, sending, stopping])
  const activityOf = useActivity(tasks, alerts)
  // Merged tracks shown as one: everything on screen works from this.
  const tracks = useMemo(() => fuse(sensed), [sensed])
  const threatTracks = useMemo(() => tracks.filter((t) => t.threat && t.threatRangeM), [tracks])
  const suggestions = useMergeSuggestions(tracks, time)
  // The node's own refusal of a request (role, validation), until the next selection.
  const [notice, setNotice] = useState<string | null>(null)
  // A refusal no route can fly clear of a threat's reach (ROUTE_PLANNING_PLAN step 4.3): the same order again with
  // exposure minimised, for the operator to give from the notice. Shown only while that notice is.
  const [exposedRetry, setExposedRetry] = useState<{ why: string; assetId: string; spec: TaskSpec; w: When; plan: Plan } | null>(null)
  // An order refused for want of its critical data (MESH_DATA_PLAN.md step 1), kept so the operator can give it anyway.
  const [notReadyRetry, setNotReadyRetry] = useState<{ why: string; assetId: string; spec: TaskSpec; w: When; plan: Plan } | null>(null)
  const [selectedId, setSelectedIdRaw] = useState<string | null>(null)
  // The point whose sounding is shown, if one is selected (WEATHER_PLAN.md step 6), and what was selected before it.
  const sounding = soundingAt(selectedId)
  const [beforeSounding, setBeforeSounding] = useState<string | null>(null)
  // The selected asset: its wind limit drawn in the warning colour, its height marked among the weather's levels;
  // while a sounding is looked at, the asset selected before it.
  const wxAsset = assets.find((a) => a.id === (sounding ? beforeSounding : selectedId)) ?? null
  const wxLimit = wxAsset ? (wxAsset.weatherLimits?.windMs ?? vehicleOf(wxAsset).weather.windMs) : null
  const wxTimeMs = wxNowMs + weather.offsetH * 3_600_000
  const mapWeather = useMemo(
    () => (wxOn && wxRun ? { run: wxRun, hazards: wxHazards, timeMs: wxTimeMs, levelM: weather.levelM, field: weather.field, wind: weather.wind, probe: weather.probe, limitMs: wxLimit } : null),
    [wxOn, wxRun, wxHazards, wxTimeMs, weather.levelM, weather.field, weather.wind, weather.probe, wxLimit],
  )
  // What the operator looks at with weather drawn, told to this node, which asks a gateway to fetch the fine grid
  // over it; sent again every four minutes while it is, as the node forgets a view after a quarter of an hour.
  const wxView = useRef<Box[]>([])
  const weatherView = useCallback(
    (boxes: Box[]) => {
      wxView.current = boxes
      client?.request({ case: 'weatherView', value: { boxes } }).catch(() => {})
    },
    [client],
  )
  useEffect(() => {
    if (!wxOn || !client) return
    const every = setInterval(() => {
      if (wxView.current.length) client.request({ case: 'weatherView', value: { boxes: wxView.current } }).catch(() => {})
    }, 240_000)
    return () => clearInterval(every)
  }, [wxOn, client])
  // `[` and `]` step the weather an hour back or on, three with Shift; Home comes back to now.
  useEffect(() => {
    if (!wxOn) return
    const onKey = (e: KeyboardEvent) => {
      const t = e.target
      if (t instanceof HTMLInputElement || t instanceof HTMLTextAreaElement || (t instanceof HTMLElement && t.isContentEditable)) return
      if (e.ctrlKey || e.metaKey || e.altKey) return
      const max = wxSpan ? Math.floor((wxSpan[1] - wxNowMs) / 3_600_000) : 0
      const by = e.code === 'BracketLeft' ? -1 : e.code === 'BracketRight' ? 1 : 0
      if (by) {
        e.preventDefault()
        setWeather({ offsetH: Math.max(-1, Math.min(max, weather.offsetH + by * (e.shiftKey ? 3 : 1))) })
      } else if (e.key === 'Home') {
        e.preventDefault()
        setWeather({ offsetH: 0 })
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [wxOn, wxSpan, wxNowMs, weather.offsetH, setWeather])
  // The asset selected last, which a selected threat's masking is worked out for.
  const [lastAssetId, setLastAssetId] = useState<string | null>(null)
  if (selectedId && selectedId !== lastAssetId && assets.some((a) => a.id === selectedId)) setLastAssetId(selectedId)
  const setSelectedId = useCallback((id: string | null) => {
    setNotice(null)
    if (!soundingAt(id)) setBeforeSounding(id)
    setSelectedIdRaw(id)
  }, [])
  // Set while the operator is choosing an objective on the map: the asset being tasked and the
  // order it's being given. Only orders that need a point get here; the rest are sent from the menu.
  const [tasking, setTasking] = useState<{ assetId: string; type: TaskType } | null>(null)
  // Set while the operator is drawing a new zone on the map, to the shape being drawn. The map
  // takes one kind of click at a time, so this and `tasking` are never both set.
  const [drawing, setDrawing] = useState<DrawShape | null>(null)
  // The tab the operator left open, across reloads.
  const [railTab, setRailTab] = useState<RailTab>(() => {
    const kept = layout().rail
    return RAIL_TABS.includes(kept as RailTab) ? (kept as RailTab) : 'assets'
  })
  useEffect(() => keepLayout({ rail: railTab }), [railTab])
  // What's typed in each tab's search field, kept per tab so switching tabs doesn't carry one list's
  // search over to another's.
  const [queries, setQueries] = useState<Partial<Record<RailTab, string>>>({})
  // The open right-click menu, and the last rename or delete it asked of a zone panel.
  const [menu, setMenu] = useState<{ x: number; y: number; items: MenuItem[] } | null>(null)
  // Where the last menu opened: its items are made before it opens, so a pick that opens something
  // where the menu was (Change Time…) reads it from here.
  const menuAt = useRef({ x: 0, y: 0 })
  // The asset or track under the pointer, for the hover card.
  const [hover, setHover] = useState<{ id: string; x: number; y: number } | null>(null)
  const [zoneIntent, setZoneIntent] = useState<{ id: string; type: 'rename'; n: number } | null>(null)
  const map = useRef<MapHandle>(null)
  const [mapStyle, setMapStyle] = useMapStyle()
  const [mapDisplay, setMapDisplay] = useMapDisplay()
  const left = usePanelWidth('panel-left', 360, 300, 640)
  const right = usePanelWidth('panel-right', 264, 200, 520)

  /** Sends a request; the node's refusal shows in the inspector. `onAccepted` gets the reply's id. */
  const act = useCallback(
    (body: Parameters<NodeClient['request']>[0], onAccepted?: (id: string) => void) => {
      if (!client) return
      client
        .request(body)
        .then((id) => onAccepted?.(id))
        .catch((e: unknown) => setNotice(e instanceof Error ? e.message : 'The request failed'))
    },
    [client],
  )
  // A stop reads "Cancelling" the moment it is asked, not when the asset's answer comes back.
  const stopTask = useCallback(
    (id: string) => {
      if (!client) return
      setStopping((s) => new Set(s).add(id))
      const forget = () =>
        setStopping((s) => {
          const n = new Set(s)
          n.delete(id)
          return n
        })
      client
        .request({ case: 'cancelTask', value: { taskId: id } })
        .then(() => setTimeout(forget, 60_000))
        .catch((e: unknown) => {
          forget()
          setNotice(e instanceof Error ? e.message : 'The stop failed')
        })
    },
    [client],
  )
  // When the next order goes: now, or later and for how long. The order given next takes it, and it goes back to now.
  const [when, setWhen] = useState<When>(NOW)
  // Its times on the node's clock: a start (none for now) and an end (none until done).
  const timing = useCallback(
    (w: When) => {
      const at = (s: number) => timestampFromMs(Math.round(s * 1000))
      const start = startAt(w.start, time)
      const end = endAt(w.end, start ?? time)
      return {
        ...(start !== null ? { startTime: at(start) } : {}),
        ...(end !== null ? { completeBefore: at(end) } : {}),
      }
    },
    [time],
  )
  // Giving an order switches the rail to the tab that shows it running, so the operator sees the
  // acknowledgement handshake they just set off rather than having to go looking for it. Not while the
  // agent's panel is open, and not for orders anyone else gives: those would pull the operator away.
  const showOrders = useCallback(() => setRailTab((tab) => (tab === 'agent' ? tab : 'tasks')), [])
  // What the next order's route is planned for (ROUTE_PLANNING_PLAN step 1.2): a preset and what differs from it, set
  // in the Orders header like When; the order given next takes it, and it goes back to Auto. The table is the node's.
  const [planSet, setPlan] = useState<Plan>(AUTO_PLAN)
  const [routeTable, setRouteTable] = useState<RouteTable | null>(null)
  // A saved preset deleted on any screen: the next order's plan naming it goes back to Auto.
  const plan = useMemo(() => planStanding(planSet, routeTable, presets), [planSet, routeTable, presets])
  // Asked again every 2 s until it comes: the first ask can go before the socket is up.
  const [routeAsk, setRouteAsk] = useState(0)
  useEffect(() => {
    if (!client || nodeOffline || routeTable) return
    let again: ReturnType<typeof setTimeout> | undefined
    client
      .query({ body: { case: 'routeSettings', value: {} } })
      .then((r) => (r.routeSettings ? setRouteTable(routeTableFromProto(r.routeSettings)) : Promise.reject(new Error('no table'))))
      .catch(() => {
        again = setTimeout(() => setRouteAsk((n) => n + 1), 2000)
      })
    return () => clearTimeout(again)
  }, [client, nodeOffline, routeTable, routeAsk])
  const savePreset = useCallback(
    (name: string) => {
      const base = baseOf(plan, presets)
      const mine = presets.find((p) => p.id === plan.preset)
      // A saved preset stands on a built-in one: one saved from another keeps that one's changes under the order's.
      const preset: SavedPreset = {
        id: `preset-${Date.now().toString(36)}`,
        name,
        base,
        settings: { ...mine?.settings, ...plan.settings },
        choices: { ...mine?.choices, ...plan.choices },
      }
      act({ case: 'publishEntity', value: { entity: presetToEntity(preset) } })
      setPlan({ preset: preset.id, settings: {}, choices: {} })
    },
    [act, plan, presets],
  )
  const route = useMemo(() => ({ plan, table: routeTable, saved: presets, onChange: setPlan, onSave: savePreset }), [plan, routeTable, presets, savePreset])
  // The rail's Settings (step 5.1): presets edited in the inspector. A copy just made is shown until the node sends
  // it back, so its grid opens at once.
  const [justMade, setJustMade] = useState<SavedPreset | null>(null)
  // Once it is back from the node it is the node's: deleted anywhere after, it goes.
  if (justMade && presets.some((p) => p.id === justMade.id)) setJustMade(null)
  const savedShown = useMemo(() => (justMade && !presets.some((p) => p.id === justMade.id) ? [...presets, justMade] : presets), [justMade, presets])
  const publishPreset = useCallback((p: SavedPreset) => act({ case: 'publishEntity', value: { entity: presetToEntity(p) } }), [act])
  const duplicatePreset = useCallback(
    (id: string) => {
      const builtin = id.startsWith(BUILTIN) ? id.slice(BUILTIN.length) : null
      const info = routeTable?.presets.find((p) => p.id === builtin)
      const of = info ? { name: info.name, base: info.id, settings: {}, choices: {} } : savedShown.find((p) => p.id === id)
      if (!of) return
      const copy = duplicate(of, `preset-${Date.now().toString(36)}`, savedShown.map((p) => p.name))
      publishPreset(copy)
      setJustMade(copy)
      setSelectedIdRaw(copy.id)
    },
    [routeTable, savedShown, publishPreset],
  )
  const presetSelected = !!selectedId && !!routeTable && (selectedId.startsWith(BUILTIN) || savedShown.some((p) => p.id === selectedId))
  const send = useCallback(
    (assetId: string, spec: TaskSpec, w: When = NOW, given: Plan = plan, confirmNotReady = false) => {
      showOrders()
      setPlan(AUTO_PLAN)
      if (!client) return
      const body = { case: 'createTask' as const, value: { assigneeId: assetId, spec: { spec: specToProto(spec) }, ...timing(w), plan: planToProto(given), confirmNotReady } }
      // Seen at once, until the node's own order replaces it; an order for later waits on its node, no plan yet.
      const key = `sending-${Date.now().toString(36)}-${assetId}`
      const later = !!body.value.startTime
      if (!later) {
        const shown: Task = { id: key, name: '—', assetId, spec, status: 'created', remainingM: null, planning: { since: Date.now() } }
        setSending((s) => [...s.filter((t) => t.assetId !== assetId), shown])
      }
      const drop = () => setSending((s) => s.filter((t) => t.id !== key))
      client
        .request(body)
        .then((id) => {
          setSending((s) => s.map((t) => (t.id === key ? { ...t, planning: { ...t.planning!, sentAs: id } } : t)))
          // The node's order normally arrives with the answer; never left showing past a few seconds.
          setTimeout(drop, 5000)
        })
        .catch((e: unknown) => {
          drop()
          const why = e instanceof Error ? e.message : 'The order failed'
          setNotice(why)
          // Flying it exposed is a person's setting: the same order, exposure minimised.
          const exposed: Plan = { ...given, choices: { ...given.choices, exposure_mode: 'minimise' } }
          setExposedRetry(why.startsWith(NO_AVOIDING_ROUTE) ? { why, assetId, spec, w, plan: exposed } : null)
          setNotReadyRetry(why.startsWith(NOT_READY) ? { why, assetId, spec, w, plan: given } : null)
        })
    },
    [client, timing, showOrders, plan],
  )
  // An engage is the one order an operator confirms before it goes: it waits here, reviewed in the
  // asset's panel, until confirmed or abandoned. Every other order goes at once.
  // The asset whose inspector has the job form open (NODE_AGENT_PLAN step 4).
  const [jobFormFor, setJobFormFor] = useState<string | null>(null)
  // The most any member's agent may do, for a team's job (NODE_AGENT_PLAN step 6): one that acts before one that
  // proposes; none if no member's node has an agent that may take a job.
  const teamAgent = (memberIds: string[]) => {
    const nodes = new Set(memberIds.map((id) => assets.find((a) => a.id === id)?.node).filter(Boolean))
    const able = agent.agents.filter((a) => a.up && nodes.has(a.nodeId) && (a.authority === AgentAuthority.ACT || a.authority === AgentAuthority.PROPOSE))
    return able.find((a) => a.authority === AgentAuthority.ACT) ?? able[0] ?? null
  }
  const [pendingEngage, setPendingEngage] = useState<{ assetId: string; spec: Extract<TaskSpec, { type: 'engage' }> } | null>(null)
  // An order to a team goes to the team: the node splits it between the members, each share naming the
  // team order it is part of. A member that can't take it is left out, and the operator told which and why.
  const sendTeam = useCallback(
    (team: Team, spec: TaskSpec) => {
      if (!client) return
      showOrders()
      const name = (id: string) => assets.find((a) => a.id === id)?.callsign ?? id
      client
        .accepted({ case: 'createTask', value: { assigneeId: team.id, spec: { spec: specToProto(spec) }, ...timing(when), plan: planToProto(plan) } })
        .then(({ leftOut }) => {
          if (leftOut.length) setNotice(`Left out of ${team.name}'s order: ${leftOut.map((l) => `${name(l.assetId)} (${l.why})`).join(', ')}`)
        })
        .catch((e: unknown) => setNotice(e instanceof Error ? e.message : 'The order failed'))
      setWhen(NOW)
      setPlan(AUTO_PLAN)
    },
    [client, assets, timing, when, showOrders, plan],
  )
  const order = useCallback(
    (assetId: string, spec: TaskSpec) => {
      // A time set for it that went by before it was given: said, and nothing goes.
      if (passed(when, time)) return setNotice('The time set for this order has passed: set another')
      const team = teams.find((t) => t.id === assetId)
      if (team) return sendTeam(team, spec)
      if (spec.type !== 'engage') {
        setWhen(NOW)
        return send(assetId, spec, when)
      }
      setPendingEngage({ assetId, spec })
      setSelectedId(assetId)
    },
    [teams, sendTeam, send, when, time, setSelectedId],
  )
  const publishZone = useCallback(
    (id: string, edit: (z: Zone) => Zone) => {
      const zone = zones.find((z) => z.id === id)
      if (zone) act({ case: 'publishEntity', value: { entity: zoneToEntity(edit(zone)) } })
    },
    [act, zones],
  )
  const publishTeam = useCallback((team: Team) => act({ case: 'publishEntity', value: { entity: teamToEntity(team) } }), [act])
  // An asset is in one team at a time: putting it in one takes it out of the one it was in.
  const setTeam = useCallback(
    (assetId: string, teamId: string | null) => {
      const from = teamOf(teams, assetId)
      if (from?.id === teamId) return
      if (from) publishTeam({ ...from, memberIds: from.memberIds.filter((id) => id !== assetId) })
      const to = teams.find((t) => t.id === teamId)
      if (to) publishTeam({ ...to, memberIds: [...to.memberIds, assetId] })
    },
    [teams, publishTeam],
  )
  // A flag an operator sets on an asset or track (IDENTITY_PLAN step 4): starred, exercise, or an emergency they
  // declare or end. Each its own override, so the publisher's next report doesn't undo it.
  const setFlag = useCallback(
    (id: string, flag: FlagDecision, on: boolean) =>
      act({
        case: 'overrideEntity',
        value: { entityId: id, fieldPath: FLAG_PATH[flag], value: create(EntitySchema, { indicators: { [flag]: on } }) },
      }),
    [act],
  )
  const classifyTrack = useCallback(
    (trackId: string, disposition: Disposition, reason?: 'iff') =>
      act({
        case: 'overrideEntity',
        value: {
          entityId: trackId,
          fieldPath: DISPOSITION_PATH,
          value: create(EntitySchema, { milView: { disposition: dispositionToProto(disposition) } }),
          reason: reason ?? '',
        },
      }),
    [act],
  )
  // A located signal made a track: an operator's track at its fix, as sure as the fix, and the signal told which
  // (an override on it, so the publisher's next report doesn't undo it).
  const trackFromSignal = useCallback(
    (s: Signal) => {
      if (s.lat === undefined || s.lon === undefined) return
      const id = `trk-${crypto.randomUUID()}`
      const t = { ...manualTrack(tracks, id, s.lat, s.lon, time), ...(s.uncertainty ? { uncertainty: s.uncertainty, uncertaintyAt: time } : {}) }
      act({ case: 'publishEntity', value: { entity: trackToEntity(t, time) } })
      act({ case: 'overrideEntity', value: { entityId: s.id, fieldPath: SIGNAL_TRACK_PATH, value: create(EntitySchema, { signal: { trackId: id } }) } })
      setSelectedId(id)
    },
    [act, tracks, time, setSelectedId],
  )
  // A point: marked by an operator (theirs to publish, kept until dismissed), dismissed or taken back, or made a
  // track, each decision an override so the point's publisher doesn't undo it.
  const markPoint = useCallback(
    (lat: number, lon: number, landingSite = false) => {
      const id = `poi-${crypto.randomUUID()}`
      act({ case: 'publishEntity', value: { entity: pointToEntity(markedPoint(points, id, lat, lon, 'Operator', time, landingSite), time) } })
      setSelectedId(id)
    },
    [act, points, time, setSelectedId],
  )
  const notePoint = useCallback((p: Point, note: string) => act({ case: 'publishEntity', value: { entity: pointToEntity({ ...p, note }, time) } }), [act, time])
  const dismissPoint = useCallback(
    (id: string, dismissed: boolean) =>
      act({
        case: 'overrideEntity',
        value: { entityId: id, fieldPath: POINT_STATE_PATH, value: create(EntitySchema, { pointOfInterest: { state: dismissed ? PointState.DISMISSED : PointState.OPEN } }) },
      }),
    [act],
  )
  const trackFromPoint = useCallback(
    (p: Point) => {
      const id = `trk-${crypto.randomUUID()}`
      const t = { ...manualTrack(tracks, id, p.lat, p.lon, time), ...(p.uncertainty ? { uncertainty: p.uncertainty, uncertaintyAt: time } : {}) }
      act({ case: 'publishEntity', value: { entity: trackToEntity(t, time) } })
      act({ case: 'overrideEntity', value: { entityId: p.id, fieldPath: POINT_TRACK_PATH, value: create(EntitySchema, { pointOfInterest: { trackId: id } }) } })
      act({ case: 'overrideEntity', value: { entityId: p.id, fieldPath: POINT_STATE_PATH, value: create(EntitySchema, { pointOfInterest: { state: PointState.TRACKED } }) } })
      setSelectedId(id)
    },
    [act, tracks, time, setSelectedId],
  )
  // How far a threat reaches, an operator's call like the flag; 0 clears it.
  const setThreatRange = useCallback(
    (trackId: string, metres: number) =>
      act({
        case: 'overrideEntity',
        value: { entityId: trackId, fieldPath: THREAT_RANGE_PATH, value: create(EntitySchema, { targetPriority: { threatRangeM: metres } }) },
      }),
    [act],
  )
  // How high a threat reaches, and whether terrain hides from it (ROUTE_PLANNING_PLAN step 1.1): each its own
  // override, so setting one never undoes another operator's other.
  const setThreatCeiling = useCallback(
    (trackId: string, metres: number, agl: boolean) =>
      act({
        case: 'overrideEntity',
        value: { entityId: trackId, fieldPath: THREAT_CEILING_PATH, value: create(EntitySchema, { targetPriority: { threatCeilingM: metres, threatCeilingRef: agl ? AltRef.AGL : AltRef.UNSPECIFIED } }) },
      }),
    [act],
  )
  const setLineOfSight = useCallback(
    (trackId: string, on: boolean) =>
      act({
        case: 'overrideEntity',
        value: { entityId: trackId, fieldPath: LINE_OF_SIGHT_PATH, value: create(EntitySchema, { targetPriority: { lineOfSight: on } }) },
      }),
    [act],
  )
  const setThreatAntenna = useCallback(
    (trackId: string, metres: number) =>
      act({
        case: 'overrideEntity',
        value: { entityId: trackId, fieldPath: THREAT_ANTENNA_PATH, value: create(EntitySchema, { targetPriority: { threatAntennaM: metres } }) },
      }),
    [act],
  )
  const flagTrack = useCallback(
    (trackId: string, flag: TrackFlag, on: boolean) =>
      act({
        case: 'overrideEntity',
        value: {
          entityId: trackId,
          fieldPath: flag === 'threat' ? THREAT_PATH : HIGH_VALUE_PATH,
          value: create(EntitySchema, {
            targetPriority: flag === 'threat' ? { threat: on } : { highValueTarget: on },
          }),
        },
      }),
    [act],
  )

  // Says `otherId` is the same thing as `primaryId`: it, and anything already merged into it, become
  // part of the primary. Each is an override on the secondary.
  const mergeTracks = useCallback(
    (primaryId: string, otherId: string) => {
      const other = tracks.find((t) => t.id === otherId)
      if (!other) return
      for (const id of [other.id, ...(other.members ?? []).map((m) => m.id)])
        act({
          case: 'overrideEntity',
          value: {
            entityId: id,
            fieldPath: CORRELATION_PATH,
            value: create(EntitySchema, { correlation: { primaryEntityId: primaryId } }),
          },
        })
    },
    [act, tracks],
  )
  // Takes a merge back: the member stands on its own again, remembered as split from the primary so
  // it isn't suggested again.
  const splitTrack = useCallback(
    (primaryId: string, memberId: string) =>
      act({
        case: 'overrideEntity',
        value: {
          entityId: memberId,
          fieldPath: CORRELATION_PATH,
          value: create(EntitySchema, { correlation: { primaryEntityId: '', decorrelatedFrom: primaryId } }),
        },
      }),
    [act],
  )

  // Taking a suggested merge: the newer track joins the older, whose name the operator already knows,
  // and the older stays selected.
  const acceptSuggestion = useCallback(
    (trackId: string) => {
      const [a, b] = [tracks.find((t) => t.id === trackId), suggestions.get(trackId)]
      if (!a || !b) return
      const [primary, secondary] = a.firstSeen <= b.firstSeen ? [a, b] : [b, a]
      mergeTracks(primary.id, secondary.id)
      setSelectedId(primary.id)
    },
    [tracks, suggestions, mergeTracks, setSelectedId],
  )


  const selectRailTab = useCallback(
    (next: RailTab) => {
      setRailTab(next)
      if (left.width === 0) left.toggle()
    },
    [left],
  )

  // The agent: Ctrl+K (⌘K) from anywhere opens its panel with the prompt taking the keyboard.
  const agent = useAgent(client)
  const [agentFocus, setAgentFocus] = useState(0)
  // The agent's proposals waiting for a decision, drawn on the map until decided (REWORK_PLAN 3.1).
  const [pointedProposal, setPointedProposal] = useState<string | null>(null)
  const previews = useMemo(
    () =>
      agent.pending.map((p) => ({
        preview: previewOf(p.proposalId, p.changes, { assets, tracks: sensed, zones, teams, tasks }, time),
        bright: p.proposalId === pointedProposal,
      })),
    [agent.pending, assets, sensed, zones, teams, tasks, time, pointedProposal],
  )
  const frameProposal = useCallback(
    (id: string) => {
      const preview = previews.find((p) => p.preview.id === id)?.preview
      if (!preview) return
      // Where each thing it names is: a zone's outline, an asset's or track's position.
      const where = (id: string): LatLon[] => {
        const zone = zones.find((z) => z.id === id)
        if (zone) return outline(zone, 200)
        const x = assets.find((a) => a.id === id) ?? sensed.find((t) => t.id === id)
        return x ? [{ lat: x.lat, lon: x.lon }] : []
      }
      const ring = (center: LatLon, radiusM: number) => outline({ id: '', name: '', kind: 'watch', shape: { circle: { center, radiusM } } }, 200)
      map.current?.frame([
        ...preview.zones.flatMap((z) => outline(z, 200)),
        ...preview.legs.flatMap((l) => [l.to, ...where(l.assetId)]),
        ...preview.rings.flatMap((r) => [...ring(r.center, r.radiusM), ...where(r.assetId)]),
        ...preview.marks.flatMap(where),
      ])
    },
    [previews, assets, sensed, zones],
  )
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key.toLowerCase() !== 'k' || !(e.ctrlKey || e.metaKey)) return
      e.preventDefault()
      selectRailTab('agent')
      setAgentFocus((n) => n + 1)
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [selectRailTab])

  const cancelTasking = useCallback(() => setTasking(null), [])

  // Esc backs out of tasking, the one modal state in the app, and of an engage waiting to be confirmed.
  useEffect(() => {
    if (!tasking && !pendingEngage) return
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return
      setTasking(null)
      setPendingEngage(null)
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [tasking, pendingEngage])

  const select = useCallback(
    (id: string | null) => {
      // While a Search order waits for its zone, a click that lands on a zone is the answer.
      if (tasking?.type === 'search') {
        const zone = zones.find((z) => z.id === id)
        if (zone) {
          order(tasking.assetId, { type: 'search', zoneId: zone.id, zoneName: zone.name })
          setTasking(null)
          return
        }
      }
      // While an Investigate order waits for its track, a click on a track is the answer.
      if (tasking?.type === 'investigate' || tasking?.type === 'engage') {
        // The node judges whether it can go (a team: which members can), and says why not.
        const track = tracks.find((t) => t.id === id)
        if (track) {
          order(tasking.assetId, { type: tasking.type, trackId: track.id, trackName: track.name })
          setTasking(null)
          return
        }
      }
      setSelectedId(id)
      setTasking(null) // tasking belongs to one asset; changing asset abandons it
    },
    [tasking, tracks, zones, order, setSelectedId],
  )

  // From a track's panel: send this asset to investigate the selected track.
  const orderOnSelectedTrack = useCallback(
    (type: 'investigate' | 'engage', assetId: string) => {
      const track = tracks.find((t) => t.id === selectedId)
      if (track) order(assetId, { type, trackId: track.id, trackName: track.name })
    },
    [selectedId, tracks, order],
  )

  const startDrawing = useCallback(() => {
    setTasking(null)
    setDrawing('polygon')
  }, [])
  const cancelDrawing = useCallback(() => setDrawing(null), [])
  // A finished drawing becomes a keep-out zone, selected with its panel open, ready to name and
  // re-type: draw first, configure after.
  const zoneDrawn = useCallback(
    (shape: ZoneShape) => {
      const id = `z-${crypto.randomUUID()}`
      const zone = addZone(zones, id, shape).find((z) => z.id === id)
      if (zone) act({ case: 'publishEntity', value: { entity: zoneToEntity(zone) } })
      setDrawing(null)
      // Selected at once; it appears as soon as the node echoes it back.
      setSelectedId(id)
      if (right.width === 0) right.toggle()
    },
    [right, zones, act, setSelectedId],
  )

  const pickObjective = useCallback(
    (lat: number, lon: number) => {
      if (tasking?.type === 'moveTo') order(tasking.assetId, { type: 'moveTo', point: { lat, lon } })
      if (tasking?.type === 'orbit') {
        // A click inside a loiter zone orbits its centre: that's what loiter zones are for.
        const loiter = zones.find((z) => z.kind === 'loiter' && contains(z, lat, lon))
        const asset = assets.find((x) => x.id === tasking.assetId)
        const team = teams.find((t) => t.id === tasking.assetId)
        const center = loiter ? zoneCenter(loiter) : { lat, lon }
        const radiusM = asset ? orbitRadiusOf(asset) : team ? Math.max(0, ...membersOf(team, assets).map(orbitRadiusOf)) : 800
        order(tasking.assetId, { type: 'orbit', center, radiusM })
      }
      setTasking(null)
    },
    [tasking, zones, assets, teams, order],
  )

  // Choosing from a New Task menu: an order that needs nothing goes at once, one that needs a
  // point waits for the map click.
  const startOrderFor = useCallback(
    (assetId: string, type: TaskType) => {
      setSelectedId(assetId)
      if (TASK_DEFS[type].target === null) {
        if (type === 'hold' || type === 'returnToBase') order(assetId, { type })
        return
      }
      setDrawing(null)
      setTasking({ assetId, type })
    },
    [order, setSelectedId],
  )
  const startOrder = useCallback(
    (type: TaskType) => {
      if (selectedId) startOrderFor(selectedId, type)
    },
    [selectedId, startOrderFor],
  )

  const callsignOf = useCallback((id: string) => assets.find((a) => a.id === id)?.callsign ?? '—', [assets])
  const ordersOfTeams = useMemo(() => teamOrders(tasks, callsignOf), [tasks, callsignOf])
  // Stopping a team stops every share of its order still running.
  const stopAsset = useCallback(
    (id: string) => {
      const team = teams.find((t) => t.id === id)
      // A team's latest order, running or still to start.
      const latest = team ? ordersOfTeams.find((o) => o.teamId === team.id && (o.status === 'scheduled' || isActive({ status: o.status } as Task))) : null
      const shares = team ? (latest?.shares ?? []).filter((t) => isActive(t) || isScheduled(t)) : [taskFor(tasks, id)]
      for (const t of shares) if (t && !t.cancelRequested && !t.planning) stopTask(t.id)
    },
    [teams, ordersOfTeams, tasks, act],
  )

  const classifySelected = useCallback(
    (disposition: Disposition, reason?: 'iff') => {
      if (selectedId) classifyTrack(selectedId, disposition, reason)
    },
    [selectedId, classifyTrack],
  )

  const acknowledgeAlert = useCallback(
    (id: string) => act({ case: 'acknowledgeAlert', value: { alertId: id } }),
    [act],
  )
  const acknowledgeAllAlerts = useCallback(
    () => alerts.filter(needsAttention).forEach((a) => acknowledgeAlert(a.id)),
    [alerts, acknowledgeAlert],
  )
  // Zone edits are a publish of the edited zone, or a delete. The sim re-runs the alert rules when
  // the change reaches it.
  const renameSelectedZone = useCallback(
    (name: string) => {
      if (selectedId) publishZone(selectedId, (z) => renameZone([z], z.id, name)[0])
    },
    [selectedId, publishZone],
  )
  const setSelectedZoneKind = useCallback(
    (kind: ZoneKind) => {
      if (selectedId) publishZone(selectedId, (z) => setZoneKind([z], z.id, kind)[0])
    },
    [selectedId, publishZone],
  )
  const setSelectedZoneLimits = useCallback(
    (change: Parameters<typeof setZoneLimits>[2]) => {
      if (selectedId) publishZone(selectedId, (z) => setZoneLimits([z], z.id, change)[0])
    },
    [selectedId, publishZone],
  )
  // A zone's rules go with it: they watch nothing without it.
  const removeZone = useCallback(
    (id: string) => {
      for (const r of rules.filter((x) => x.zoneId === id)) act({ case: 'deleteEntity', value: { entityId: r.id } })
      act({ case: 'deleteEntity', value: { entityId: id } })
      if (selectedId === id) setSelectedId(null)
    },
    [selectedId, rules, act, setSelectedId],
  )

  // A new team, with the given asset in it (out of its old team), selected with its name ready to type.
  const newTeam = (assetId: string | null) => {
    const from = assetId ? teamOf(teams, assetId) : null
    if (from && assetId) publishTeam({ ...from, memberIds: from.memberIds.filter((id) => id !== assetId) })
    const id = `t-${crypto.randomUUID()}`
    publishTeam({ id, name: nextTeamName(teams), memberIds: assetId ? [assetId] : [] })
    setTasking(null)
    setSelectedId(id)
    setNewTeamId(id)
  }
  // Its row only exists once the team has come back from the node: then the name is typed in the row,
  // or in the right panel's header when the list isn't showing it.
  const [newTeamId, setNewTeamId] = useState<string | null>(null)
  useEffect(() => {
    if (!newTeamId || !teams.some((t) => t.id === newTeamId)) return
    setNewTeamId(null)
    rename(newTeamId)
  })

  // Removing a team or a zone asks once, where it was asked for: at the menu, beside the selected row,
  // or under the panel's tool. The question says what goes with it. An empty team that nothing names
  // loses nothing, so it goes at once.
  const [confirm, setConfirm] = useState<{ x: number; y: number; text: ReactNode; verb: string; onConfirm: () => void } | null>(null)
  const closeConfirm = useCallback(() => setConfirm(null), [])
  const askRemove = useCallback(
    (id: string, at?: { x: number; y: number }) => {
      const where = () => {
        const row = document.querySelector('.overlay--left .table__row--selected')?.getBoundingClientRect()
        if (row?.width) return { x: row.left + 24, y: row.bottom + 2 }
        const tool = document.querySelector('.inspector__tool--danger')?.getBoundingClientRect()
        if (tool?.width) return { x: tool.right - 220, y: tool.bottom + 4 }
        return { x: window.innerWidth / 2 - 110, y: window.innerHeight / 3 }
      }
      const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`
      const team = teams.find((t) => t.id === id)
      if (team) {
        const remove = () => {
          act({ case: 'deleteEntity', value: { entityId: id } })
          if (selectedId === id) setSelectedId(null)
        }
        const n = membersOf(team, assets).length
        const live = liveTeamOrder(ordersOfTeams, team)
        const naming = rules.filter((r) => r.responderId === id).length
        if (!n && !live && !naming) return remove()
        const text = (
          <>
            Disband <strong>{team.name}</strong>?{n > 0 && ` ${n === 1 ? 'Its asset goes' : `Its ${n} assets go`} back to the list.`}
            {live && ` Each keeps its part of ${TASK_DEFS[live.type].label}.`}
            {naming > 0 && ` ${plural(naming, 'rule', 'rules')} sending it will send the nearest instead.`}
          </>
        )
        return setConfirm({ ...(at ?? where()), text, verb: 'Disband', onConfirm: remove })
      }
      const preset = presets.find((p) => p.id === id)
      if (preset) {
        const text = (
          <>
            Delete <strong>{preset.name}</strong>? Every operator loses it; orders already given keep their routes.
          </>
        )
        return setConfirm({
          ...(at ?? where()),
          text,
          verb: 'Delete',
          onConfirm: () => {
            act({ case: 'deleteEntity', value: { entityId: id } })
            if (selectedId === id) setSelectedId(null)
          },
        })
      }
      // A track placed by hand goes for every operator; a mark or signal it was made from is free again.
      const track = tracks.find((t) => t.id === id && t.source === 'Operator')
      if (track) {
        const remove = () => {
          for (const p of points.filter((x) => x.trackId === id)) {
            act({ case: 'overrideEntity', value: { entityId: p.id, fieldPath: POINT_TRACK_PATH, value: create(EntitySchema, { pointOfInterest: { trackId: '' } }) } })
            act({ case: 'overrideEntity', value: { entityId: p.id, fieldPath: POINT_STATE_PATH, value: create(EntitySchema, { pointOfInterest: { state: PointState.OPEN } }) } })
          }
          for (const s of signals.filter((x) => x.trackId === id)) {
            act({ case: 'overrideEntity', value: { entityId: s.id, fieldPath: SIGNAL_TRACK_PATH, value: create(EntitySchema, { signal: { trackId: '' } }) } })
          }
          act({ case: 'deleteEntity', value: { entityId: id } })
          if (selectedId === id) setSelectedId(null)
        }
        const text = (
          <>
            Delete <strong>{track.name}</strong>? Every operator loses it.
          </>
        )
        return setConfirm({ ...(at ?? where()), text, verb: 'Delete', onConfirm: remove })
      }
      const zone = zones.find((z) => z.id === id)
      if (zone) {
        const n = rules.filter((r) => r.zoneId === id).length
        const text = (
          <>
            Delete <strong>{zone.name}</strong>? Its alerts clear{n === 1 ? ' and its rule goes' : n > 1 ? ` and its ${n} rules go` : ''} with it.
          </>
        )
        setConfirm({ ...(at ?? where()), text, verb: 'Delete', onConfirm: () => removeZone(id) })
      }
    },
    [teams, zones, presets, tracks, points, signals, assets, rules, ordersOfTeams, act, selectedId, setSelectedId, removeZone],
  )
  // Several rows picked in the left list (Ctrl- or Shift-click) go at once, after one question that says what goes.
  const picked = usePicked()
  const askRemoveMany = useCallback(
    (keys: string[]) => {
      const gone = {
        teams: teams.filter((t) => keys.includes(t.id)),
        zones: zones.filter((z) => keys.includes(z.id)),
        presets: presets.filter((p) => keys.includes(p.id)),
      }
      const n = gone.teams.length + gone.zones.length + gone.presets.length
      if (n === 0) return
      if (n === 1) return askRemove((gone.teams[0] ?? gone.zones[0] ?? gone.presets[0]).id)
      const parts = [
        gone.zones.length && `${gone.zones.length} ${gone.zones.length === 1 ? 'zone' : 'zones'}`,
        gone.teams.length && `${gone.teams.length} ${gone.teams.length === 1 ? 'team' : 'teams'}`,
        gone.presets.length && `${gone.presets.length} ${gone.presets.length === 1 ? 'preset' : 'presets'}`,
      ].filter(Boolean)
      const row = document.querySelector('.overlay--left .table__row--selected')?.getBoundingClientRect()
      const at = row?.width ? { x: row.left + 24, y: row.bottom + 2 } : { x: window.innerWidth / 2 - 110, y: window.innerHeight / 3 }
      const zoneRules = rules.filter((r) => gone.zones.some((z) => z.id === r.zoneId)).length
      setConfirm({
        ...at,
        text: (
          <>
            Delete <strong>{parts.join(', ')}</strong>?{zoneRules > 0 && ` ${zoneRules === 1 ? 'A rule goes' : `${zoneRules} rules go`} with the zones.`}
            {gone.teams.length > 0 && ' Teams disband: their assets go back to the list.'}
          </>
        ),
        verb: 'Delete',
        onConfirm: () => {
          for (const z of gone.zones) removeZone(z.id)
          for (const x of [...gone.teams, ...gone.presets]) act({ case: 'deleteEntity', value: { entityId: x.id } })
          if (selectedId && keys.includes(selectedId)) setSelectedId(null)
          clearPicked()
        },
      })
    },
    [teams, zones, presets, rules, askRemove, removeZone, act, selectedId, setSelectedId],
  )
  // Renaming a team or a zone happens where its name is read: in its row, when the left list shows it,
  // or else in the right panel's header.
  const [renaming, setRenaming] = useState<string | null>(null)
  const rename = (id: string) => {
    setTasking(null)
    setSelectedId(id)
    const row = document.querySelector(`.overlay--left [data-key="${CSS.escape(id)}"]`)?.getBoundingClientRect()
    if (row?.width) setRenaming(id)
    else askZone(id, 'rename')
  }
  const renamed = (id: string, name: string | null) => {
    setRenaming(null)
    if (!name) return
    const team = teams.find((t) => t.id === id)
    if (team) publishTeam({ ...team, name })
    else publishZone(id, (z) => renameZone([z], id, name)[0])
  }
  // Delete (or Backspace) removes the selected team or zone, and F2 renames it, as in any editor,
  // unless a field has the keys.
  const renameRef = useRef(rename)
  useEffect(() => {
    renameRef.current = rename
  })
  // S stars or unstars the selected asset or track (IDENTITY_PLAN step 4).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 's' && e.key !== 'S') return
      if (e.ctrlKey || e.metaKey || e.altKey) return
      const t = e.target
      if (t instanceof HTMLInputElement || t instanceof HTMLTextAreaElement || t instanceof HTMLSelectElement || (t instanceof HTMLElement && t.isContentEditable)) return
      if (drawing || confirm || menu || !selectedId) return
      const it = assets.find((a) => a.id === selectedId) ?? tracks.find((x) => x.id === selectedId)
      if (!it) return
      e.preventDefault()
      setFlag(it.id, 'starred', !it.flags?.starred)
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [drawing, confirm, menu, selectedId, assets, tracks, setFlag])
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Delete' && e.key !== 'Backspace' && e.key !== 'F2') return
      const t = e.target
      if (t instanceof HTMLInputElement || t instanceof HTMLTextAreaElement || (t instanceof HTMLElement && t.isContentEditable)) return
      if (drawing || confirm || menu) return
      if (picked.size > 1 && e.key !== 'F2') {
        e.preventDefault()
        return askRemoveMany([...picked])
      }
      if (!selectedId) return
      const preset = presets.some((x) => x.id === selectedId)
      const placed = tracks.some((x) => x.id === selectedId && x.source === 'Operator')
      if (!teams.some((x) => x.id === selectedId) && !zones.some((x) => x.id === selectedId) && !preset && !placed) return
      if ((preset || placed) && e.key === 'F2') return
      e.preventDefault()
      if (e.key === 'F2') renameRef.current(selectedId)
      else askRemove(selectedId)
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [drawing, confirm, menu, selectedId, teams, zones, presets, tracks, askRemove, picked, askRemoveMany])

  // Right-click menus. Each names the same calls the panels use, aimed at an id rather than at
  // whatever happens to be selected. A zone's or a team's rename opens its panel with the name to type.
  const askZone = (id: string, type: 'rename') => {
    setSelectedId(id)
    if (right.width === 0) right.toggle()
    setZoneIntent({ id, type, n: Date.now() })
  }
  const resumeAsset = (id: string) => act({ case: 'resumeMission', value: { entityId: id } })
  const cancelTask = (id: string) => stopTask(id)
  // Moving an order for later, in place on its node: it keeps its number, and its history says who moved it.
  // Naming a team's order moves every share of it.
  const reschedule = (id: string, w: When) => act({ case: 'rescheduleTask', value: { taskId: id, ...timing(w) } })
  const startNow = (task: Task) => reschedule(task.id, { start: null, end: task.endAt ? { at: task.endAt } : null })
  // The When popover on an order already given, opened where its menu was.
  const [retiming, setRetiming] = useState<{ id: string; startAt?: number; endAt?: number; x: number; y: number } | null>(null)
  const menuActions: MenuActions = {
    setFlag,
    show: (id) => {
      setTasking(null)
      setSelectedId(id)
    },
    order: startOrderFor,
    stop: stopAsset,
    classify: classifyTrack,
    flag: flagTrack,
    merge: mergeTracks,
    split: splitTrack,
    orderOnTrack: (type, assetId, trackId) => {
      const track = tracks.find((t) => t.id === trackId)
      if (track) order(assetId, { type, trackId: track.id, trackName: track.name })
    },
    renameZone: rename,
    setZoneKind: (id, kind) => publishZone(id, (z) => setZoneKind([z], id, kind)[0]),
    deleteZone: (id) => askRemove(id, menuAt.current),
    acknowledge: acknowledgeAlert,
    resume: resumeAsset,
    armContingency: (id, c) => act({ case: 'setContingency', value: { entityId: id, action: CONTINGENCY.to(c) } }),
    setTeam,
    newTeam,
    cancelTask,
    startNow,
    retime: (task) => setRetiming({ id: task.id, startAt: task.startAt, endAt: task.endAt, ...menuAt.current }),
    renameTeam: rename,
    disbandTeam: (id) => askRemove(id, menuAt.current),
    drawZone: (shape) => {
      setTasking(null)
      setDrawing(shape)
    },
    pointAt: (lat: number, lon: number) => markPoint(lat, lon),
    landingAt: (lat: number, lon: number) => markPoint(lat, lon, true),
    trackAt: (lat, lon) => {
      const id = `trk-${crypto.randomUUID()}`
      act({ case: 'publishEntity', value: { entity: trackToEntity(manualTrack(tracks, id, lat, lon, time), time) } })
      setSelectedId(id)
    },
    copyPoint: (lat, lon) => void navigator.clipboard?.writeText(`${lat.toFixed(6)}, ${lon.toFixed(6)}`).catch(() => {}),
  }
  const showMenu = (target: MenuTarget, x: number, y: number, ground: GroundPoint | null = null) => {
    let items: MenuItem[] = []
    let subjectId: string | null = null
    const open = (items: MenuItem[], subjectId: string | null) => {
      // On the map, what can be made at the point goes under what was pointed at.
      if (ground) items = [...items, ...(items.length ? [{ separator: true } as MenuItem] : []), ...groundMenu(ground, menuActions)]
      if (!items.length) return
      // The thing pointed at is what the panel beside the menu should show.
      if (subjectId && subjectId !== selectedId) {
        setTasking(null)
        setSelectedId(subjectId)
      }
      menuAt.current = { x, y }
      setMenu({ x, y, items })
    }
    if (target.type === 'track') {
      // Who could go is the node's to say: ask it, and open the menu with its answer, a moment later.
      const track = tracks.find((t) => t.id === target.id)
      if (!track) return
      const ask = (type: TaskType) => (client ? client.whoCan({ taskType: TASK_TYPE.to(type), trackId: track.id }).catch(() => []) : Promise.resolve([]))
      void Promise.all([ask('investigate'), ask('engage')]).then(([investigate, engage]) =>
        open(
          trackMenu(track, { investigate: investigate.filter((c) => !c.why), engage: engage.filter((c) => !c.why), engageRefused: engageRefusal(engage) }, tracks, menuActions),
          track.id,
        ),
      )
      return
    }
    if (target.type === 'asset') {
      const asset = assets.find((a) => a.id === target.id)
      if (asset) items = assetMenu(asset, taskFor(tasks, asset.id), teams, menuActions)
      subjectId = target.id
    } else if (target.type === 'zone') {
      const zone = zones.find((z) => z.id === target.id)
      if (zone) items = zoneMenu(zone, menuActions)
      subjectId = target.id
    } else if (target.type === 'team') {
      const team = teams.find((t) => t.id === target.id)
      if (team) items = teamMenu(team, membersOf(team, assets), liveTeamOrder(ordersOfTeams, team), menuActions)
      subjectId = target.id
    } else if (target.type === 'assets') {
      items = assetsMenu(menuActions)
    } else if (target.type === 'alert') {
      const alert = alerts.find((a) => a.id === target.id)
      if (alert) items = alertMenu(alert, menuActions)
    } else {
      const task = tasks.find((t) => t.id === target.id)
      if (task) items = taskMenu(task, assets, menuActions)
      subjectId = task?.assetId ?? null
    }
    open(items, subjectId)
  }
  const openRowMenu = (e: React.MouseEvent, target: MenuTarget) => {
    e.preventDefault()
    showMenu(target, e.clientX, e.clientY)
  }
  const openMapMenu = (picked: string | null, x: number, y: number, ground: GroundPoint | null) => {
    // A sounding is a place, not a thing: the ground's menu.
    const id = soundingAt(picked) ? null : picked
    const type = assets.some((a) => a.id === id) ? 'asset' : tracks.some((t) => t.id === id) ? 'track' : 'zone'
    if (id) showMenu({ type, id }, x, y, ground)
    else if (ground) setMenu({ x, y, items: groundMenu(ground, menuActions) })
    else setMenu(null)
  }
  const closeMenu = useCallback(() => setMenu(null), [])
  const onHover = useCallback(
    (id: string | null, x: number, y: number) => setHover(id ? { id, x, y } : null),
    [],
  )

  // The track search filters the map too, but only while its list is open: a filter the operator
  // can't see would just look like tracks gone missing.
  const trackTerms = useMemo(() => words(queries.tracks ?? ''), [queries.tracks])
  const mapTracks = useMemo(
    () =>
      railTab === 'tracks' && left.width > 0 && trackTerms.length
        ? tracks.filter((t) => trackMatches(t, trackTerms, zones))
        : tracks,
    [railTab, left.width, trackTerms, tracks, zones],
  )

  const attention = alerts.filter(needsAttention)
  const attentionLevel = worstLevel(attention)

  const selected = assets.find((a) => a.id === selectedId) ?? null
  const performance = usePerformance(client, selected?.id ?? null, nodeOffline)
  // Its reach through the wind and its divert table (ROUTE_PLANNING_PLAN step 3.3), at the height it plans to fly.
  const reachOn = selected && selected.kind === 'air' && !selected.source ? selected : null
  const { shape: reachShape, full: reach } = useReach(
    client,
    reachOn ? { assetId: reachOn.id, altM: plannedAltM(reachOn, tasks), lat: reachOn.lat, lon: reachOn.lon, left: reachOn.battery } : null,
    nodeOffline,
  )
  const reachId = reachOn?.id
  const mapReach = useMemo(
    // Answered with no outline (it can't get home from here): nothing is drawn, not the still-air ellipse.
    () => {
      if (!reachShape || !reachId) return null
      const line = (l?: { points: { latDeg: number; lonDeg: number }[] }) => (l?.points ?? []).map((p) => ({ lat: p.latDeg, lon: p.lonDeg }))
      return { assetId: reachId, returns: reachShape.returns, points: line(reachShape.outline), oneWay: line(reachShape.oneWay) }
    },
    [reachShape, reachId],
  )
  // An operator's Accept or Keep on a refit that moves a figure by more than 30% (ROUTE_PLANNING_PLAN step 2.3): an
  // override on the asset's fit, which its home node acts on.
  const selectedAssetId = selected?.id
  const decideFit = useCallback(
    (proposalId: string, accept: boolean) => {
      if (!selectedAssetId) return
      act({
        case: 'overrideEntity',
        value: {
          entityId: `fit-${selectedAssetId}`,
          fieldPath: 'performance_fit.decision',
          value: create(EntitySchema, { performanceFit: { decision: `${accept ? 'accept' : 'keep'}:${proposalId}` } }),
        },
      })
    },
    [act, selectedAssetId],
  )
  // A selected track can be dropped from under the operator once it goes unseen too long. Its id
  // then matches nothing, which reads everywhere as no selection (empty panel, no highlight or
  // cage), and track ids are never reused, so it can't come back pointing at a different track.
  const selectedTrack = tracks.find((t) => t.id === selectedId) ?? null
  // A line-of-sight threat's terrain masking (ROUTE_PLANNING_PLAN step 3.2), worked out for the aircraft last
  // selected (or the nearest) at its planned height.
  const maskedFor = useMemo(() => maskFor(selectedTrack, assets, tasks, lastAssetId), [selectedTrack, assets, tasks, lastAssetId])
  const viewshed = useViewshed(client, selectedTrack, maskedFor)
  const mapViewshed = useMemo(
    () => (viewshed && selectedTrack ? { trackId: selectedTrack.id, altM: viewshed.altM, lines: viewshed.outlines.map((l) => l.points.map((p) => ({ lat: p.latDeg, lon: p.lonDeg }))) } : null),
    [viewshed, selectedTrack],
  )
  const capableOnTrack = {
    investigate: useWhoCan(client, 'investigate', selectedTrack?.id ?? null),
    engage: useWhoCan(client, 'engage', selectedTrack?.id ?? null),
  }
  const selectedZone = zones.find((z) => z.id === selectedId) ?? null
  const selectedSource = sources.find((s) => s.id === selectedId) ?? null
  // Each source's lease end, for the asset's On board lines (MESH_DATA_PLAN.md step 6).
  const leases = useMemo(() => new Map(sources.map((s) => [s.id, s.leaseUntil])), [sources])
  const selectedItem = selectedSource ? null : (layers.items.find((i) => i.id === selectedId) ?? null)
  const selectedSignal = signals.find((s) => s.id === selectedId) ?? null
  // The stored route pointed at in the selected order's Route section, drawn dashed on the map (step 4.3c); only while
  // that order is selected.
  const [storedPointed, setStoredPointed] = useState<{ taskId: string; route: StoredRoute } | null>(null)
  // A swept route selected in an order's Route section (step 4.4), drawn as a stored one is while nothing is pointed at.
  const [sweptShown, setSweptShown] = useState<{ taskId: string; points: FlightPoint[] } | null>(null)
  const shownStored =
    storedPointed && storedPointed.taskId === selectedId ? storedPointed.route : sweptShown && sweptShown.taskId === selectedId ? { points: sweptShown.points } : null
  // The bearing pointed at in a signal's panel, by its asset; only while that signal is selected.
  const [bearingPointed, setBearingPointed] = useState<{ signalId: string; assetId: string } | null>(null)
  const shownBearing = bearingPointed && bearingPointed.signalId === selectedId ? bearingPointed.assetId : null
  const selectedPoint = points.find((p) => p.id === selectedId) ?? null
  // The points an order is looking at now: Investigate aims at a point as at a track.
  const investigating = useMemo(
    () => new Set(tasks.filter((t) => isActive(t) && t.spec.type === 'investigate').map((t) => (t.spec as { trackId: string }).trackId)),
    [tasks],
  )
  const pointCapable = useWhoCan(client, 'investigate', selectedPoint?.state === 'open' ? selectedPoint.id : null)
  const selectedTeam = teams.find((t) => t.id === selectedId) ?? null
  // An order selected in the Tasks table opens in the inspector; one the node has since dropped says so.
  const selectedTask = tasks.find((t) => t.id === selectedId) ?? null
  const selectedTeamOrder = ordersOfTeams.find((o) => o.id === selectedId) ?? null
  const ordersSeen = useRef(new Set<string>())
  for (const t of tasks) ordersSeen.current.add(t.id)
  for (const o of ordersOfTeams) ordersSeen.current.add(o.id)
  const orderGone = !!selectedId && !selectedTask && !selectedTeamOrder && ordersSeen.current.has(selectedId)
  // Where the selected asset or track has been, from the group's gateway.
  const mover = selected ?? selectedTrack
  const trail = useTrail(client, mover?.id ?? null, mover)
  const trailColor = selected
    ? selected.link === 'offline'
      ? OFFLINE_COLOR
      : DISPOSITION_COLOR[selected.disposition]
    : selectedTrack
      ? DISPOSITION_COLOR[selectedTrack.disposition]
      : 0
  const trailOnGround = selected ? selected.kind === 'ground' : selectedTrack ? !isAirborne(selectedTrack.platform) : false
  const mapTrail = useMemo<MapTrail | null>(
    () => (trail.available ? { points: trail.points, color: trailColor, onGround: trailOnGround } : null),
    [trail, trailColor, trailOnGround],
  )
  const trailLabel = trail.available === null ? null : trail.available ? 'Last 10 min' : 'Unavailable'
  const hoverAsset = hover ? assets.find((a) => a.id === hover.id) ?? null : null
  const hoverTrack = hover ? tracks.find((t) => t.id === hover.id) ?? null : null
  const hoverZone = hover && !hoverAsset && !hoverTrack ? zones.find((z) => z.id === hover.id) ?? null : null
  // A planned route's turn or level point (ROUTE_PLANNING_PLAN step 4.2): why it is there, its height, when and what
  // is left there.
  const hoverRoute = useMemo(() => {
    const m = hover?.id.match(/^routept:(.+):(\d+)$/)
    if (!m) return null
    const task = tasks.find((t) => t.id === m[1])
    const p = task?.flight?.points[Number(m[2])]
    if (!task || !p) return null
    const unit = assets.find((a) => a.id === task.assetId)?.power === 'fuel' ? 'kg' : 'Wh'
    const at = (p.timeMs - epoch()) / 1000
    const left = p.fuelLeft !== undefined ? (unit === 'kg' ? `${p.fuelLeft.toFixed(1)} kg` : `${Math.round(p.fuelLeft)} Wh`) : null
    return { title: p.why, values: [`${Math.round(p.altM).toLocaleString('en-GB')} m`, timeText(at, time), left].filter(Boolean).join(' · ') }
  }, [hover?.id, tasks, assets, time])

  return (
    <div
      className={wxOn ? 'app app--wx' : 'app'}
      onContextMenu={(e) => {
        // The browser menu has nothing to offer here, except in a text field.
        if (!(e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement)) e.preventDefault()
      }}
    >
      <TopBar
        tasks={tasks.filter(isActive).length}
        alerts={attention.length}
        alertLevel={attentionLevel}
        linksDown={linksDown(assets)}
        nodeOffline={nodeOffline}
        connecting={!ready}
        peers={peers}
        link={link}
        held={held}
        onSetLink={(impairment, node) => act({ case: 'setLinkImpairment', value: { impairment, node } })}
        onOpenAlerts={() => selectRailTab('alerts')}
        simulated={assets.some((a) => a.flags?.simulated) || tracks.some((t) => t.flags?.simulated)}
        exercise={assets.some((a) => a.flags?.exercise) || tracks.some((t) => t.flags?.exercise)}
      />
      <main
        className="app__main"
        style={{ '--left': `${left.width}px`, '--right': `${right.width}px` } as CSSProperties}
      >
        <div className="app__map">
          <Suspense fallback={null}>
          <MapView
            ref={map}
            assets={assets}
            tasks={tasks}
            tracks={mapTracks}
            signals={signals}
            shownBearing={shownBearing}
            points={points}
            zones={zones}
            alerts={alerts}
            time={time}
            selectedId={selectedId}
            selectedGroup={selectedTeam?.memberIds ?? null}
            trail={mapTrail}
            previews={previews}
            storedRoute={shownStored}
            onSelect={select}
            onContextMenu={openMapMenu}
            onHover={onHover}
            // A ground click only while the order needs a point; an Investigate waits on a track marker.
            picking={tasking !== null && TASK_DEFS[tasking.type].target === 'point'}
            pickPrompt={
              tasking && (
                <PickPrompt
                  when={when}
                  now={time}
                  type={tasking.type}
                  callsign={assets.find((a) => a.id === tasking.assetId)?.callsign ?? teams.find((t) => t.id === tasking.assetId)?.name}
                />
              )
            }
            onPickObjective={pickObjective}
            pickFor={tasking ? { assetId: tasking.assetId, startAt: startAt(when.start, time) ?? undefined } : null}
            drawing={drawing}
            onDrawShape={setDrawing}
            onDrawn={zoneDrawn}
            onCancelDraw={cancelDrawing}
            mapStyle={mapStyle}
            display={mapDisplay}
            layerItems={layers.items}
            stations={stations}
            weather={mapWeather}
            onWeatherView={weatherView}
            viewshed={mapViewshed}
            reach={mapReach}
          />
          </Suspense>
        </div>
        <div className="app__map-controls">
          {wxOn && (
            <WeatherControls
              settings={weather}
              onChange={setWeather}
              asset={wxAsset ? { altM: wxAsset.alt, name: wxAsset.callsign } : null}
            />
          )}
          <MapStylePicker value={mapStyle} onChange={setMapStyle} />
          <span className="app__map-controls-divider" />
          <LayersMenu
            display={mapDisplay}
            onDisplay={setMapDisplay}
            terrain={mapStyle === 'terrain'}
            sources={sources}
            layers={layers}
            weather={weather}
            onWeather={setWeather}
            time={time}
            onSelect={(id) => {
              select(id)
              const item = layers.items.find((i) => i.id === id)
              if (item?.coords[0]) map.current?.frame([{ lat: item.coords[0][0], lon: item.coords[0][1] }])
            }}
          />
          <MapSettings value={mapDisplay} onChange={setMapDisplay} />
          <span className="app__map-controls-divider" />
          <button className="btn btn--quiet btn--icon" aria-label="Zoom in" onClick={() => map.current?.zoomIn()}>+</button>
          <button className="btn btn--quiet btn--icon" aria-label="Zoom out" onClick={() => map.current?.zoomOut()}>−</button>
        </div>
        <IconRail
          tab={railTab}
          collapsed={left.width === 0}
          trackCount={tracks.filter(isHeld).length + signals.filter((s) => !isSignalStale(s, time)).length}
          alertCount={attention.length}
          alertLevel={attentionLevel}
          taskCount={tasks.filter(isActive).length}
          agentWorking={agent.working}
          onSelect={selectRailTab}
        />
        <div className={`overlay overlay--left${left.width === 0 ? ' overlay--collapsed' : ''}`}>
          <Sidebar
            tab={railTab}
            assets={assets}
            tasks={tasks}
            tracks={tracks}
            signals={signals}
            points={points}
            investigating={investigating}
            suggestions={suggestions}
            zones={zones}
            teams={teams}
            alerts={alerts}
            time={time}
            selectedId={selectedId}
            onSelect={select}
            onDeleteMany={askRemoveMany}
            onNewTeam={() => newTeam(selected?.id ?? null)}
            onSetTeam={setTeam}
            renaming={renaming}
            onRenamed={renamed}
            onAcknowledge={acknowledgeAlert}
            onAcknowledgeAll={acknowledgeAllAlerts}
            drawing={drawing !== null}
            onNewZone={startDrawing}
            onCancelDraw={cancelDrawing}
            onStop={stopAsset}
            onCancelTask={cancelTask}
            teamOrders={ordersOfTeams}
            onMenu={openRowMenu}
            onStar={(id, on) => setFlag(id, 'starred', on)}
            held={held}
            query={queries[railTab] ?? ''}
            onQuery={(q) => setQueries((all) => ({ ...all, [railTab]: q }))}
            agent={agent}
            agentFocus={agentFocus}
            onPointProposal={setPointedProposal}
            onFrameProposal={frameProposal}
            routeTable={routeTable}
            presets={presets}
          />
        </div>
        <div className={`overlay overlay--right${right.width === 0 ? ' overlay--collapsed' : ''}`}>
          {notice && (
            <p className="app__notice">
              {notice}
              {exposedRetry?.why === notice && (
                <button
                  className="btn btn--quiet app__notice-action"
                  title="Give the same order with exposure Minimise: the least exposed route"
                  onClick={() => {
                    setNotice(null)
                    send(exposedRetry.assetId, exposedRetry.spec, exposedRetry.w, exposedRetry.plan)
                  }}
                >
                  Fly exposed
                </button>
              )}
              {notReadyRetry?.why === notice && (
                <button
                  className="btn btn--quiet app__notice-action"
                  title="Give the same order now: it says the data it is short of until that arrives"
                  onClick={() => {
                    setNotice(null)
                    send(notReadyRetry.assetId, notReadyRetry.spec, notReadyRetry.w, notReadyRetry.plan, true)
                  }}
                >
                  Give anyway
                </button>
              )}
            </p>
          )}
          {presetSelected && routeTable && selectedId ? (
            <PresetDetail
              key={selectedId}
              id={selectedId}
              table={routeTable}
              saved={savedShown}
              onPublish={publishPreset}
              onDuplicate={() => duplicatePreset(selectedId)}
              onDelete={(x, y) => askRemove(selectedId, { x, y })}
            />
          ) : selectedTask || selectedTeamOrder || orderGone ? (
            <OrderDetail
              task={selectedTask}
              order={selectedTeamOrder}
              check={selectedTask ? checks.get(selectedTask.id) : undefined}
              assets={assets}
              teams={teams}
              zones={zones}
              threats={threatTracks}
              client={client}
              ruleZone={(ruleId) => zones.find((z) => z.id === rules.find((r) => r.id === ruleId)?.zoneId)?.name}
              time={time}
              onSelect={select}
              onStop={() => (selectedTask ? cancelTask(selectedTask.id) : selectedTeamOrder && stopAsset(selectedTeamOrder.teamId))}
              onRetime={(x, y) => {
                const t = selectedTask ?? selectedTeamOrder?.shares[0]
                if (t) setRetiming({ id: selectedTask?.id ?? selectedTeamOrder!.id, startAt: t.startAt, endAt: t.endAt, x, y })
              }}
              onShowStored={(r) => setStoredPointed(r && selectedTask ? { taskId: selectedTask.id, route: r } : null)}
              routeTable={routeTable}
              saved={savedShown}
              onShowSwept={(points) => setSweptShown(points && selectedTask ? { taskId: selectedTask.id, points } : null)}
              onFly={(settings) => {
                if (!selectedTask) return
                const given = selectedTask.plan ?? AUTO_PLAN
                const choices = Object.fromEntries(Object.entries(given.choices).filter(([k]) => !(k in settings)))
                send(selectedTask.assetId, selectedTask.spec, NOW, { ...given, settings: { ...given.settings, ...settings }, choices })
              }}
            />
          ) : selectedTeam ? (
            <TeamDetail
              key={`${selectedTeam.id}:${zoneIntent?.id === selectedTeam.id ? zoneIntent.n : 0}`}
              team={selectedTeam}
              teams={teams}
              assets={assets}
              tasks={tasks}
              time={time}
              onSelect={select}
              onRename={(name) => publishTeam({ ...selectedTeam, name })}
              onSetMembers={(memberIds) => publishTeam({ ...selectedTeam, memberIds })}
              onAdd={(id) => setTeam(id, selectedTeam.id)}
              onDisband={(x, y) => askRemove(selectedTeam.id, { x, y })}
              order={ordersOfTeams.find((o) => o.teamId === selectedTeam.id) ?? null}
              picking={tasking?.assetId === selectedTeam.id ? tasking.type : null}
              onOrder={startOrder}
              onCancel={cancelTasking}
              onStop={() => stopAsset(selectedTeam.id)}
              when={when}
              onWhen={setWhen}
              route={route}
              onReschedule={reschedule}
              intent={zoneIntent?.id === selectedTeam.id ? zoneIntent : null}
              agent={teamAgent(selectedTeam.memberIds)}
              jobOpen={jobFormFor === selectedTeam.id}
              onJobOpen={(open) => setJobFormFor(open ? selectedTeam.id : null)}
              onGiveJob={(spec, untilMs) => {
                if (!client) return Promise.reject(new Error('Not connected to the node'))
                const completeBefore = untilMs ? { completeBefore: timestampFromMs(untilMs) } : {}
                return client
                  .request({ case: 'createTask', value: { assigneeId: selectedTeam.id, spec: { spec: specToProto(spec) }, ...completeBefore } })
                  .then(showOrders)
              }}
              zones={zones.map((z) => ({ id: z.id, name: z.name }))}
            />
          ) : selectedSource ? (
            <SourceDetail
              source={selectedSource}
              time={time}
              ticked={layers.ticked}
              onToggle={layers.toggle}
              held={held}
              selfNode={client?.nodeId ?? ''}
              onOnboard={(on) =>
                act({ case: 'overrideEntity', value: { entityId: selectedSource.id, fieldPath: 'source.onboard_off', value: create(EntitySchema, { source: { onboardOff: !on } }) } })
              }
            />
          ) : selectedItem ? (
            <FeatureDetail
              item={selectedItem}
              source={sources.find((s) => s.id === selectedItem.sourceId) ?? null}
              time={time}
              onSelect={select}
              onMarkPoint={() => markPoint(selectedItem.coords[0][0], selectedItem.coords[0][1])}
              onZoneAround={() => zoneDrawn({ circle: { center: { lat: selectedItem.coords[0][0], lon: selectedItem.coords[0][1] }, radiusM: ZONE_AROUND_M } })}
            />
          ) : selectedZone ? (
            <ZoneDetail
              key={`${selectedZone.id}:${zoneIntent?.id === selectedZone.id ? zoneIntent.n : 0}`}
              zone={selectedZone}
              assets={assets}
              tracks={tracks}
              alerts={alerts}
              onSelect={select}
              onRename={renameSelectedZone}
              onSetKind={setSelectedZoneKind}
              onSetLimits={setSelectedZoneLimits}
              onDelete={(x, y) => askRemove(selectedZone.id, { x, y })}
              rules={rules.filter((r) => r.zoneId === selectedZone.id)}
              teams={teams}
              tasks={tasks}
              time={time}
              onSetRule={(r) => act({ case: 'publishEntity', value: { entity: ruleToEntity(r) } })}
              onDeleteRule={(id) => act({ case: 'deleteEntity', value: { entityId: id } })}
              intent={zoneIntent?.id === selectedZone.id ? zoneIntent : null}
            />
          ) : selectedPoint ? (
            <PointDetail
              point={selectedPoint}
              track={tracks.find((t) => t.id === selectedPoint.trackId) ?? null}
              investigating={investigating.has(selectedPoint.id)}
              time={time}
              capable={pointCapable}
              onSelect={select}
              onInvestigate={(assetId) => order(assetId, { type: 'investigate', trackId: selectedPoint.id, trackName: selectedPoint.name })}
              onMakeTrack={() => trackFromPoint(selectedPoint)}
              onDismiss={(d) => dismissPoint(selectedPoint.id, d)}
              // Only a mark an operator made says what it is in their words; a sensor's or TAK's note is theirs.
              onNote={selectedPoint.kept && selectedPoint.markedBy === 'Operator' ? (note) => notePoint(selectedPoint, note) : null}
            />
          ) : selectedSignal ? (
            <SignalDetail
              signal={selectedSignal}
              assets={assets}
              track={tracks.find((t) => t.id === selectedSignal.trackId) ?? null}
              time={time}
              onSelect={select}
              onMakeTrack={() => trackFromSignal(selectedSignal)}
              onShowBearing={(assetId) => setBearingPointed(assetId ? { signalId: selectedSignal.id, assetId } : null)}
            />
          ) : sounding ? (
            <SoundingDetail
              lat={sounding.lat}
              lon={sounding.lon}
              client={client}
              timeMs={wxTimeMs}
              nowMs={wxNowMs}
              model={weather.model}
              asset={
                wxAsset
                  ? { name: wxAsset.callsign, altM: wxAsset.alt, windMs: wxAsset.weatherLimits?.windMs ?? vehicleOf(wxAsset).weather.windMs, gustMs: wxAsset.weatherLimits?.gustMs ?? vehicleOf(wxAsset).weather.gustMs }
                  : null
              }
            />
          ) : selectedTrack ? (
            <TrackDetail
              natoSymbols={mapDisplay.symbols === 'nato'}
              track={selectedTrack}
              assets={assets}
              time={time}
              trail={trailLabel}
              onClassify={classifySelected}
              onFlag={(flag, on) => flagTrack(selectedTrack.id, flag, on)}
              onThreatRange={(m) => setThreatRange(selectedTrack.id, m)}
              onThreatCeiling={(m, agl) => setThreatCeiling(selectedTrack.id, m, agl)}
              onLineOfSight={(on) => setLineOfSight(selectedTrack.id, on)}
              onThreatAntenna={(m) => setThreatAntenna(selectedTrack.id, m)}
              viewshed={viewshed}
              maskedFor={maskedFor && { callsign: maskedFor.asset.callsign, altM: maskedFor.altM }}
              fromSignal={signals.find((s) => s.trackId === selectedTrack.id) ?? null}
              tracks={tracks}
              onMerge={(otherId) => mergeTracks(selectedTrack.id, otherId)}
              onSplit={(memberId) => splitTrack(selectedTrack.id, memberId)}
              suggested={suggestions.get(selectedTrack.id) ?? null}
              onAcceptSuggestion={() => acceptSuggestion(selectedTrack.id)}
              onOrder={orderOnSelectedTrack}
              capable={capableOnTrack}
              onDelete={selectedTrack.source === 'Operator' ? (x, y) => askRemove(selectedTrack.id, { x, y }) : null}
            />
          ) : (
            <DetailPanel
              natoSymbols={mapDisplay.symbols === 'nato'}
              key={selected?.id ?? 'none'}
              asset={selected}
              held={(selected?.node && held.get(selected.node)) || null}
              leases={leases}
              orderCheck={(() => {
                const t = taskFor(tasks, selectedId)
                return t ? checks.get(t.id) : undefined
              })()}
              performance={performance}
              reach={reach}
              onDecideFit={decideFit}
              time={time}
              task={taskFor(tasks, selectedId)}
              failure={lastFailure(tasks, selectedId)}
              trail={trailLabel}
              picking={tasking?.type ?? null}
              onOrder={startOrder}
              onStop={() => selectedId && stopAsset(selectedId)}
              onCancel={cancelTasking}
              onResume={() => selectedId && resumeAsset(selectedId)}
              when={when}
              onWhen={setWhen}
              route={route}
              scheduled={tasks.filter((t) => t.assetId === selectedId && isScheduled(t, time))}
              onReschedule={reschedule}
              onStartNow={startNow}
              onCancelTask={cancelTask}
              agent={(selected?.node && agent.agents.find((a) => a.nodeId === selected.node)) || null}
              job={jobFor(tasks, selectedId)}
              jobOpen={!!selected && jobFormFor === selected.id}
              onJobOpen={(open) => setJobFormFor(open && selected ? selected.id : null)}
              onGiveJob={(spec, untilMs) => {
                if (!client || !selected) return Promise.reject(new Error('Not connected to the node'))
                const completeBefore = untilMs ? { completeBefore: timestampFromMs(untilMs) } : {}
                return client
                  .request({ case: 'createTask', value: { assigneeId: selected.id, spec: { spec: specToProto(spec) }, ...completeBefore } })
                  .then(showOrders)
              }}
              onOpenAgent={() => {
                if (!selected?.node) return
                agent.setTarget(selected.node)
                selectRailTab('agent')
              }}
              samples={(selected && telemetry.get(selected.id)) ?? NO_SAMPLES}
              zones={zones}
              tracks={tracks}
              onSelect={select}
              activity={selected ? activityOf(selected.id) : []}
              engage={selected && pendingEngage?.assetId === selected.id ? pendingEngage.spec : null}
              onConfirmEngage={() => {
                // Confirming a strike that would spend the airframe, said in the review, is what allows it.
                const by = assets.find((a) => a.id === pendingEngage?.assetId)
                const oneWay = !!by && !!munitionFor(by)?.oneWay
                if (pendingEngage) send(pendingEngage.assetId, { ...pendingEngage.spec, ...(oneWay ? { oneWay } : {}) }, when)
                setWhen(NOW)
                setPendingEngage(null)
              }}
              onCancelEngage={() => setPendingEngage(null)}
            />
          )}
        </div>
        <ResizeHandle side="left" width={left.width} onChange={left.setWidth} onToggle={left.toggle} />
        <ResizeHandle side="right" width={right.width} onChange={right.setWidth} onToggle={right.toggle} />
        {wxOn && (
          <AltitudeScale settings={weather} onChange={setWeather} asset={wxAsset ? { altM: wxAsset.alt, name: wxAsset.callsign } : null} />
        )}
        {wxOn && (
          <WeatherTime
            nowMs={wxNowMs}
            span={wxSpan}
            settings={weather}
            onChange={setWeather}
            source={wxRun ? `${wxRun.model} ${runName(wxRun.runMs)}` : 'No weather held'}
            model={wxRun?.model ?? ''}
            observedMs={wxObservedMs}
          />
        )}
      </main>
      {menu && <ContextMenu x={menu.x} y={menu.y} items={menu.items} onClose={closeMenu} />}
      {confirm && (
        <ConfirmPopover x={confirm.x} y={confirm.y} verb={confirm.verb} onConfirm={confirm.onConfirm} onClose={closeConfirm}>
          {confirm.text}
        </ConfirmPopover>
      )}
      {retiming && (
        <WhenPopover
          x={retiming.x}
          y={retiming.y}
          startAt={retiming.startAt}
          endAt={retiming.endAt}
          now={time}
          verb="Move"
          onSet={(w) => reschedule(retiming.id, w)}
          onClose={() => setRetiming(null)}
        />
      )}
      {hover && !menu && hoverAsset && (
        <HoverCard
          asset={hoverAsset}
          task={taskFor(tasks, hoverAsset.id)}
          next={tasks.filter((t) => t.assetId === hoverAsset.id && isScheduled(t, time)).sort((a, b) => (a.startAt ?? 0) - (b.startAt ?? 0))[0] ?? null}
          track={null}
          time={time}
          x={hover.x}
          y={hover.y}
        />
      )}
      {hover && !menu && hoverTrack && (
        <HoverCard asset={null} task={null} track={hoverTrack} time={time} x={hover.x} y={hover.y} />
      )}
      {hover && !menu && hoverZone && <HoverCard asset={null} task={null} track={null} zone={hoverZone} time={time} x={hover.x} y={hover.y} />}
      {hover && !menu && hoverRoute && <HoverCard asset={null} task={null} track={null} routePoint={hoverRoute} time={time} x={hover.x} y={hover.y} />}
    </div>
  )
}

/** What the operator is picking on the map, with the asset's name the bright part: "Click the track DELTA-4 should engage". */
function PickPrompt({ type, callsign, when, now }: { type: TaskType; callsign: string | undefined; when: When; now: number }) {
  const name = <strong>{callsign ?? 'the asset'}</strong>
  const target = TASK_DEFS[type].target
  // An order for later says so, so the click isn't mistaken for one that goes now.
  // "Starts 14:30", "In 15 min", "Now · 45 min".
  const label = whenLabel(when, now)
  const later = when.start || when.end ? <> · {when.start && 'at' in when.start ? `Starts ${label}` : label}</> : null
  if (target === 'track') return <>Click the track {name} should {type === 'engage' ? 'engage' : 'investigate'}{later}</>
  if (target === 'zone') return <>Click the zone {name} should search{later}</>
  return <>Click where {name} {TASK_DEFS[type].ask ?? 'should go'}{later}</>
}
