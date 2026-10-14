import { lazy, Suspense, useCallback, useEffect, useRef, useState, type CSSProperties } from 'react'
import ContextMenu, { type MenuItem } from './components/ContextMenu'
import DetailPanel from './components/DetailPanel'
import HoverCard from './components/HoverCard'
import IconRail, { type RailTab } from './components/IconRail'
import type { MapHandle } from './components/MapView'
import MapStylePicker from './components/MapStylePicker'
import ResizeHandle from './components/ResizeHandle'
import Sidebar from './components/Sidebar'
import TopBar from './components/TopBar'
import TrackDetail from './components/TrackDetail'
import ZoneDetail from './components/ZoneDetail'
import { acknowledge, acknowledgeAll, needsAttention, worstLevel } from './data/alerts'
import { linksDown } from './data/assets'
import { addZone, contains, removeZone, renameZone, setZoneKind, zoneCenter, type ZoneKind, type ZoneShape } from './data/zones'
import { alertMenu, assetMenu, taskMenu, trackMenu, zoneMenu, type MenuActions, type MenuTarget } from './lib/menus'
import { loadZones, saveZones } from './lib/zoneStore'
import type { DrawShape } from './map/ZoneDrawer'
import { assignTask, canTarget, initialWorld, isActive, lastFailure, ORBIT_RADIUS_M, stepWorld, stopTask, TASK_DEFS, taskFor, withZones, type TaskType, type World } from './data/tasks'
import { classify, isHeld } from './data/tracks'
import type { Disposition } from './data/disposition'
import { useMapStyle } from './lib/useMapStyle'
import { usePanelWidth } from './lib/usePanelWidth'
import './components/ui.css'
import './App.css'

// Cesium and Three.js are heavy: load them after the shell has painted.
const MapView = lazy(() => import('./components/MapView'))

export default function App() {
  const [{ time, assets, tasks, tracks, zones, alerts }, setWorld] = useState<World>(() => initialWorld(loadZones()))
  const [selectedId, setSelectedId] = useState<string | null>(null)
  // Set while the operator is choosing an objective on the map: the asset being tasked and the
  // order it's being given. Only orders that need a point get here; the rest are sent from the menu.
  const [tasking, setTasking] = useState<{ assetId: string; type: TaskType } | null>(null)
  // Set while the operator is drawing a new zone on the map, to the shape being drawn. The map
  // takes one kind of click at a time, so this and `tasking` are never both set.
  const [drawing, setDrawing] = useState<DrawShape | null>(null)
  const [railTab, setRailTab] = useState<RailTab>('assets')
  // The open right-click menu, and the last rename or delete it asked of a zone panel.
  const [menu, setMenu] = useState<{ x: number; y: number; items: MenuItem[] } | null>(null)
  // The asset or track under the pointer, for the hover card.
  const [hover, setHover] = useState<{ id: string; x: number; y: number } | null>(null)
  const [zoneIntent, setZoneIntent] = useState<{ id: string; type: 'rename' | 'delete'; n: number } | null>(null)
  const map = useRef<MapHandle>(null)
  const [mapStyle, setMapStyle] = useMapStyle()
  const left = usePanelWidth('panel-left', 240, 180, 520)
  const right = usePanelWidth('panel-right', 264, 200, 520)

  useEffect(() => {
    const t = setInterval(() => setWorld((w) => stepWorld(w, 1)), 1000)
    return () => clearInterval(t)
  }, [])

  // Zones are immutable and only replaced on an edit, so this writes once per change, not per tick.
  useEffect(() => saveZones(zones), [zones])

  // Issuing an order switches the rail to the tab that shows it running, so the operator sees
  // the acknowledgement handshake they just set off rather than having to go looking for it.
  const issuedTasks = useRef(tasks.length)
  useEffect(() => {
    if (tasks.length > issuedTasks.current) setRailTab('tasks')
    issuedTasks.current = tasks.length
  }, [tasks.length])

  const selectRailTab = useCallback(
    (next: RailTab) => {
      setRailTab(next)
      if (left.width === 0) left.toggle()
    },
    [left],
  )

  const cancelTasking = useCallback(() => setTasking(null), [])

  // Esc backs out of tasking, the one modal state in the app.
  useEffect(() => {
    if (!tasking) return
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && setTasking(null)
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [tasking])

  const select = useCallback(
    (id: string | null) => {
      // While a Search order waits for its zone, a click that lands on a zone is the answer.
      if (tasking?.type === 'search') {
        const zone = zones.find((z) => z.id === id)
        if (zone) {
          setWorld((w) => assignTask(w, tasking.assetId, { type: 'search', zoneId: zone.id, zoneName: zone.name }))
          setTasking(null)
          return
        }
      }
      // While an Investigate order waits for its track, a click on a track is the answer.
      if (tasking?.type === 'investigate' || tasking?.type === 'engage') {
        const track = tracks.find((t) => t.id === id)
        const asset = assets.find((a) => a.id === tasking.assetId)
        if (track && asset) {
          const type = tasking.type
          if (canTarget(type, asset, track)) {
            setWorld((w) => assignTask(w, asset.id, { type, trackId: track.id, trackName: track.name }))
            setTasking(null)
          }
          return // a track this asset can't reach is ignored, and the order stays open
        }
      }
      setSelectedId(id)
      setTasking(null) // tasking belongs to one asset; changing asset abandons it
    },
    [tasking, tracks, assets, zones],
  )

  // From a track's panel: send this asset to investigate the selected track.
  const orderOnSelectedTrack = useCallback(
    (type: 'investigate' | 'engage', assetId: string) =>
      setWorld((w) => {
        const track = w.tracks.find((t) => t.id === selectedId)
        return track ? assignTask(w, assetId, { type, trackId: track.id, trackName: track.name }) : w
      }),
    [selectedId],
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
      setWorld((w) => withZones(w, addZone(w.zones, id, shape)))
      setDrawing(null)
      setSelectedId(id)
      if (right.width === 0) right.toggle()
    },
    [right],
  )

  const pickObjective = useCallback(
    (lat: number, lon: number) => {
      setWorld((w) => {
        if (tasking?.type === 'moveTo') return assignTask(w, tasking.assetId, { type: 'moveTo', point: { lat, lon } })
        if (tasking?.type === 'orbit') {
          // A click inside a loiter zone orbits its centre: that's what loiter zones are for.
          const loiter = w.zones.find((z) => z.kind === 'loiter' && contains(z, lat, lon))
          const kind = w.assets.find((x) => x.id === tasking.assetId)?.kind
          const center = loiter ? zoneCenter(loiter) : { lat, lon }
          return assignTask(w, tasking.assetId, { type: 'orbit', center, radiusM: (kind && ORBIT_RADIUS_M[kind]) || 800 })
        }
        return w
      })
      setTasking(null)
    },
    [tasking],
  )

  // Choosing from a New Task menu: an order that needs nothing goes at once, one that needs a
  // point waits for the map click.
  const startOrderFor = useCallback((assetId: string, type: TaskType) => {
    setSelectedId(assetId)
    if (TASK_DEFS[type].target === null) {
      if (type === 'hold' || type === 'returnToBase') setWorld((w) => assignTask(w, assetId, { type }))
      return
    }
    setDrawing(null)
    setTasking({ assetId, type })
  }, [])
  const startOrder = useCallback(
    (type: TaskType) => {
      if (selectedId) startOrderFor(selectedId, type)
    },
    [selectedId, startOrderFor],
  )

  const stopAsset = useCallback((assetId: string) => setWorld((w) => stopTask(w, assetId)), [])

  const classifySelected = useCallback(
    (disposition: Disposition) =>
      setWorld((w) => (selectedId ? { ...w, tracks: classify(w.tracks, selectedId, disposition, w.time) } : w)),
    [selectedId],
  )

  const acknowledgeAlert = useCallback(
    (id: string) => setWorld((w) => ({ ...w, alerts: acknowledge(w.alerts, id) })),
    [],
  )
  const acknowledgeAllAlerts = useCallback(() => setWorld((w) => ({ ...w, alerts: acknowledgeAll(w.alerts) })), [])
  // Zone edits apply to the selected zone, and re-run the alert rules at once (withZones).
  const renameSelectedZone = useCallback(
    (name: string) => setWorld((w) => (selectedId ? withZones(w, renameZone(w.zones, selectedId, name)) : w)),
    [selectedId],
  )
  const setSelectedZoneKind = useCallback(
    (kind: ZoneKind) => setWorld((w) => (selectedId ? withZones(w, setZoneKind(w.zones, selectedId, kind)) : w)),
    [selectedId],
  )
  const deleteSelectedZone = useCallback(() => {
    setWorld((w) => (selectedId ? withZones(w, removeZone(w.zones, selectedId)) : w))
    setSelectedId(null)
  }, [selectedId])

  // Right-click menus. Each names the same calls the panels use, aimed at an id rather than at
  // whatever happens to be selected.
  const askZone = (id: string, type: 'rename' | 'delete') => {
    setSelectedId(id)
    if (right.width === 0) right.toggle()
    setZoneIntent({ id, type, n: Date.now() })
  }
  const menuActions: MenuActions = {
    show: (id) => {
      setTasking(null)
      setSelectedId(id)
    },
    order: startOrderFor,
    stop: stopAsset,
    classify: (trackId, disposition) =>
      setWorld((w) => ({ ...w, tracks: classify(w.tracks, trackId, disposition, w.time) })),
    orderOnTrack: (type, assetId, trackId) =>
      setWorld((w) => {
        const track = w.tracks.find((t) => t.id === trackId)
        return track ? assignTask(w, assetId, { type, trackId: track.id, trackName: track.name }) : w
      }),
    renameZone: (id) => askZone(id, 'rename'),
    setZoneKind: (id, kind) => setWorld((w) => withZones(w, setZoneKind(w.zones, id, kind))),
    deleteZone: (id) => askZone(id, 'delete'),
    acknowledge: acknowledgeAlert,
  }
  const showMenu = (target: MenuTarget, x: number, y: number) => {
    let items: MenuItem[] = []
    let subjectId: string | null = null
    if (target.type === 'asset') {
      const asset = assets.find((a) => a.id === target.id)
      if (asset) items = assetMenu(asset, taskFor(tasks, asset.id), menuActions)
      subjectId = target.id
    } else if (target.type === 'track') {
      const track = tracks.find((t) => t.id === target.id)
      if (track) items = trackMenu(track, assets, menuActions)
      subjectId = target.id
    } else if (target.type === 'zone') {
      const zone = zones.find((z) => z.id === target.id)
      if (zone) items = zoneMenu(zone, menuActions)
      subjectId = target.id
    } else if (target.type === 'alert') {
      const alert = alerts.find((a) => a.id === target.id)
      if (alert) items = alertMenu(alert, menuActions)
    } else {
      const task = tasks.find((t) => t.id === target.id)
      if (task) items = taskMenu(task, assets, menuActions)
      subjectId = task?.assetId ?? null
    }
    if (!items.length) return
    // The thing pointed at is what the panel beside the menu should show.
    if (subjectId && subjectId !== selectedId) {
      setTasking(null)
      setSelectedId(subjectId)
    }
    setMenu({ x, y, items })
  }
  const openRowMenu = (e: React.MouseEvent, target: MenuTarget) => {
    e.preventDefault()
    showMenu(target, e.clientX, e.clientY)
  }
  const openMapMenu = (id: string | null, x: number, y: number) => {
    const type = assets.some((a) => a.id === id) ? 'asset' : tracks.some((t) => t.id === id) ? 'track' : 'zone'
    if (id) showMenu({ type, id }, x, y)
    else setMenu(null)
  }
  const closeMenu = useCallback(() => setMenu(null), [])
  const onHover = useCallback(
    (id: string | null, x: number, y: number) => setHover(id ? { id, x, y } : null),
    [],
  )

  const attention = alerts.filter(needsAttention)
  const attentionLevel = worstLevel(attention)

  const selected = assets.find((a) => a.id === selectedId) ?? null
  // A selected track can be dropped from under the operator once it goes unseen too long. Its id
  // then matches nothing, which reads everywhere as no selection (empty panel, no highlight or
  // cage), and track ids are never reused, so it can't come back pointing at a different track.
  const selectedTrack = tracks.find((t) => t.id === selectedId) ?? null
  const selectedZone = zones.find((z) => z.id === selectedId) ?? null
  const hoverAsset = hover ? assets.find((a) => a.id === hover.id) ?? null : null
  const hoverTrack = hover ? tracks.find((t) => t.id === hover.id) ?? null : null

  return (
    <div
      className="app"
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
        onOpenAlerts={() => selectRailTab('alerts')}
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
            tracks={tracks}
            zones={zones}
            alerts={alerts}
            time={time}
            selectedId={selectedId}
            onSelect={select}
            onContextMenu={openMapMenu}
            onHover={onHover}
            // A ground click only while the order needs a point; an Investigate waits on a track marker.
            picking={tasking !== null && TASK_DEFS[tasking.type].target === 'point'}
            pickPrompt={
              tasking
                ? TASK_DEFS[tasking.type].target === 'track'
                  ? `Click the track ${assets.find((a) => a.id === tasking.assetId)?.callsign ?? 'the asset'} should ${tasking.type === 'engage' ? 'engage' : 'investigate'}`
                  : TASK_DEFS[tasking.type].target === 'zone'
                    ? `Click the zone ${assets.find((a) => a.id === tasking.assetId)?.callsign ?? 'the asset'} should search`
                    : `Click where ${assets.find((a) => a.id === tasking.assetId)?.callsign ?? 'the asset'} ${TASK_DEFS[tasking.type].ask ?? 'should go'}`
                : ''
            }
            onPickObjective={pickObjective}
            drawing={drawing}
            onDrawShape={setDrawing}
            onDrawn={zoneDrawn}
            onCancelDraw={cancelDrawing}
            mapStyle={mapStyle}
          />
          </Suspense>
        </div>
        <div className="app__map-controls">
          <MapStylePicker value={mapStyle} onChange={setMapStyle} />
          <span className="app__map-controls-divider" />
          <button className="btn btn--quiet btn--icon" aria-label="Zoom in" onClick={() => map.current?.zoomIn()}>+</button>
          <button className="btn btn--quiet btn--icon" aria-label="Zoom out" onClick={() => map.current?.zoomOut()}>−</button>
          <button className="btn btn--quiet" onClick={() => map.current?.reset()}>Reset</button>
        </div>
        <IconRail
          tab={railTab}
          collapsed={left.width === 0}
          trackCount={tracks.filter(isHeld).length}
          alertCount={attention.length}
          alertLevel={attentionLevel}
          taskCount={tasks.filter(isActive).length}
          onSelect={selectRailTab}
        />
        <div className={`overlay overlay--left${left.width === 0 ? ' overlay--collapsed' : ''}`}>
          <Sidebar
            tab={railTab}
            assets={assets}
            tasks={tasks}
            tracks={tracks}
            zones={zones}
            alerts={alerts}
            time={time}
            selectedId={selectedId}
            onSelect={select}
            onAcknowledge={acknowledgeAlert}
            onAcknowledgeAll={acknowledgeAllAlerts}
            drawing={drawing !== null}
            onNewZone={startDrawing}
            onCancelDraw={cancelDrawing}
            onStop={stopAsset}
            onMenu={openRowMenu}
          />
        </div>
        <div className={`overlay overlay--right${right.width === 0 ? ' overlay--collapsed' : ''}`}>
          {selectedZone ? (
            <ZoneDetail
              key={`${selectedZone.id}:${zoneIntent?.id === selectedZone.id ? zoneIntent.n : 0}`}
              zone={selectedZone}
              assets={assets}
              tracks={tracks}
              alerts={alerts}
              onSelect={select}
              onRename={renameSelectedZone}
              onSetKind={setSelectedZoneKind}
              onDelete={deleteSelectedZone}
              intent={zoneIntent?.id === selectedZone.id ? zoneIntent : null}
            />
          ) : selectedTrack ? (
            <TrackDetail
              track={selectedTrack}
              assets={assets}
              time={time}
              onClassify={classifySelected}
              onOrder={orderOnSelectedTrack}
            />
          ) : (
            <DetailPanel
              key={selected?.id ?? 'none'}
              asset={selected}
              time={time}
              task={taskFor(tasks, selectedId)}
              failure={lastFailure(tasks, selectedId)}
              picking={tasking !== null}
              onOrder={startOrder}
              onStop={() => selectedId && stopAsset(selectedId)}
              onCancel={cancelTasking}
            />
          )}
        </div>
        <ResizeHandle side="left" width={left.width} onChange={left.setWidth} onToggle={left.toggle} />
        <ResizeHandle side="right" width={right.width} onChange={right.setWidth} onToggle={right.toggle} />
      </main>
      {menu && <ContextMenu x={menu.x} y={menu.y} items={menu.items} onClose={closeMenu} />}
      {hover && !menu && hoverAsset && (
        <HoverCard asset={hoverAsset} task={taskFor(tasks, hoverAsset.id)} track={null} time={time} x={hover.x} y={hover.y} />
      )}
      {hover && !menu && hoverTrack && (
        <HoverCard asset={null} task={null} track={hoverTrack} time={time} x={hover.x} y={hover.y} />
      )}
    </div>
  )
}
