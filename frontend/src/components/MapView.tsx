import '../cesium-setup'
import { emergencyOf } from '../data/identity'
import { assetSidc, trackSidc } from '../data/symbology'
import {
  ArcType,
  ClassificationType,
  BoundingSphere,
  Camera,
  Cartesian2,
  Cartesian3,
  Cartographic,
  Color,
  ColorGeometryInstanceAttribute,
  ColorMaterialProperty,
  ComponentDatatype,
  Credit,
  DistanceDisplayCondition,
  DistanceDisplayConditionGeometryInstanceAttribute,
  Geometry,
  GeometryAttribute,
  type GeometryAttributes,
  PrimitiveType,
  DirectionalLight,
  type Entity,
  GeometryInstance,
  HeadingPitchRange,
  HeadingPitchRoll,
  TerrainProvider,
  WebMercatorTilingScheme,
  EllipsoidalOccluder,
  Ellipsoid,
  GroundPrimitive,
  HeightReference,
  HorizontalOrigin,
  Ion,
  type Label,
  LabelCollection,
  LabelStyle,
  Material,
  Math as CesiumMath,
  PerInstanceColorAppearance,
  PolygonGeometry,
  PolygonHierarchy,
  PolylineColorAppearance,
  PolylineGeometry,
  PolylineMaterialAppearance,
  Primitive,
  PolylineDashMaterialProperty,
  PolylineGlowMaterialProperty,
  CallbackProperty,
  Rectangle,
  SceneTransforms,
  ScreenSpaceEventHandler,
  ScreenSpaceEventType,
  Transforms,
  UrlTemplateImageryProvider,
  VerticalOrigin,
  Viewer,
} from 'cesium'
import { LayerOverlay } from '../map/LayerOverlay'
import { ZoneLineMaterialProperty } from '../map/zoneLine'
import { WeatherLayer, type Box, type WeatherShown } from '../map/weather/WeatherLayer'
import type { FrameInfo } from '../map/weather/wxWorker'
import './WeatherStrip.css'
import type { LayerItem } from '../data/sources'
import 'cesium/Build/Cesium/Widgets/widgets.css'
import { useEffect, useImperativeHandle, useRef, useState, type ReactNode, type Ref } from 'react'
import { isActive as isAlertActive, worstLevel, type Alert, type AlertLevel } from '../data/alerts'
import { QUIET_S, reachOf, type Asset } from '../data/assets'
import { canFire } from '../data/supplies'
import { isSignalStale, type Signal } from '../data/signals'
import type { Point } from '../data/points'
import { sensorOf } from '../data/sensors'
import { isAirborne } from '../data/contacts'
import { distanceText, isStale, uncertaintyAt, type Track } from '../data/tracks'
import { outlineOf } from '../data/uncertainty'
import { activeAt, areaKm2, contains, limitsText, objectiveConflict, outline, type LatLon, type Zone, type ZoneKind, type ZoneShape } from '../data/zones'
import { advance, alongGeodesic, KNOT_MS, metresBetween, M_PER_DEG } from '../data/geo'
import { vehicleOf } from '../vehicles'
import { destination, isActive, statusLabel, TASK_DEFS, type Task } from '../data/tasks'
import type { Preview } from '../data/preview'
import { MarkerOverlay, type ProjectedMarker, type ProjectedRing, type ProjectedTrack } from '../lib/MarkerOverlay'
import { setCursor } from '../lib/cursorStore'
import { getBasemap, type MapStyle } from '../map/basemap'
import { groundMaterial } from '../map/ground'
import {
  featureSource,
  fetchFeatureTile,
  tilesAround,
  type Area,
  type FeatureSource,
  type FeatureTier,
  type WaterClass,
  type MapFeatures,
  type Place,
  type PlaceKind,
  type Road,
  type RoadClass,
  type TileId,
} from '../map/features'
import { DEFAULT_DISPLAY, type MapDisplay, type MapLayers } from '../lib/useMapStyle'
import { warmTileCache } from '../map/prefetch'
import { TerrariumTerrainProvider } from '../map/TerrariumTerrainProvider'
import { DraftOverlay } from '../map/DraftOverlay'
import { ZoneDrawer, type DraftState, type DrawShape } from '../map/ZoneDrawer'
import ZoneDraftPanel from './ZoneDraftPanel'
import { groundPick, type GroundHeight } from '../map/groundPick'
import { ALERT_COLOR, COLORS, DISPOSITION_COLOR, hex, OBJECTIVE_COLOR as OBJECTIVE_CSS, OFFLINE_COLOR, ZONE_KIND_COLOR } from '../lib/tokens'
import { soundingAt, soundingId } from '../data/sounding'
import './MapView.css'

export interface MapHandle {
  zoomIn: () => void
  zoomOut: () => void
  reset: () => void
  /** Brings these points into view, at the same pitch and bearing as a fly-to. */
  frame: (points: LatLon[]) => void
}

interface Props {
  assets: Asset[]
  tasks: Task[]
  tracks: Track[]
  /** Emitters heard: a located one's mark, and the selected one's ellipse or, unlocated, its lines of bearing. */
  signals: Signal[]
  /** The asset whose bearing on the selected signal is pointed at in its panel: that one line, even once located. */
  shownBearing?: string | null
  /** Marked points: a small hollow diamond each, with its ellipse; dismissed ones not drawn. */
  points: Point[]
  zones: Zone[]
  /** Active ones colour the zone they're about. */
  alerts: Alert[]
  /** Simulation clock, for which tracks have gone stale. */
  time: number
  selectedId: string | null
  /** A selected team's members: lit as selected with it, and framed together. */
  selectedGroup?: string[] | null
  onSelect: (id: string | null) => void
  /** Right-click: the id under the pointer (or null) and where it was, in window pixels. */
  onContextMenu?: (id: string | null, x: number, y: number, ground: { lat: number; lon: number } | null) => void
  /** The asset or track under the pointer changed (null when it left), with where, in window pixels. */
  onHover?: (id: string | null, x: number, y: number) => void
  /** While true a click picks an objective on the ground instead of selecting an asset. */
  picking: boolean
  /** The hint shown while picking, naming the order and the asset ("Click where ALPHA-1 should go"). */
  pickPrompt: ReactNode
  onPickObjective: (lat: number, lon: number) => void
  /** Who the point is picked for and when it sets off, so the warning judges zones as it will find them: in force
   * at its arrival, at its height. */
  pickFor?: { assetId: string; startAt?: number } | null
  /** While set, clicks draw a zone of this shape instead of selecting. */
  drawing: DrawShape | null
  onDrawShape: (shape: DrawShape) => void
  onDrawn: (shape: ZoneShape) => void
  onCancelDraw: () => void
  mapStyle: MapStyle
  /** How bright the ground is drawn and which of its layers are shown. */
  display?: MapDisplay
  /** Every item of the outside layers the operator has ticked (DATA_SOURCES_PLAN.md); none by default. */
  layerItems?: LayerItem[]
  /** Every airfield's latest report held, drawn or not: the weather probe's nearest METAR. */
  stations?: LayerItem[]
  /** The weather drawn (WEATHER_PLAN.md step 2), without where it goes among the imagery; null for none. */
  weather?: Omit<WeatherShown, 'ground'> | null
  /** The view to fetch weather over, as the camera stops while weather is drawn; empty when it no longer is. */
  onWeatherView?: (boxes: Box[]) => void
  /** The weather frame now drawn, once its tiles are in; null when none. */
  onWeatherFrame?: (frame: FrameInfo | null) => void
  /** Where the selected asset or track has been, drawn faintly under it; null for none. */
  trail?: MapTrail | null
  /** The agent's proposals waiting for a decision, drawn dashed; `bright` the one pointed at. */
  previews?: { preview: Preview; bright: boolean }[]
  /** The selected threat's viewshed at the asset's planned height (ROUTE_PLANNING_PLAN step 3.2): the edges between
   * where it sees and where the ground hides, each a line, closed where it comes round. */
  viewshed?: { trackId: string; altM: number; lines: { lat: number; lon: number }[][] } | null
  /**
   * The selected asset's reach through the wind from its node (ROUTE_PLANNING_PLAN step 3.3): drawn in place of the
   * still-air ellipse once it answers.
   */
  reach?: { assetId: string; returns: boolean; points: { lat: number; lon: number }[]; oneWay: { lat: number; lon: number }[] } | null
  /** The selected order's stored route pointed at in its Route section, drawn dashed (ROUTE_PLANNING_PLAN step 4.3c). */
  storedRoute?: { points: { lat: number; lon: number; altM: number }[] } | null
  ref?: Ref<MapHandle>
}

export interface MapTrail {
  /** Oldest first; `alt` is true metres, used for what flies. */
  points: { lat: number; lon: number; alt: number }[]
  color: number
  /** Drawn on the terrain rather than at its altitude: ground vehicles and ground contacts. */
  onGround: boolean
}

/** A selected item's brackets and name tag on the map, at window pixels. */
interface Tag {
  key: string
  x: number
  y: number
  label: string
  color: number
}
/** How opaque an asset's 3D body is: a tinted glass under its outline. */
const BODY_ALPHA = 0.28
/** The trail sits this many true metres off the ground, clear of z-fighting with it. */
const TRAIL_LIFT_M = 8
// Kept out of the literal: Cesium honours it on polylines, but its typings don't list it there.
const NO_DEPTH_TEST = { disableDepthTestDistance: Number.POSITIVE_INFINITY }
const NO_PREVIEWS: { preview: Preview; bright: boolean }[] = []
const NO_ITEMS: LayerItem[] = []

// High Atlas, around Imlil (south of Marrakech, Morocco).
const HOME = Rectangle.fromDegrees(-8.2, 30.85, -7.6, 31.25)
// An oblique camera framing HOME, not a straight top-down fit to the rectangle (what
// `destination: HOME` on its own gives you): looking straight down from altitude, the relief
// barely occupies any depth relative to the viewing distance, so perspective convergence is
// nearly invisible and the scene reads as flat/orthographic no matter the projection. Tilting the
// camera and bringing it in closer is what actually makes it look like a 3D perspective view.
const HOME_CENTER = Rectangle.center(HOME)
const HOME_VIEW = {
  destination: Cartesian3.fromDegrees(CesiumMath.toDegrees(HOME_CENTER.longitude), CesiumMath.toDegrees(HOME_CENTER.latitude) - 0.75, 150_000),
  orientation: { heading: 0, pitch: CesiumMath.toRadians(-38), roll: 0 },
}
const EXAGGERATION = 1.5

// Tiles pulled onto disk up front (see map/prefetch.ts). Detail narrows as it deepens:
// each level quadruples the tiles, and every style layer costs its own request, so
// covering the whole home view at the deepest level would run to tens of thousands.
const PREFETCH_REGIONS = [
  // The whole home view, enough to fly around in.
  { west: -8.2, south: 30.85, east: -7.6, north: 31.25, minLevel: 0, maxLevel: 12 },
  // ~20 km around the fleet, where relief starts to read.
  { west: -8.01, south: 30.96, east: -7.81, north: 31.14, minLevel: 13, maxLevel: 14 },
  // ~8 km: the ground the fleet is actually on.
  { west: -7.95, south: 31.02, east: -7.87, north: 31.09, minLevel: 15, maxLevel: 16 },
]
// The terrain style's ground detail, read around wherever the camera is looking. Deeper zooms
// carry smaller things, so each tier reads deeper but over less ground, and only once the camera
// is low enough for what it carries to show.
const FEATURE_TIERS: FeatureTier[] = [
  // City and town names, from far out.
  { zoom: 8, radiusM: 250_000, maxHeightM: 400_000, places: ['city', 'town'], roads: [], waterways: [], areas: false, buildings: false },
  // Main roads, rivers and built-up areas.
  {
    zoom: 11, radiusM: 60_000, maxHeightM: 250_000,
    places: [], roads: ['motorway', 'trunk', 'primary', 'secondary'], waterways: ['river', 'canal'], areas: true, buildings: false,
  },
  // Villages, peaks, lesser roads and streams.
  {
    zoom: 12, radiusM: 20_000, maxHeightM: 60_000,
    places: ['village', 'peak'], roads: ['tertiary'], waterways: ['stream'], areas: false, buildings: false,
  },
  // Streets and building outlines, near the ground only.
  { zoom: 14, radiusM: 4_000, maxHeightM: 10_000, places: [], roads: ['minor', 'service'], waterways: [], areas: false, buildings: true },
]
const basemap = getBasemap()

/**
 * The map's text face: Inter (the interface's own typeface, see index.css), bundled so it looks the
 * same on every machine. At map label sizes it runs at 400, not the lighter 300 the labels used to
 * use: a Light stem at 8 px resolves to well under one pixel and greys out, where Regular gives a
 * stem the rasteriser can actually land on. Smaller than before, and crisp because the glyphs are
 * rasterised well past the buffer's own density (TEXT_SCALE).
 */
const MAP_FONT = `'Geist Variable', system-ui, sans-serif`
const MAP_WEIGHT = 400
/** Each kind of place shows only from close enough that names don't pile up, quieter the smaller it is. */
const PLACE_STYLE: Record<PlaceKind, { size: number; alpha: number; maxM: number }> = {
  city: { size: 9, alpha: 0.95, maxM: 400_000 },
  town: { size: 8, alpha: 0.85, maxM: 60_000 },
  village: { size: 7, alpha: 0.8, maxM: 12_000 },
  peak: { size: 7, alpha: 0.7, maxM: 25_000 },
}
/**
 * Roads, major to minor: lighter and wider the more major. Widths in CSS pixels; each is left out
 * beyond maxM from the camera.
 */
const ROAD_STYLE: Record<RoadClass, { color: string; width: number; maxM: number }> = {
  motorway: { color: '#d8d8dc', width: 2, maxM: 300_000 },
  trunk: { color: '#d8d8dc', width: 2, maxM: 300_000 },
  primary: { color: '#c2c2c7', width: 1.6, maxM: 300_000 },
  secondary: { color: '#a8a8ae', width: 1.25, maxM: 300_000 },
  tertiary: { color: '#8e8e94', width: 1, maxM: 300_000 },
  // City streets: continuing the same scale of greys, quieter than every road above them.
  minor: { color: '#7c7c82', width: 1, maxM: 15_000 },
  service: { color: '#6e6e74', width: 1, maxM: 8_000 },
}
/**
 * Rivers and streams: a cool grey, a shade apart from the roads' neutral one so water never reads as a road,
 * and thinner and quieter than a road of the same reach.
 */
const WATER_STYLE: Record<WaterClass, { color: string; width: number; maxM: number }> = {
  river: { color: '#8c98a6', width: 1.25, maxM: 300_000 },
  canal: { color: '#8c98a6', width: 1, maxM: 60_000 },
  stream: { color: '#77818c', width: 1, maxM: 25_000 },
}
/** The ground detail drawn as lines, each its own primitive per tile so each can be shown or hidden. */
type LineKind = 'roads' | 'rivers'
const LINE_KINDS: LineKind[] = ['roads', 'rivers']
/** A 0xRRGGBB token as a Cesium colour. */
const cesiumColor = (hex: number) => Color.fromBytes((hex >> 16) & 255, (hex >> 8) & 255, hex & 255)

Camera.DEFAULT_VIEW_RECTANGLE = HOME
Camera.DEFAULT_VIEW_FACTOR = 0
Ion.defaultAccessToken = ''

export default function MapView({
  assets,
  tasks,
  tracks,
  signals,
  shownBearing = null,
  points,
  zones,
  alerts,
  time,
  selectedId,
  selectedGroup = null,
  onSelect,
  onContextMenu,
  onHover,
  picking,
  pickFor,
  pickPrompt,
  onPickObjective,
  drawing,
  onDrawShape,
  onDrawn,
  onCancelDraw,
  mapStyle,
  display = DEFAULT_DISPLAY,
  trail = null,
  previews = NO_PREVIEWS,
  layerItems = NO_ITEMS,
  stations = NO_ITEMS,
  weather = null,
  onWeatherView,
  onWeatherFrame,
  viewshed = null,
  reach = null,
  storedRoute = null,
  ref,
}: Props) {
  const mapRef = useRef<HTMLDivElement>(null)
  const overlayRef = useRef<HTMLCanvasElement>(null)
  const windRef = useRef<HTMLCanvasElement>(null)
  const weatherRef = useRef<WeatherLayer | null>(null)
  const ringLabelsRef = useRef<HTMLDivElement>(null)
  const draftRef = useRef<HTMLCanvasElement>(null)
  const fpsRef = useRef<HTMLSpanElement>(null)
  const viewerRef = useRef<Viewer | null>(null)
  const drawOverlay = useRef<(() => void) | null>(null)
  const drawer = useRef<ZoneDrawer | null>(null)
  /** Shows or hides the terrain style's ground detail (names, roads, built-up areas). */
  const detailRef = useRef<((on: boolean) => void) | null>(null)
  const groundRef = useRef<Material | null>(null)
  // The display settings, read by the map's own code (kept current by the effect below); and its call to
  // re-show the layers.
  const displayRef = useRef(display)
  const applyLayersRef = useRef<(() => void) | null>(null)
  /** The drawn ground height at a point, once the viewer is up, for what is placed outside it. */
  const groundAtRef = useRef<GroundHeight | null>(null)
  /** The ticked outside layers' points. */
  const layerOverlayRef = useRef<LayerOverlay | null>(null)
  /** The zone being drawn, as the coordinate panel reads it; null when nothing is being drawn. */
  const [draft, setDraft] = useState<DraftState | null>(null)
  // While choosing an objective: the zone rule the point under the cursor would break, if any.
  const [pickWarning, setPickWarning] = useState<string | null>(null)

  // Latest props for the render loop and event handlers, without re-creating the viewer.
  /** The selected order's route points on the map, for the hover card (ROUTE_PLANNING_PLAN step 4.2). */
  const routeTargets = useRef<{ id: string; at: Cartesian3 }[]>([])
  const live = useRef({ assets, tasks, tracks, signals, shownBearing, points, zones, alerts, time, selectedId, selectedGroup, previews, onSelect, onContextMenu, onHover, picking, pickFor, onPickObjective, drawing, onDrawn, weatherOn: !!weather, viewshed, reach })
  const syncAltitude = useRef<(() => void) | null>(null)
  // MapView re-renders for reasons that have nothing to do with the map — a panel being dragged
  // re-renders App on every pointermove, and this effect has no dependency list because
  // `onSelect` must always be current. Without this guard each of those renders re-synced every
  // entity and requested a full globe render for a
  // scene that had not changed, i.e. a hundred full redraws a second while resizing a panel.
  const synced = useRef<{ assets: Asset[]; tasks: Task[]; tracks: Track[]; zones: Zone[]; selectedId: string | null; shownBearing: string | null; previews: Props['previews']; viewshed: Props['viewshed']; reach: Props['reach'] } | null>(null)
  useEffect(() => {
    live.current = { assets, tasks, tracks, signals, shownBearing, points, zones, alerts, time, selectedId, selectedGroup, previews, onSelect, onContextMenu, onHover, picking, pickFor, onPickObjective, drawing, onDrawn, weatherOn: !!weather, viewshed, reach }
    const was = synced.current
    if (was?.assets === assets && was.tasks === tasks && was.tracks === tracks && was.zones === zones && was.selectedId === selectedId && was.shownBearing === shownBearing && was.previews === previews && was.viewshed === viewshed && was.reach === reach) return
    synced.current = { assets, tasks, tracks, zones, selectedId, shownBearing, previews, viewshed, reach }
    // The fleet moved or the selection changed: only the marker layer needs redrawing. Heights
    // first, so the redraw places markers on this tick's terrain rather than the last one's.
    syncAltitude.current?.()
    drawOverlay.current?.()
  })

  useImperativeHandle(ref, () => ({
    zoomIn: () => viewerRef.current?.camera.zoomIn(viewerRef.current.camera.positionCartographic.height * 0.4),
    zoomOut: () => viewerRef.current?.camera.zoomOut(viewerRef.current.camera.positionCartographic.height * 0.6),
    reset: () => viewerRef.current?.camera.flyTo({ ...HOME_VIEW, duration: 1.2 }),
    frame: (points) => {
      const viewer = viewerRef.current
      if (!viewer || !points.length) return
      const sphere = BoundingSphere.fromPoints(points.map((p) => Cartesian3.fromDegrees(p.lon, p.lat, 3300 * EXAGGERATION)))
      viewer.camera.flyToBoundingSphere(sphere, {
        offset: new HeadingPitchRange(viewer.camera.heading, CesiumMath.toRadians(-50), Math.max(6_000, sphere.radius * 3)),
        duration: 1.2,
      })
    },
  }))

  useEffect(() => {
    const viewer = new Viewer(mapRef.current!, {
      baseLayer: false,
      baseLayerPicker: false,
      geocoder: false,
      homeButton: false,
      sceneModePicker: false,
      navigationHelpButton: false,
      animation: false,
      timeline: false,
      fullscreenButton: false,
      infoBox: false,
      selectionIndicator: false,
      requestRenderMode: true,
      maximumRenderTimeChange: Infinity,
      useDefaultRenderLoop: false, // our own loop below caps the frame rate
      // Render at exactly the display's pixel density: one drawing-buffer pixel per screen pixel,
      // so lines and text land on whole pixels with no resampling by the browser afterwards.
      useBrowserRecommendedResolution: false,
      // 2x supersampling (resolutionScale below) already smooths edges, so 4 samples on top of
      // it only multiplied the fill cost.
      msaaSamples: 2,
      // Nothing on the map is translucent: skip the OIT buffers and passes.
      orderIndependentTranslucency: false,
      // Cesium draws into its own MSAA framebuffer; a multisampled canvas would only add a second resolve.
      contextOptions: { webgl: { antialias: false } },
    })
    viewerRef.current = viewer
    const { scene, camera } = viewer

    // --- Image quality -----------------------------------------------------
    // Crisp over realistic: no supersampling, ambient occlusion, FXAA, atmosphere or haze. Edges
    // come from MSAA, the ground's lines are antialiased in its own shader (map/ground.ts), and
    // text is drawn at device pixels (see `tag` below). FXAA in particular softened every thin
    // line and every label on the map to clean up aliasing that MSAA already handles.
    // Supersample 2x, always: the same size as the screen's pixels doubled each way, then
    // downsampled by the browser. Text is rasterised finer still (see `px` and TEXT_SCALE).
    const STILL_SCALE = 2
    viewer.resolutionScale = STILL_SCALE
    scene.postProcessStages.fxaa.enabled = false
    scene.postProcessStages.ambientOcclusion.enabled = false

    // Cesium sizes label text in drawing-buffer pixels, not CSS pixels (unlike lines and points),
    // so every size here is scaled by the device pixel ratio. Measured: a label's on-screen size
    // does not change with resolutionScale (Cesium scales it with the buffer), so supersampling
    // alone would only magnify the same texels. Glyphs are therefore rasterised at TEXT_SCALE times
    // the size and drawn at 1 / TEXT_SCALE, so a buffer pixel of text comes from more than one
    // texel. Oversampling the glyphs past the buffer's own density (TEXT_SCALE > STILL_SCALE) is
    // what keeps small text crisp: the thin stems land on texel boundaries instead of between them.
    // Labels are never scaled with distance either, which resampled the text and is what made it soft.
    //
    // Minimal on purpose: one regular weight, no dark outline (a black stroke round every glyph
    // is what made the text read as heavy and bold), hierarchy carried by size and brightness.
    const TEXT_SCALE = 4
    const px = (css: number) => Math.round(css * window.devicePixelRatio * TEXT_SCALE)
    const LABEL_SCALE = 1 / TEXT_SCALE
    const LABEL_TEXT = Color.fromCssColorString('#f2f2f7')
    // Apple Maps' trick: a thin halo in the colour of the ground behind the text, not a dark
    // outline, so a label separates from a line under it without its letters getting heavier.
    const HALO = Color.fromCssColorString('#3e3e43').withAlpha(0.9)
    /** The look shared by every label on the map, `lift` CSS pixels above its point. */
    const tag = (fillColor: Color, lift = 6) => ({
      font: `${MAP_WEIGHT} ${px(8)}px ${MAP_FONT}`,
      style: LabelStyle.FILL_AND_OUTLINE,
      outlineWidth: px(1),
      outlineColor: HALO,
      fillColor,
      verticalOrigin: VerticalOrigin.BOTTOM,
      pixelOffset: new Cartesian2(0, -Math.round(lift * window.devicePixelRatio)),
      scale: LABEL_SCALE,
      disableDepthTestDistance: Number.POSITIVE_INFINITY,
    })

    // Labels are shown only for the selection, so without this the first selection is what makes Cesium create the
    // entities' label collection and compile its shaders, a third of a second during which the click shows nothing.
    // A label is drawn just in front of the camera, unseen (clear text), for a few frames at start-up instead; hidden
    // after, it goes back to the collection's pool, which keeps the collection and its compiled shaders.
    let warmFrames = 0
    const warmAt = new Cartesian3()
    const warmLabel = viewer.entities.add({
      position: new CallbackProperty(() => Cartesian3.add(camera.positionWC, Cartesian3.multiplyByScalar(camera.directionWC, 1000, warmAt), warmAt), false) as never,
      label: { text: '·', ...tag(Color.TRANSPARENT), outlineColor: Color.TRANSPARENT },
    })
    const removeWarm = scene.postRender.addEventListener(() => {
      if (++warmFrames < 5) return scene.requestRender()
      warmLabel.show = false
      removeWarm()
    })

    // Frames per second actually drawn, written straight to the DOM twice a second.
    let frames = 0
    let since = performance.now()
    scene.postRender.addEventListener(() => {
      frames++
      const now = performance.now()
      if (now - since < 500) return
      if (fpsRef.current) fpsRef.current.textContent = `${Math.round((frames * 1000) / (now - since))} fps`
      frames = 0
      since = now
    })

    // Render at most 60 fps, whatever the display's refresh rate, to keep the GPU cool.
    // (Cesium's targetFrameRate drops frames on 60 Hz screens: vsync jitter makes some
    // frames arrive a hair under 1/60 s.) The 1 ms slack absorbs that jitter, and
    // scheduling against `next` keeps an even 60 on 120 and 144 Hz screens too.
    const FRAME_MS = 1000 / 60
    let next = 0
    // While a zone is alerting its animation needs every frame; otherwise the globe renders on demand.
    let zonesAnimating = false
    let raf = requestAnimationFrame(function loop(t) {
      raf = requestAnimationFrame(loop)
      if (t < next - 1) return
      next = Math.max(next, t - FRAME_MS) + FRAME_MS
      if (zonesAnimating) scene.requestRender()
      // No viewer.resize() here: it reads clientWidth/clientHeight, so calling it every frame
      // forces a layout flush 60 times a second. The ResizeObserver below already catches every
      // size change, which is the only thing resize() reacts to.
      viewer.render()
    })

    // Flat dark space behind a clean horizon: no glow, no sky, no stars.
    scene.backgroundColor = Color.fromCssColorString('#050507')
    scene.globe.baseColor = Color.fromCssColorString('#2c2c2e')
    scene.globe.showGroundAtmosphere = false
    if (scene.skyAtmosphere) scene.skyAtmosphere.show = false
    if (scene.skyBox) scene.skyBox.show = false
    if (scene.sun) scene.sun.show = false // no literal sun disc; the camera-following light stands in
    if (scene.moon) scene.moon.show = false
    // Off for good: HeightmapTessellator, which builds the mesh for heightmap data like Terrarium,
    // never computes vertex normals, so enableLighting could only light the *ellipsoid* (the old
    // terminator/black-side bug). The terrain style shades each facet in its own shader instead.
    scene.globe.enableLighting = false
    scene.globe.dynamicAtmosphereLighting = false
    scene.verticalExaggeration = EXAGGERATION
    const terrain = basemap?.terrain
      ? new TerrariumTerrainProvider(basemap.terrain.tileUrl, basemap.terrain.maxZoom, basemap.terrain.credit, basemap.terrain.edgeToEdgeFrom)
      : null
    if (terrain) {
      scene.terrainProvider = terrain as unknown as TerrainProvider
      // The node has the planner's terrain again where the fallback was drawn: the globe loads its tiles again (those
      // still cached come straight back).
      terrain.onRecovered = () => {
        ;(scene.globe as unknown as { _surface: { invalidateAllTiles(): void } })._surface.invalidateAllTiles()
        scene.requestRender()
      }
    }
    /**
     * Height of the ground as drawn (exaggerated) at a point, or undefined until its tile has
     * streamed in. Everything placed on the ground goes through this, never `globe.getHeight`:
     * see TerrariumTerrainProvider.heightAt for why that one is far too slow to call in bulk.
     */
    const groundAt: GroundHeight = (lat, lon) => {
      if (!terrain) return 0
      const h = terrain.heightAt(lat, lon)
      return h === undefined ? undefined : h * EXAGGERATION
    }
    groundAtRef.current = groundAt
    const layerOverlay = new LayerOverlay(scene, groundAt, {
      css: (size) => `${MAP_WEIGHT} ${px(size)}px ${MAP_FONT}`,
      scale: LABEL_SCALE,
      halo: HALO,
      outline: px(1),
    })
    layerOverlayRef.current = layerOverlay
    weatherRef.current = new WeatherLayer(viewer, windRef.current!)
    // For the headless checks in development: the camera, to set a view.
    if (import.meta.env.DEV) Object.assign(window, { __viewer: viewer, __flyTo: (lon: number, lat: number, h: number) => viewer.camera.setView({ destination: Cartesian3.fromDegrees(lon, lat, h), orientation: { heading: 0, pitch: -Math.PI / 2, roll: 0 } }) })
    // Cesium asks the globe for heights itself too: the ground under the camera on every frame the
    // camera moves, and again whenever an entity changes. Each of those was the same multi-
    // millisecond mesh ray-cast; answering from the heightmaps gives the same height for free.
    if (terrain) {
      scene.globe.getHeight = (c: Cartographic) =>
        groundAt(CesiumMath.toDegrees(c.latitude), CesiumMath.toDegrees(c.longitude))
    }
    // It also keeps heights current as the terrain refines (the ground under the camera, above
    // all), by mesh-picking every newly loaded tile inside the render pass: the same cost again,
    // and the 20-40 ms hitches left while zooming. Nothing here is clamped to the ground by
    // Cesium, so those requests are answered from the heightmaps whenever tiles land instead.
    const heightWatchers = new Set<{ at: Cartographic; callback: (c: Cartographic) => void }>()
    if (terrain) {
      ;(scene as unknown as { updateHeight: unknown }).updateHeight = (
        at: Cartographic,
        callback: (c: Cartographic) => void,
      ) => {
        const watcher = { at: Cartographic.clone(at), callback }
        heightWatchers.add(watcher)
        return () => heightWatchers.delete(watcher)
      }
    }
    const refreshWatchers = () => {
      for (const { at, callback } of heightWatchers) {
        const h = groundAt(CesiumMath.toDegrees(at.latitude), CesiumMath.toDegrees(at.longitude))
        if (h !== undefined) callback(new Cartographic(at.longitude, at.latitude, h))
      }
    }
    scene.globe.tileLoadProgressEvent.addEventListener(refreshWatchers)
    // scene.light no longer touches the globe (lit evenly above), but it still lights the fleet's
    // 3D bodies. It follows the camera's bearing from a fixed height above the local horizon, so
    // an asset is lit from the viewer's side whatever angle you come at it from and never turns
    // into a dark silhouette.
    const SUN_ELEVATION = CesiumMath.toRadians(55)
    const SUN_UP = Math.sin(SUN_ELEVATION)
    const SUN_OUT = Math.cos(SUN_ELEVATION)
    const SHOULDER = 0.45 // how far round to the camera's left the light sits

    // Intensity above Cesium's default 1.0, and a faint warm tint: the asset bodies' material has
    // no specular term (a flat ColorMaterialProperty — see syncBodies), so the only shading they
    // get at all is this light's own diffuse falloff. Raising it is what gives their lit/shadowed
    // faces actual contrast instead of reading as a flat silhouette with a slightly darker side.
    // The terrain style's ground is shaded from the same direction (map/ground.ts), so the fleet
    // and the slopes under it are always lit alike.
    const light = new DirectionalLight({
      direction: new Cartesian3(1, 0, 0),
      color: Color.fromCssColorString('#fff2e0'),
      intensity: 1.6,
    })
    scene.light = light
    const up = new Cartesian3()
    const bearing = new Cartesian3()
    const sideways = new Cartesian3()
    const lightScratch = new Cartesian3()
    /** Component of `v` lying in the tangent plane, i.e. with its vertical part removed. */
    const flatten = (v: Cartesian3, result: Cartesian3) =>
      Cartesian3.subtract(v, Cartesian3.multiplyByScalar(up, Cartesian3.dot(v, up), lightScratch), result)

    const removePreRender = scene.preRender.addEventListener(() => {
      // Local vertical where the camera is.
      if (!Ellipsoid.WGS84.geodeticSurfaceNormal(camera.positionWC, up)) {
        Cartesian3.normalize(camera.positionWC, up)
      }
      // Bearing of the view along the ground. Looking straight down leaves nothing to project,
      // so the camera's own up vector gives the bearing instead.
      flatten(camera.directionWC, bearing)
      if (Cartesian3.magnitudeSquared(bearing) < 1e-6) flatten(camera.upWC, bearing)
      Cartesian3.normalize(bearing, bearing)
      flatten(camera.rightWC, sideways)
      Cartesian3.normalize(sideways, sideways)
      Cartesian3.add(bearing, Cartesian3.multiplyByScalar(sideways, SHOULDER, lightScratch), bearing)
      Cartesian3.normalize(bearing, bearing)

      // Travels away from the camera and downwards: the light comes from over the viewer's
      // shoulder, high up, never side-on to the ground.
      Cartesian3.multiplyByScalar(bearing, SUN_OUT, light.direction)
      Cartesian3.subtract(
        light.direction,
        Cartesian3.multiplyByScalar(up, SUN_UP, lightScratch),
        light.direction,
      )
      Cartesian3.normalize(light.direction, light.direction)

      // The ground's distance fade is in multiples of the camera's height above the ground under it.
      const ground = groundRef.current
      if (ground) {
        const at = camera.positionCartographic
        const below = groundAt(CesiumMath.toDegrees(at.latitude), CesiumMath.toDegrees(at.longitude)) ?? 0
        ground.uniforms.eyeM = Math.max(500, at.height - below)
      }
    })
    // Cesium's default. Lower looks crisper but asks for roughly twice the tiles, and the constant
    // refine-and-evict churn is what shows up as tiles popping in while the camera moves.
    scene.globe.maximumScreenSpaceError = 2
    // Tiles kept beyond the ones in view. A view at this error already holds 100-200 of them, so a
    // cache of 100 evicted tiles that were about to be needed again and re-fetched them on the way
    // back. Each holds a mesh plus its imagery (~1 MB), so this trades VRAM for far less reloading.
    scene.globe.tileCacheSize = 384
    // Load what turning the camera is about to reveal, instead of when it is already on screen.
    scene.globe.preloadSiblings = true

    // Ground picks under the cursor are skipped while the camera moves (see MOUSE_MOVE below).
    // Terrain detail no longer drops while moving: with the AO pass gone the frame doesn't need
    // it, and coarse ground sharpening after every zoom read as the landscape loading in.
    let moving = false
    camera.moveStart.addEventListener(() => (moving = true))
    camera.moveEnd.addEventListener(() => (moving = false))
    // Fog culls fully fogged terrain and relaxes the screen-space error with distance, so the
    // horizon stops loading at full detail every time the camera turns. Only that part: the haze
    // itself isn't drawn (the terrain style fades distance in its own shader, crisply).
    scene.fog.enabled = true
    scene.fog.renderable = false
    scene.fog.density = 1.5e-4
    scene.fog.screenSpaceErrorFactor = 4
    camera.setView(HOME_VIEW)
    // In development only, the viewer for headless checks to move the camera (`window.__c2Viewer`).
    if (import.meta.env.DEV) (window as unknown as { __c2Viewer?: Viewer }).__c2Viewer = viewer

    drawer.current = new ZoneDrawer(viewer, groundAt, (shape) => live.current.onDrawn(shape), setDraft)
    // The draft's corners and rubber band, over the map: drawn after each frame and on each mouse move.
    const draftOverlay = new DraftOverlay(draftRef.current!)
    const drawDraft = () => draftOverlay.draw(scene, drawer.current?.view() ?? null)

    // --- Three.js overlay -------------------------------------------------
    const overlay = new MarkerOverlay(overlayRef.current!)
    const resize = () => {
      const { clientWidth: w, clientHeight: h } = mapRef.current!
      viewer.resize()
      overlay.resize(w, h)
      draftOverlay.resize(w, h)
      scene.requestRender()
    }
    resize()
    const observer = new ResizeObserver(resize)
    observer.observe(mapRef.current!)

    // The globe is drawn with verticalExaggeration, which Cesium bakes into the terrain meshes
    // but not into entities, so every asset height needs the same scaling or it sinks into the
    // ground. (groundAt already comes back exaggerated, like the mesh.)
    const drawHeight = (metres: number) => metres * EXAGGERATION

    /** What an asset is drawn in: its disposition, or grey once its link has timed out. */
    const assetColor = (a: Asset) => (a.link === 'offline' ? OFFLINE_COLOR : DISPOSITION_COLOR[a.disposition])

    /** Exaggerated height of the terrain under an asset, or undefined if it hasn't streamed in. */
    const surfaceUnder = (a: Asset) => groundAt(a.lat, a.lon)

    // Where each asset is drawn, resolved once per update rather than per frame: the fleet only
    // moves as often as the simulation ticks.
    // Ground vehicles ride the surface — their own altitude would bury them as they drive, since
    // the terrain here climbs from 3000 m to nearly 4000 m within a kilometre.
    const heights = new Map<string, number>()
    // Exaggerated terrain height under each asset, from the same sample that resolves its draw
    // height — the altitude poles need it too.
    const grounds = new Map<string, number>()
    // What each asset last had drawn. Anything whose position, heading, status and height are all
    // unchanged needs no entity writes at all: re-assigning a polyline's positions or a cylinder's
    // material makes Cesium rebuild that primitive's buffers, so a stationary asset was paying for
    // a full geometry upload every tick for no visible difference.
    const drawn = new Map<string, string>()
    let dirty = new Set<string>()
    const resolveHeights = () => {
      dirty = new Set()
      for (const a of live.current.assets) {
        const surface = surfaceUnder(a)
        const height = (a.kind === 'ground' ? surface : undefined) ?? drawHeight(a.alt)
        heights.set(a.id, height)
        grounds.set(a.id, surface ?? height)
        // Terrain that has not streamed in yet reports no height, so this signature changes once
        // it arrives and the asset corrects itself on the next tick.
        const signature = `${a.lon} ${a.lat} ${height} ${a.heading} ${assetColor(a)} ${surface}`
        if (drawn.get(a.id) === signature) continue
        drawn.set(a.id, signature)
        dirty.add(a.id)
      }
      // Tracks need only a height to project from: they are screen-space symbols, with no 3D
      // entities to keep in sync. Ground contacts sit on the terrain, airborne ones at their own
      // altitude.
      trackHeights.clear()
      for (const t of live.current.tracks) {
        const ground = isAirborne(t.platform) ? undefined : groundAt(t.lat, t.lon)
        trackHeights.set(t.id, ground ?? drawHeight(t.alt))
      }
    }
    const heightOf = (a: Asset) => heights.get(a.id) ?? drawHeight(a.alt)
    const trackHeights = new Map<string, number>()

    const scratch = new Cartesian3()
    const winScratch = new Cartesian2()
    const boundsScratch = new BoundingSphere()
    const occluder = new EllipsoidalOccluder(Ellipsoid.WGS84, Cartesian3.ZERO)
    let projected: { id: string; x: number; y: number }[] = []
    /**
     * A track's error ellipse as screen points, each corner projected from the ground so it lies right at any
     * pitch and heading. The selected track's only: a loop round every track turned the map into a tangle.
     */
    const ellipseOnScreen = (t: Track, selected: boolean): Float32Array | null => {
      const e = selected ? uncertaintyAt(t, live.current.time) : null
      return e ? onScreen(t.lat, t.lon, trackHeights.get(t.id) ?? drawHeight(t.alt), outlineOf(e)) : null
    }
    /** Points metres north and east of a place, at a height, as window pixels; null if any is off the view. */
    const onScreen = (lat: number, lon: number, height: number, points: { north: number; east: number }[]): Float32Array | null => {
      const cosLat = Math.cos((lat * Math.PI) / 180)
      const out = new Float32Array(points.length * 2)
      for (let i = 0; i < points.length; i++) {
        const p = points[i]
        const at = Cartesian3.fromDegrees(lon + p.east / (M_PER_DEG * cosLat), lat + p.north / M_PER_DEG, height, Ellipsoid.WGS84, scratch)
        const w = SceneTransforms.worldToWindowCoordinates(scene, at, winScratch)
        if (!w) return null
        out[i * 2] = w.x
        out[i * 2 + 1] = w.y
      }
      return out
    }
    const circle = (m: number) => outlineOf({ probability: 1, semiMajorM: m, semiMinorM: m, orientationDeg: 0 }, 96)
    /** The highest point of a ring on screen, where its label sits, and how tall the ring is there. */
    const topOf = (pts: Float32Array) => {
      let best = 0
      let low = -Infinity
      for (let i = 0; i < pts.length / 2; i++) {
        if (pts[i * 2 + 1] < pts[best * 2 + 1]) best = i
        low = Math.max(low, pts[i * 2 + 1])
      }
      return { x: pts[best * 2], y: pts[best * 2 + 1], tall: low - pts[best * 2 + 1] }
    }
    /**
     * The rings an operator decides with: for the selected asset, how far its weapon reaches and where it can go
     * and still get home (an ellipse with the asset and home as its foci); for every track an operator has given
     * a threat range, that range, widened as its position grows uncertain.
     */
    const ringsNow = (): { rings: ProjectedRing[]; labels: { text: string; x: number; y: number }[]; tags: Tag[] } => {
      const { assets, tracks, selectedId, time } = live.current
      const rings: ProjectedRing[] = []
      const labels: { text: string; x: number; y: number }[] = []
      // The selected signal's or point's brackets and name, as an asset's or track's are.
      const tags: Tag[] = []
      const add = (key: string, pts: Float32Array | null, color: number, opacity: number, dashed: boolean, label?: string, open?: boolean) => {
        if (!pts) return
        rings.push({ key, points: pts, color, opacity, dashed, open })
        // A ring too small to read round has no room for a name either.
        const top = topOf(pts)
        if (label && top.tall >= 30) labels.push({ text: label, x: top.x, y: top.y })
      }
      const a = assets.find((x) => x.id === selectedId)
      if (a && !a.source) {
        const height = grounds.get(a.id) ?? heightOf(a)
        // Last known for one we aren't hearing: drawn fainter, like its other figures.
        const dim = time - a.lastHeard >= QUIET_S ? 0.5 : 1
        const weapon = (a.munitions ?? []).filter((m) => canFire(m) && !m.oneWay && m.rangeM > 0).sort((x, y) => y.rangeM - x.rangeM)[0]
        if (weapon) add(`weapon:${a.id}`, onScreen(a.lat, a.lon, height, circle(weapon.rangeM)), assetColor(a), 0.5 * dim, false, `${weapon.name} ${distanceText(weapon.rangeM)}`)
        // The reach rings (reach & return, one way) are not drawn on the map: the panel gives the figures.
        const reach = reachOf(a)
        if (reach) {
          add(`home:${a.id}`, onScreen(reach.home.lat, reach.home.lon, groundAt(reach.home.lat, reach.home.lon) ?? height, circle(60)), assetColor(a), 0.35 * dim, false)
        }
      }
      // A point: a small hollow diamond and a click target like a track's; its ellipse only when selected.
      for (const p of live.current.points) {
        if (p.state === 'dismissed') continue
        const selected = p.id === selectedId
        const height = groundAt(p.lat, p.lon) ?? 0
        const centre = onScreen(p.lat, p.lon, height, [{ north: 0, east: 0 }])
        if (!centre) continue
        const [x, y] = [centre[0], centre[1]]
        const r = selected ? 8 : 6
        const opacity = p.state === 'tracked' ? 0.4 : selected ? 1 : 0.85
        add(`poi:${p.id}`, new Float32Array([x, y - r, x + r, y, x, y + r, x - r, y]), DISPOSITION_COLOR.unknown, opacity, false)
        if (selected && p.uncertainty) add(`poierr:${p.id}`, onScreen(p.lat, p.lon, height, outlineOf(p.uncertainty)), DISPOSITION_COLOR.unknown, 0.6 * opacity, false)
        if (selected) tags.push({ key: p.id, x, y, label: p.name, color: DISPOSITION_COLOR.unknown })
        projected.push({ id: p.id, x, y })
      }
      // The point whose sounding is shown: a small ring with a dot, in the text's colour, as a fix is drawn.
      const sounding = soundingAt(selectedId)
      if (sounding) {
        const centre = onScreen(sounding.lat, sounding.lon, groundAt(sounding.lat, sounding.lon) ?? 0, [{ north: 0, east: 0 }])
        if (centre) {
          const [x, y] = [centre[0], centre[1]]
          const around = (r: number) => {
            const pts = new Float32Array(48)
            for (let i = 0; i < 24; i++) {
              pts[i * 2] = x + r * Math.cos((i / 24) * 2 * Math.PI)
              pts[i * 2 + 1] = y + r * Math.sin((i / 24) * 2 * Math.PI)
            }
            return pts
          }
          add('sounding', around(6), COLORS.text, 0.9, false)
          add('soundingdot', around(1.5), COLORS.text, 0.9, false)
        }
      }
      // A located signal: a small ring with a dot at its fix and a click target like a track's; its ellipse only
      // when selected.
      for (const s of live.current.signals) {
        if (!s.fixed || s.lat === undefined || s.lon === undefined) continue
        const selected = s.id === selectedId
        const height = groundAt(s.lat, s.lon) ?? 0
        const centre = onScreen(s.lat, s.lon, height, [{ north: 0, east: 0 }])
        if (!centre) continue
        const [x, y] = [centre[0], centre[1]]
        const around = (r: number) => {
          const pts = new Float32Array(48)
          for (let i = 0; i < 24; i++) {
            pts[i * 2] = x + r * Math.cos((i / 24) * 2 * Math.PI)
            pts[i * 2 + 1] = y + r * Math.sin((i / 24) * 2 * Math.PI)
          }
          return pts
        }
        const faded = isSignalStale(s, time) ? 0.5 : 1
        add(`fix:${s.id}`, around(7), DISPOSITION_COLOR.unknown, (selected ? 1 : 0.8) * faded, false)
        add(`fixdot:${s.id}`, around(1.5), DISPOSITION_COLOR.unknown, (selected ? 1 : 0.8) * faded, false)
        if (selected && s.uncertainty) add(`fixerr:${s.id}`, onScreen(s.lat, s.lon, height, outlineOf(s.uncertainty)), DISPOSITION_COLOR.unknown, 0.6 * faded, false)
        if (selected) tags.push({ key: s.id, x, y, label: s.name, color: DISPOSITION_COLOR.unknown })
        projected.push({ id: s.id, x, y })
      }
      // Lines of bearing: the selected signal's only, the newest from each asset that hears it, from where the asset
      // was, while they are all there is to say where it is. Once located the ellipse says it better, so only the
      // one pointed at in the panel is drawn, stopping just past the fix; the ±σ is in the panel. Every signal's
      // lines at once, or every recent one, each tens of kilometres long, were a web.
      const heard = live.current.signals.find((s) => s.id === selectedId)
      if (heard) {
        const s = heard
        const fixed = s.fixed && s.lat !== undefined && s.lon !== undefined
        const newest = s.lines.filter((l, i) => !s.lines.slice(i + 1).some((m) => m.assetId === l.assetId) && (!fixed || l.assetId === live.current.shownBearing))
        const faded = isSignalStale(s, time) ? 0.5 : 1
        for (const l of newest) {
          const past = fixed ? metresBetween(l.origin.lat, l.origin.lon, s.lat!, s.lon!) + 2 * (s.uncertainty?.semiMajorM ?? 0) : Infinity
          const end = advance(l.origin.lat, l.origin.lon, l.bearingDeg, Math.min(l.maxRangeM, past))
          const ray = { north: (end.lat - l.origin.lat) * M_PER_DEG, east: (end.lon - l.origin.lon) * M_PER_DEG * Math.cos((l.origin.lat * Math.PI) / 180) }
          const height = groundAt(l.origin.lat, l.origin.lon) ?? 0
          add(`bearing:${s.id}:${l.assetId}`, onScreen(l.origin.lat, l.origin.lon, height, [{ north: 0, east: 0 }, ray]), DISPOSITION_COLOR.unknown, 0.7 * faded, false)
        }
      }
      for (const t of tracks) {
        if (!t.threat || !t.threatRangeM) continue
        const e = uncertaintyAt(t, time)
        const grown = e && t.uncertainty ? e.semiMajorM - t.uncertainty.semiMajorM : 0
        const selected = t.id === selectedId
        const height = trackHeights.get(t.id) ?? drawHeight(t.alt)
        add(`threat:${t.id}`, onScreen(t.lat, t.lon, height, circle(t.threatRangeM + grown)), DISPOSITION_COLOR[t.disposition], selected ? 0.85 : 0.45, false, selected ? `Threat ${distanceText(t.threatRangeM)}` : undefined)
        // Its viewshed at the asset's planned height, the selected threat's only: a quiet line where what it sees
        // meets what the ground hides, drawn at that height (its slice through the volume it sees).
        const shed = live.current.viewshed
        if (selected && shed?.trackId === t.id) {
          const cosLat = Math.cos((t.lat * Math.PI) / 180)
          shed.lines.forEach((line, i) => {
            const offsets = line.map((p) => ({ north: (p.lat - t.lat) * M_PER_DEG, east: (p.lon - t.lon) * M_PER_DEG * cosLat }))
            const closed = line.length > 2 && line[0].lat === line[line.length - 1].lat && line[0].lon === line[line.length - 1].lon
            add(`shed:${t.id}:${i}`, onScreen(t.lat, t.lon, drawHeight(shed.altM), closed ? offsets.slice(0, -1) : offsets), DISPOSITION_COLOR[t.disposition], 0.4, false, undefined, !closed)
          })
        }
      }
      return { rings, labels, tags }
    }
    /** Puts the rings' labels on the map: a few at most, so plain spans are cheaper than anything clever. */
    const placeRingLabels = (labels: { text: string; x: number; y: number }[]) => {
      const box = ringLabelsRef.current
      if (!box) return
      while (box.children.length > labels.length) box.lastChild?.remove()
      while (box.children.length < labels.length) box.appendChild(document.createElement('span'))
      labels.forEach((l, i) => {
        const el = box.children[i] as HTMLSpanElement
        if (el.textContent !== l.text) el.textContent = l.text
        el.style.transform = `translate(${Math.round(l.x)}px, ${Math.round(l.y)}px) translate(-50%, -120%)`
      })
    }
    const draw = () => {
      const { assets, selectedId, selectedGroup } = live.current
      occluder.cameraPosition = camera.positionWC
      const items: ProjectedMarker[] = []
      projected = []
      // The ground plane seen from this pitch: a circle on it shows as an ellipse this much
      // shorter than it is wide.
      const squash = Math.max(0.15, Math.abs(Math.sin(camera.pitch)))
      for (const a of assets) {
        const pos = Cartesian3.fromDegrees(a.lon, a.lat, heightOf(a), Ellipsoid.WGS84, scratch)
        if (!occluder.isPointVisible(pos)) continue
        const win = SceneTransforms.worldToWindowCoordinates(scene, pos, winScratch)
        if (!win) continue
        const x = win.x
        const y = win.y
        // The field of view is ground the sensor covers, so it's drawn on the ground: under an
        // aircraft rather than at its altitude, where it would float off its footprint.
        const sensor = sensorOf(a)
        const groundPos = Cartesian3.fromDegrees(a.lon, a.lat, grounds.get(a.id) ?? heightOf(a), Ellipsoid.WGS84, scratch)
        const groundWin = SceneTransforms.worldToWindowCoordinates(scene, groundPos, winScratch)
        boundsScratch.center = groundPos
        boundsScratch.radius = 0
        const metersPerPixel = camera.getPixelSize(
          boundsScratch,
          scene.drawingBufferWidth,
          scene.drawingBufferHeight,
        )
        // A sensor we've stopped hearing from covers nothing we can see, from the first quiet
        // tick: the tracks it held start ageing at once, and the shape goes with them.
        const quiet = live.current.time - a.lastHeard >= QUIET_S
        items.push({
          id: a.id,
          x,
          y,
          // Relative to the screen, not to north: the cone points where the asset is facing
          // however the camera is turned.
          heading: a.heading - CesiumMath.toDegrees(camera.heading),
          color: assetColor(a),
          selected: a.id === selectedId || !!selectedGroup?.includes(a.id),
          fovX: groundWin?.x ?? x,
          fovY: groundWin?.y ?? y,
          rangePx: metersPerPixel > 0 && !quiet && !a.source ? sensor.rangeM / metersPerPixel : 0,
          // A team's members are all bracketed; only the one selected by itself is named. A starred one, or one in
          // an emergency, keeps its name whatever is selected (IDENTITY_PLAN step 4).
          label: a.id === selectedId || a.flags?.starred || emergencyOf(a) ? a.callsign : null,
          halfAngleDeg: sensor.halfAngleDeg,
          dim: sensor.state === 'degraded',
          squash,
          // Its NATO symbol, when the operator has chosen them (IDENTITY_PLAN step 5).
          sidc: displayRef.current.symbols === 'nato' ? assetSidc(a) : null,
        })
        projected.push({ id: a.id, x, y })
      }
      const trackItems: ProjectedTrack[] = []
      for (const t of live.current.tracks) {
        const pos = Cartesian3.fromDegrees(t.lon, t.lat, trackHeights.get(t.id) ?? drawHeight(t.alt), Ellipsoid.WGS84, scratch)
        if (!occluder.isPointVisible(pos)) continue
        const win = SceneTransforms.worldToWindowCoordinates(scene, pos, winScratch)
        if (!win) continue
        const [x, y] = [win.x, win.y]
        const selected = t.id === selectedId
        trackItems.push({
          id: t.id,
          x,
          y,
          // Relative to the screen, as an asset's is, so the tick points the right way however the camera is turned.
          heading: t.heading - CesiumMath.toDegrees(camera.heading),
          moving: t.speed > 0,
          disposition: t.disposition,
          stale: isStale(t, live.current.time),
          age: live.current.time - t.lastSeen,
          selected,
          threat: t.threat,
          highValue: t.highValue,
          ellipse: ellipseOnScreen(t, selected),
          label: selected || t.flags?.starred || emergencyOf(t) ? t.name : null,
          sidc: displayRef.current.symbols === 'nato' ? trackSidc(t) : null,
        })
        projected.push({ id: t.id, x, y })
      }
      const { rings, labels, tags } = ringsNow()
      overlay.updateRings(rings)
      overlay.updateTags(tags)
      placeRingLabels(labels)
      overlay.update(items)
      overlay.updateTracks(trackItems)
      overlay.render()
    }
    drawOverlay.current = draw

    // --- Tasks --------------------------------------------------------------
    // Each live order draws as a stake standing on the objective, labelled with the task and the
    // stage of its acknowledgement handshake, and a dashed leg from the assignee to it. Together
    // they answer the question the task list can't: where, on this ground, is it being sent.
    const OBJECTIVE_COLOR = Color.fromCssColorString(OBJECTIVE_CSS)
    /** A route's stretch inside a threat's reach (ROUTE_PLANNING_PLAN step 4.3). */
    const EXPOSED_COLOR = Color.fromCssColorString(ALERT_COLOR.warning)
    const STAKE_M = 400 // true metres of stake above the objective, enough to clear local relief
    // The most a drawn leg goes between points on its geodesic: its chord sags 8 m under it.
    const LEG_STEP_M = 20_000
    const taskEntities = new Map<
      string,
      {
        assetId: string
        stake: Entity
        label: Entity
        leg: Entity | null
        parts?: Entity[]
        signature: string
        epoch?: number
        // A moving order's lines read their points through these, so a tick changes the points, not the
        // geometry: a constant polyline whose positions are rewritten is rebuilt asynchronously and blinks out
        // for a frame or two each time.
        follow?: { stake: Cartesian3[]; leg: Cartesian3[]; parts: Cartesian3[][] }
        partStates?: string
        lit?: boolean
      }
    >()
    // Bumped whenever the globe finishes loading tiles, i.e. whenever heights may have changed.
    // A static shape on the terrain (an orbit ring) is rebuilt only then, not on every tick.
    let terrainEpoch = 0
    // The selected order's turn and level points: small lit rings, each a hover target saying why it is there.
    // Whole pixels only, so the ring falls on one pixel instead of smearing over two: a 3 px dark centre in a 1 px
    // ring, 5 px across.
    const routeMarks = new Map<string, { entity: Entity; at: Cartesian3 }[]>()
    const setRoutePoints = (taskId: string, points: { id: string; at: Cartesian3 }[]) => {
      // A point keeps its entity while its id and place hold: the route is re-sent as the aircraft moves, and a
      // point rebuilt each time would blink out for a frame.
      const kept = new Map((routeMarks.get(taskId) ?? []).map((m) => [m.entity.id, m]))
      const marks = points.map((p) => {
        const old = kept.get(p.id)
        if (old && Cartesian3.equals(old.at, p.at)) {
          kept.delete(p.id)
          return old
        }
        if (old) {
          viewer.entities.remove(old.entity)
          kept.delete(p.id)
        }
        const entity = viewer.entities.add({
          id: p.id,
          position: p.at,
          // Hidden until thinned below, so a point that would be thinned out is never drawn for a frame.
          show: false,
          point: { pixelSize: 3, color: Color.fromCssColorString('#19191b'), outlineColor: OBJECTIVE_COLOR, outlineWidth: 1, disableDepthTestDistance: Number.POSITIVE_INFINITY },
        })
        return { entity, at: p.at }
      })
      for (const m of kept.values()) viewer.entities.remove(m.entity)
      if (marks.length) routeMarks.set(taskId, marks)
      else routeMarks.delete(taskId)
      routeTargets.current = routeTargets.current.filter((t) => !t.id.startsWith(`routept:${taskId}:`))
      routeTargets.current.push(...points)
      thinRoutePoints()
    }
    // A descent's level points can fall a pixel apart on screen and pile into a blob: a point within
    // ROUTE_POINT_GAP px of the last one shown is hidden, until the camera spreads them out. Each stays a hover
    // target. Counted from the route's far end, which stays put: counted from the near end, every point the
    // aircraft passed would shift which of the rest are shown, and close points (curves) would flicker.
    const ROUTE_POINT_GAP = 9
    const routeWindow = new Cartesian2()
    const thinRoutePoints = () => {
      let changed = false
      for (const marks of routeMarks.values()) {
        let lastX = Number.NaN
        let lastY = Number.NaN
        for (let i = marks.length - 1; i >= 0; i--) {
          const { entity, at } = marks[i]
          const w = SceneTransforms.worldToWindowCoordinates(scene, at, routeWindow)
          // A shown point holds on until 3 px closer, so a zoom resting on the gap does not toggle it.
          const show = !!w && !(Math.hypot(w.x - lastX, w.y - lastY) < (entity.show ? ROUTE_POINT_GAP - 3 : ROUTE_POINT_GAP))
          if (show) {
            lastX = w.x
            lastY = w.y
          }
          if (entity.show !== show) {
            entity.show = show
            changed = true
          }
        }
      }
      if (changed) scene.requestRender()
    }
    const removeRouteDeclutter = scene.preRender.addEventListener(thinRoutePoints)
    /** Returns whether anything was actually drawn differently, so an idle fleet costs no frame. */
    const syncTasks = () => {
      const seen = new Set<string>()
      let changed = false
      for (const task of live.current.tasks) {
        if (!isActive(task)) continue
        const asset = live.current.assets.find((a) => a.id === task.assetId)
        if (asset && task.spec.type === 'search' && task.route?.length) {
          // The legs still to fly, faintly, on the terrain under them: from the asset along the
          // pattern's remaining legs, sampled every ~200 m so the line follows the relief.
          seen.add(task.id)
          const index = task.routeIndex ?? 0
          const legs = task.route.slice(index)
          if (!legs.length) continue
          const path = [{ lat: asset.lat, lon: asset.lon }]
          // ~200 m apart, but never more than a couple of hundred samples for a whole pattern.
          let lengthM = 0
          for (let k = 0, prev = path[0]; k < legs.length; prev = legs[k++]) {
            lengthM += metresBetween(prev.lat, prev.lon, legs[k].lat, legs[k].lon)
          }
          const spacingM = Math.max(200, lengthM / 200)
          for (const next of legs) {
            const prev = path[path.length - 1]
            const steps = Math.max(1, Math.ceil(metresBetween(prev.lat, prev.lon, next.lat, next.lon) / spacingM))
            for (let k = 1; k <= steps; k++) {
              path.push({ lat: prev.lat + ((next.lat - prev.lat) * k) / steps, lon: prev.lon + ((next.lon - prev.lon) * k) / steps })
            }
          }
          const fallback = grounds.get(asset.id) ?? drawHeight(asset.alt)
          const line = path.map((p) => Cartesian3.fromDegrees(p.lon, p.lat, (groundAt(p.lat, p.lon) ?? fallback) + drawHeight(8)))
          const text = `Search ${Math.round((task.progress ?? 0) * 100)}% · ${statusLabel(task)}`
          const signature = `${asset.lon} ${asset.lat} ${task.status} ${index} ${text}`
          const existing = taskEntities.get(task.id)
          if (existing?.signature === signature) continue
          changed = true
          const labelAt = line[Math.min(line.length - 1, 1)]
          if (!existing) {
            const stake = viewer.entities.add({
              id: `objective-${task.id}`,
              polyline: {
                positions: line,
                width: 1.5,
                arcType: ArcType.NONE,
                material: new PolylineDashMaterialProperty({ color: OBJECTIVE_COLOR.withAlpha(0.55), dashLength: 10 }),
              },
            })
            const label = viewer.entities.add({
              id: `objective-label-${task.id}`,
              position: labelAt,
              label: {
                text,
                ...tag(LABEL_TEXT),
              },
            })
            taskEntities.set(task.id, { assetId: task.assetId, stake, label, leg: null, signature })
            continue
          }
          if (existing.stake.polyline) existing.stake.polyline.positions = line as never
          existing.label.position = labelAt as never
          if (existing.label.label) existing.label.label.text = text as never
          existing.signature = signature
          continue
        }
        if (asset && task.spec.type === 'orbit') {
          // An orbit is a ring on the terrain with its label on the far side, not a stake and leg.
          const { center, radiusM } = task.spec
          seen.add(task.id)
          const existing = taskEntities.get(task.id)
          // A ring is fixed: nothing to re-sample until the terrain has changed or the status has.
          if (existing?.epoch === terrainEpoch && existing.signature.startsWith(`${task.status} `)) continue
          const ringPoints = Array.from({ length: 72 }, (_, i) => advance(center.lat, center.lon, i * 5, radiusM))
          ringPoints.push(ringPoints[0])
          const heights = ringPoints.map((p) => groundAt(p.lat, p.lon))
          const signature = `${task.status} ${heights.join(',')}`
          if (existing?.signature === signature) {
            existing.epoch = terrainEpoch
            continue
          }
          changed = true
          const fallback = grounds.get(asset.id) ?? drawHeight(asset.alt)
          const ring = ringPoints.map((p, i) => Cartesian3.fromDegrees(p.lon, p.lat, (heights[i] ?? fallback) + drawHeight(8)))
          const text = `Orbit · ${statusLabel(task)}`
          if (!existing) {
            const stake = viewer.entities.add({
              id: `objective-${task.id}`,
              polyline: {
                positions: ring,
                width: 2,
                arcType: ArcType.NONE,
                material: new ColorMaterialProperty(OBJECTIVE_COLOR),
              },
            })
            const label = viewer.entities.add({
              id: `objective-label-${task.id}`,
              position: ring[0],
              label: {
                text,
                ...tag(LABEL_TEXT),
              },
            })
            taskEntities.set(task.id, { assetId: task.assetId, stake, label, leg: null, signature, epoch: terrainEpoch })
            continue
          }
          if (existing.stake.polyline) existing.stake.polyline.positions = ring as never
          existing.label.position = ring[0] as never
          if (existing.label.label) existing.label.label.text = text as never
          existing.signature = signature
          existing.epoch = terrainEpoch
          continue
        }
        // An order with nowhere to go (Hold) has nothing to stake out.
        const to = destination(task.spec, live.current.tracks)
        if (!asset || !to) continue
        seen.add(task.id)
        const objectiveGround = groundAt(to.lat, to.lon)
        // An aircraft's route from its node (ROUTE_PLANNING_PLAN step 4.2): the leg follows what is left of it, at
        // its heights. Selected (the asset or the order), it is lit, solid, with its turn and level points marked.
        const flight = asset.kind === 'air' && task.flight && task.flight.points.length >= 2 ? task.flight.points : null
        const ahead = flight ? flight.slice(Math.max(1, task.flightIndex ?? 1)) : []
        const lit = !!flight && (live.current.selectedId === asset.id || live.current.selectedId === task.id)
        // Signed so an unchanged task costs nothing: writing positions back rebuilds the
        // polyline's buffers, and the objective itself never moves once placed.
        const signature = `${asset.lon} ${asset.lat} ${heightOf(asset)} ${task.status} ${objectiveGround} ${to.lat} ${to.lon} ${ahead.length} ${task.flight?.plannedAt ?? 0} ${lit}`
        const existing = taskEntities.get(task.id)
        if (existing?.signature === signature) continue
        changed = true

        const base = objectiveGround ?? grounds.get(asset.id) ?? drawHeight(asset.alt)
        const foot = Cartesian3.fromDegrees(to.lon, to.lat, base)
        // A planned route arrives at its height: the stake reaches up to meet it.
        const arrival = ahead.length ? drawHeight(ahead[ahead.length - 1].altM) : 0
        const headM = Math.max(base + drawHeight(STAKE_M), arrival)
        const head = Cartesian3.fromDegrees(to.lon, to.lat, headM)
        const text = `${TASK_DEFS[task.spec.type].label} · ${statusLabel(task)}`
        // Each leg along its geodesic, its height eased from one end to the other: a straight chord between far
        // points runs under the globe.
        const ends = [{ lat: asset.lat, lon: asset.lon, h: heightOf(asset) }, ...(flight ? ahead.map((p) => ({ lat: p.lat, lon: p.lon, h: drawHeight(p.altM) })) : [{ lat: to.lat, lon: to.lon, h: headM }])]
        const legs = ends.slice(1).map((b, i) => {
          const a = ends[i]
          return alongGeodesic(a, b, LEG_STEP_M).map((q) => Cartesian3.fromDegrees(q.lon, q.lat, a.h + (b.h - a.h) * q.f))
        })
        const from = Cartesian3.fromDegrees(asset.lon, asset.lat, heightOf(asset))
        const path = [from, ...legs.flat()]
        const legMaterial = lit
          ? new ColorMaterialProperty(OBJECTIVE_COLOR)
          : new PolylineDashMaterialProperty({
              color: OBJECTIVE_COLOR.withAlpha(0.8),
              dashLength: 10,
            })
        setRoutePoints(task.id, lit ? ahead.slice(0, -1).map((p, i) => ({ id: `routept:${task.id}:${Math.max(1, task.flightIndex ?? 1) + i}`, at: Cartesian3.fromDegrees(p.lon, p.lat, drawHeight(p.altM)) })) : [])
        // Inside a threat's reach the route is drawn in the warning colour, seen outside it dimmed (step 4.3): each
        // stretch takes the state of the point it starts from. A route clear of both stays one line.
        const states = flight ? [flight[Math.max(1, task.flightIndex ?? 1) - 1], ...ahead.slice(0, -1)].map((p) => (p.exposed ? 'exposed' : p.visible ? 'visible' : 'clear')) : []
        const runs: { state: string; positions: Cartesian3[] }[] = []
        if (states.some((st) => st !== 'clear')) {
          states.forEach((st, i) => {
            const last = runs[runs.length - 1]
            if (last?.state === st) last.positions.push(...legs[i])
            else runs.push({ state: st, positions: [i === 0 ? from : legs[i - 1][legs[i - 1].length - 1], ...legs[i]] })
          })
        }
        const runMaterial = (state: string) => {
          if (state === 'clear') return legMaterial
          const c = state === 'exposed' ? EXPOSED_COLOR : OBJECTIVE_COLOR.withAlpha(0.4)
          return lit ? new ColorMaterialProperty(c) : new PolylineDashMaterialProperty({ color: state === 'exposed' ? c.withAlpha(0.8) : c, dashLength: 10 })
        }
        const follow = existing?.follow ?? { stake: [foot, head], leg: path, parts: [] }
        follow.stake = [foot, head]
        follow.leg = path
        // The same runs in the same states only move: their points change in place. Anything else rebuilds them,
        // the old going first so the new take their ids.
        const partStates = `${lit} ${runs.map((r) => r.state).join(',')}`
        let parts = existing?.parts ?? []
        if (existing?.partStates === partStates) {
          follow.parts = runs.map((r) => r.positions)
        } else {
          for (const e of parts) viewer.entities.remove(e)
          follow.parts = runs.map((r) => r.positions)
          parts = runs.map((r, i) =>
            viewer.entities.add({
              id: `objective-leg-${task.id}-${i}`,
              polyline: { positions: new CallbackProperty(() => follow.parts[i] ?? [], false), width: 1, material: runMaterial(r.state), arcType: ArcType.NONE },
            }),
          )
        }

        if (!existing) {
          const stake = viewer.entities.add({
            id: `objective-${task.id}`,
            polyline: {
              positions: new CallbackProperty(() => follow.stake, false),
              width: 2,
              material: new ColorMaterialProperty(OBJECTIVE_COLOR),
            },
          })
          const label = viewer.entities.add({
            id: `objective-label-${task.id}`,
            position: head,
            label: {
              text,
              ...tag(LABEL_TEXT),
            },
          })
          // Dashed, so the leg reads as intent rather than as a path already flown.
          const leg = viewer.entities.add({
            id: `objective-leg-${task.id}`,
            show: parts.length === 0,
            polyline: {
              positions: new CallbackProperty(() => follow.leg, false),
              // Whole pixels: a 1.5 px line smears over two.
              width: 1,
              material: legMaterial,
              arcType: ArcType.NONE,
            },
          })
          taskEntities.set(task.id, { assetId: task.assetId, stake, label, leg, parts, signature, follow, partStates, lit })
          continue
        }
        if (existing.leg) {
          // A new material is a new batch, so it is set only when the look actually changes.
          if (existing.lit !== lit && existing.leg.polyline) existing.leg.polyline.material = legMaterial
          if (existing.leg.show !== (parts.length === 0)) existing.leg.show = parts.length === 0
        }
        existing.parts = parts
        existing.partStates = partStates
        existing.lit = lit
        existing.label.position = head as never
        if (existing.label.label) existing.label.label.text = text as never
        existing.signature = signature
      }
      for (const [id, e] of taskEntities) {
        if (seen.has(id)) continue
        setRoutePoints(id, [])
        viewer.entities.remove(e.stake)
        viewer.entities.remove(e.label)
        if (e.leg) viewer.entities.remove(e.leg)
        for (const p of e.parts ?? []) viewer.entities.remove(p)
        taskEntities.delete(id)
        changed = true
      }
      return changed
    }

    // --- Zones ---------------------------------------------------------------
    // A zone's colour says what it is (ZONE_KIND_COLOR): keep-in green, keep-out red, watch yellow, loiter violet,
    // each a plain solid line. An alerting zone animates in its alert's colour (see syncZones).
    //
    // The outline is an ordinary polyline sampled every ~40 m and lifted just off the terrain, with
    // depth testing off like the task legs, so it reads through ridges rather than
    // vanishing behind them. Cesium's ground-clamped polylines were the obvious tool but never drew
    // here (with this terrain provider and vertical exaggeration they came up empty), and sampling
    // the terrain is something this file already does for every asset. The fill is a ground-clamped
    // polygon, which does work, but only once Cesium's terrain-height table has loaded: entities
    // added before then were never picked up again.
    const ZONE_LIFT_M = 8 // true metres above the sampled ground, clear of z-fighting with it
    // A zone is its coloured area alone, no outline. Keep-in is the lightest: it's usually the whole area of
    // operations, and a strong tint there would wash over everything that matters.
    const zoneStyle: Record<ZoneKind, { line: Color; fill: number }> = {
      keepIn: { line: Color.fromCssColorString(ZONE_KIND_COLOR.keepIn), fill: 0.03 },
      keepOut: { line: Color.fromCssColorString(ZONE_KIND_COLOR.keepOut), fill: 0.07 },
      watch: { line: Color.fromCssColorString(ZONE_KIND_COLOR.watch), fill: 0.05 },
      loiter: { line: Color.fromCssColorString(ZONE_KIND_COLOR.loiter), fill: 0.06 },
    }
    /** Seconds for the animation, kept small so the sine stays precise. */
    const animationTime = () => (performance.now() / 1000) % 3600
    /** The breath of an alerting zone's area and walls: 0 to 1 and back, about every 2.5 s. */
    const breath = () => 0.5 + 0.5 * Math.sin(animationTime() * 2.5)
    /** A colour that breathes from `base` towards `alert`, its alpha from `alpha` up to `peak`. */
    const breathing = (base: Color, alert: Color, alpha: number, peak: number) => {
      const out = new Color()
      return new CallbackProperty(() => {
        const b = breath()
        Color.lerp(base, alert, 0.35 + 0.5 * b, out)
        out.alpha = alpha + (peak - alpha) * b
        return out
      }, false)
    }
    let groundReady = false
    // Terrain refines as it streams (and again after every zoom), so an outline sampled early can
    // sit at a coarse tile's height. Re-sample only when the globe reports it has finished loading
    // tiles, and update the line in place if the ground under it actually moved.
    const ZONE_REBUILD_M = 5
    // A zone's outline is thinned to about this many samples, however large the zone is.
    const ZONE_MAX_POINTS = 300
    let terrainDirty = true
    const onTiles = (pending: number) => {
      if (pending !== 0) return
      terrainDirty = true
      terrainEpoch++
      syncGroundDetail()
      scene.requestRender()
    }
    scene.globe.tileLoadProgressEvent.addEventListener(onTiles)
    const zoneEntities = new Map<
      string,
      {
        fill: Entity | null
        line: Entity
        label: Entity
        /** Its volume, for a zone with a ceiling: its walls. */
        volume: Entity[]
        volumeStyle?: { line: Color; alpha: number; alert: Color | null }
        zone: Zone
        points: LatLon[]
        heights: number[]
        filled: boolean
        level: AlertLevel | null
        selected: boolean
        dim: boolean
      }
    >()
    /**
     * Returns whether anything was drawn differently. Zones are immutable, so a changed zone is a
     * new object; an unchanged one is only touched when the terrain under it has refined, or once
     * when fills become possible.
     */
    const VOLUME_MAX_POINTS = 120
    /** A closed ring through `corners` with a point every `stepM` between them, thinned to at most `max`. */
    const densify = (corners: LatLon[], stepM: number, max: number): LatLon[] => {
      const out: LatLon[] = []
      const ring = [...corners, corners[0]]
      const total = ring.slice(1).reduce((d, p, i) => d + metresBetween(ring[i].lat, ring[i].lon, p.lat, p.lon), 0)
      const step = Math.max(stepM, total / max)
      for (let i = 0; i + 1 < ring.length; i++) {
        const [a, b] = [ring[i], ring[i + 1]]
        const n = Math.max(1, Math.round(metresBetween(a.lat, a.lon, b.lat, b.lon) / step))
        for (let k = 0; k < n; k++) out.push({ lat: a.lat + ((b.lat - a.lat) * k) / n, lon: a.lon + ((b.lon - a.lon) * k) / n })
      }
      out.push(corners[0])
      return out
    }
    /**
     * A zone with a ceiling drawn as the volume it is: walls from its floor (the ground when it has none) to its
     * ceiling in the zone's own colour and a cap across the ceiling, a haze nearly clear, so what is inside still
     * reads. No edges: a zone is its colour, never a line. Levels above ground follow the ground sample by sample;
     * levels above sea level are flat.
     */
    const buildVolume = (zone: Zone, line: Color, alpha: number, alert: Color | null = null): Entity[] => {
      const haze = () => (alert ? new ColorMaterialProperty(breathing(line, alert, alpha, alpha * 2.5)) : new ColorMaterialProperty(line.withAlpha(alpha)))
      const ceiling = zone.ceiling
      if (!ceiling) return []
      // Its own light ring, not the outline's 300 samples: walls are the most geometry a zone draws, so a polygon
      // keeps its corners and a point every 250 m between them, a circle 48 points, 120 at most.
      const points = 'polygon' in zone.shape ? densify(zone.shape.polygon, 250, VOLUME_MAX_POINTS) : outline(zone, 40, 48)
      const sampled = points.map((p) => groundAt(p.lat, p.lon))
      const known = sampled.filter((h): h is number => h !== undefined)
      const fallback = known.length ? known.reduce((a, b) => a + b) / known.length : drawHeight(3300)
      const ground = sampled.map((h) => h ?? fallback)
      const heights = ground.map((g) => g + drawHeight(ZONE_LIFT_M))
      const at = (l: { m: number; ref: 'msl' | 'agl' }, i: number) => (l.ref === 'agl' ? ground[i] + drawHeight(l.m) : drawHeight(l.m))
      const floorH = heights.map((h, i) => (zone.floor ? Math.max(at(zone.floor, i), h) : h))
      const ceilH = heights.map((_, i) => Math.max(at(ceiling, i), floorH[i]))
      if (ceilH.every((c, i) => c - floorH[i] < drawHeight(1))) return []
      const ringAt = (hs: number[]) => points.map((p, i) => Cartesian3.fromDegrees(p.lon, p.lat, hs[i]))
      return [
        // The same haze across its ceiling, so it reads as a filled volume from above too, not only side-on.
        viewer.entities.add({
          polygon: {
            hierarchy: new PolygonHierarchy(ringAt(ceilH).slice(0, -1)),
            perPositionHeight: true,
            material: haze(),
            outline: false,
          },
        }),
        viewer.entities.add({
          wall: {
            positions: ringAt(ceilH),
            minimumHeights: floorH,
            maximumHeights: ceilH,
            material: haze(),
            outline: false,
          },
        }),
      ]
    }
    const syncZones = () => {
      const seen = new Set<string>()
      let changed = false
      const resample = terrainDirty
      terrainDirty = false
      // A zone with an active alert animates in that alert's colour (the worst, if several), on a
      // heavier line: the only time a zone moves, so the only time it asks to be looked at. The
      // globe renders every frame while any zone does (zonesAnimating).
      const alerting = new Map<string, Alert[]>()
      for (const a of live.current.alerts) {
        if (isAlertActive(a) && a.zoneId) alerting.set(a.zoneId, [...(alerting.get(a.zoneId) ?? []), a])
      }
      for (const zone of live.current.zones) {
        seen.add(zone.id)
        const existing = zoneEntities.get(zone.id)
        const style = zoneStyle[zone.kind]
        const wantsFill = style.fill > 0 && groundReady
        const level = worstLevel(alerting.get(zone.id) ?? [])
        // Selected: a heavier line and a stronger fill (keep-in included, so its area shows while
        // it's being looked at). Not the accent colour: an alerting zone keeps its alert colour.
        const selected = zone.id === live.current.selectedId
        // Not in force now (before its windows, between them, or after the last): drawn dim, binding nothing.
        const dim = !activeAt(zone, live.current.time)
        const same =
          existing?.zone === zone && existing.filled === wantsFill && existing.level === level && existing.selected === selected && existing.dim === dim
        if (same && !resample) continue
        const points = existing?.zone === zone ? existing.points : outline(zone, 40, ZONE_MAX_POINTS)
        // Terrain streams in patchily, so some samples can have no ground under them yet. Fill
        // those from the nearest sample that has one rather than a flat guess: a guess hundreds
        // of metres off its neighbours draws the outline as spikes plunging off the ridge.
        const sampled = points.map((p) => groundAt(p.lat, p.lon))
        const known = sampled.flatMap((h, i) => (h === undefined ? [] : [i]))
        const heights = sampled.map((h, i) => {
          if (h !== undefined) return h + drawHeight(ZONE_LIFT_M)
          if (!known.length) return drawHeight(3300 + ZONE_LIFT_M)
          const nearest = known.reduce((a, b) => (Math.abs(b - i) < Math.abs(a - i) ? b : a))
          return sampled[nearest]! + drawHeight(ZONE_LIFT_M)
        })
        const ring = points.map((p, i) => Cartesian3.fromDegrees(p.lon, p.lat, heights[i]))
        const top = points.reduce((best, p, i) => (p.lat > points[best].lat ? i : best), 0)
        if (same) {
          if (heights.every((h, i) => Math.abs(h - existing.heights[i]) < drawHeight(ZONE_REBUILD_M))) continue
          // Only the ground moved: move the border, the label and the walls, leave the fill and the style alone.
          existing.line.polyline!.positions = ring as never
          existing.label.position = ring[top] as never
          existing.heights = heights
          if (existing.volume.length) {
            for (const e of existing.volume) viewer.entities.remove(e)
            const v = existing.volumeStyle!
            existing.volume = buildVolume(zone, v.line, v.alpha, v.alert)
          }
          changed = true
          continue
        }
        if (existing) {
          for (const e of [existing.fill, existing.line, existing.label, ...existing.volume]) if (e) viewer.entities.remove(e)
        }
        changed = true

        // Advisories are white and ask nothing of the operator: they don't animate. Warnings and cautions do.
        const alert = level && level !== 'advisory' ? Color.fromCssColorString(ALERT_COLOR[level]) : null
        const line = dim && !level ? style.line.withAlpha(0.4) : style.line
        const fillAlpha = (selected ? style.fill + 0.04 : style.fill) * (dim && !level ? 0.4 : 1)
        let fill: Entity | null = null
        if (groundReady && fillAlpha > 0) {
          // The fill needs only the shape's corners (a circle gets a coarse ring): triangulating
          // the dense outline made every rebuild expensive and bought nothing.
          const corners = 'polygon' in zone.shape ? zone.shape.polygon : outline(zone, 40, 72).slice(0, -1)
          fill = viewer.entities.add({
            polygon: {
              hierarchy: new PolygonHierarchy(corners.map((p) => Cartesian3.fromDegrees(p.lon, p.lat))),
              material: new ColorMaterialProperty(
                alert ? breathing(line, alert, Math.max(fillAlpha, 0.06), 0.2) : line.withAlpha(level ? Math.max(fillAlpha, 0.1) : fillAlpha),
              ),
              classificationType: ClassificationType.TERRAIN,
            },
          })
        }
        // A hairline border in the same colour, about 1.25 px (Cesium draws width plus half a pixel), a little
        // translucent so the area's colour carries the zone, not its edge. The alert's colour while alerting.
        const lineEntity = viewer.entities.add({
          polyline: {
            positions: ring,
            width: 0.75,
            arcType: ArcType.NONE,
            material: new ZoneLineMaterialProperty((level ? Color.fromCssColorString(ALERT_COLOR[level]) : line).withAlpha(dim && !level ? 0.3 : 0.7)).asProperty(),
          },
        })
        // The label hangs off the outline's northernmost sample, at that sample's height: a label
        // at the centre of a large zone lands on whatever it contains (for AO, the whole fleet),
        // while the top edge is reliably clear, and in the same place relative to every zone.
        const label = viewer.entities.add({
          position: ring[top],
          label: {
            text: zone.name,
            // A light tint of the zone's colour, not the colour itself: thin saturated strokes at 8 px read soft,
            // and a halo fringed them grey. Near-white text with a hint of hue, no halo, stays crisp.
            ...tag(Color.lerp(level ? Color.fromCssColorString(ALERT_COLOR[level]) : line, Color.WHITE, 0.6, new Color()).withAlpha(dim && !level ? 0.5 : 1)),
            style: LabelStyle.FILL,
          },
        })
        // Its walls: barely there (the near and far wall overlap, so half what a fill would be), a little more while
        // selected or alerting, fainter still out of force.
        const volumeStyle = { line, alpha: (level ? 0.06 : selected ? 0.05 : 0.03) * (dim && !level ? 0.5 : 1), alert }
        const volume = buildVolume(zone, line, volumeStyle.alpha, alert)
        zoneEntities.set(zone.id, { fill, line: lineEntity, label, volume, volumeStyle, zone, points, heights, filled: wantsFill, level, selected, dim })
      }
      for (const [id, z] of zoneEntities) {
        if (seen.has(id)) continue
        for (const e of [z.fill, z.line, z.label, ...z.volume]) if (e) viewer.entities.remove(e)
        zoneEntities.delete(id)
        changed = true
      }
      if (syncThreatVolume(resample)) changed = true
      zonesAnimating = [...zoneEntities.values()].some((z) => z.volumeStyle?.alert)
      return changed
    }
    /**
     * The selected threat's reach as the volume it is, drawn as a zone's is: nearly clear walls in its colour from the
     * ground to its ceiling, a haze across the top, and the ceiling as a hairline (following the ground when it is
     * above the ground). Only the selected one, and only with a range and a ceiling: an unlimited one is its ring.
     */
    let threatVolume: { sig: string; entities: Entity[] } = { sig: '', entities: [] }
    const syncThreatVolume = (resample: boolean): boolean => {
      const t = live.current.tracks.find((x) => x.id === live.current.selectedId)
      const want = t?.threat && t.threatRangeM && t.threatCeilingM ? t : null
      const sig = want
        ? [want.id, want.lat.toFixed(4), want.lon.toFixed(4), want.threatRangeM, want.threatCeilingM, want.threatCeilingRef ?? 'msl', want.disposition].join(' ')
        : ''
      if (sig === threatVolume.sig && !(resample && want)) return false
      for (const e of threatVolume.entities) viewer.entities.remove(e)
      const entities = want
        ? buildVolume(
            {
              id: `threat:${want.id}`,
              name: want.name,
              kind: 'keepOut',
              shape: { circle: { center: { lat: want.lat, lon: want.lon }, radiusM: want.threatRangeM! } },
              ceiling: { m: want.threatCeilingM!, ref: want.threatCeilingRef ?? 'msl' },
            },
            Color.fromCssColorString(hex(DISPOSITION_COLOR[want.disposition])),
            // Fainter than a selected zone's 0.09: a threat's colour is saturated where a zone's is grey.
            0.06,
            true,
          )
        : []
      threatVolume = { sig, entities }
      return true
    }
    // --- Proposals -------------------------------------------------------------
    // What the agent proposes, drawn until the operator decides (REWORK_PLAN 3.1): dashed, so it
    // reads as not yet real, at half strength, and full strength for the one being pointed at.
    // Zones as their outline, orders as a leg from each asset to where it would go (an orbit as its
    // ring), and what it names without moving ringed where it stands.
    const PREVIEW_LINE = Color.fromCssColorString('#f5f5f7')
    const MARK_M = 300 // true metres round a marked asset or track
    // A leg starts at an asset that may be moving: it follows it through a callback, read each frame,
    // since a polyline whose positions are replaced every tick is rebuilt every tick and never shows.
    // Everything else is fixed, and rewritten only when it actually changes (the terrain refining).
    type Drawn = { line: Cartesian3[]; width: number; follows?: boolean } | { at: Cartesian3; text: string }
    const previewEntities = new Map<
      string,
      { entities: Entity[]; parts: Drawn[]; follow: { line: Cartesian3[] }[]; shape: string; signature: string }
    >()
    const samePoints = (a: Cartesian3[], b: Cartesian3[]) => a.length === b.length && a.every((p, i) => Cartesian3.equals(p, b[i]))
    const syncPreviews = () => {
      const seen = new Set<string>()
      let changed = false
      const { previews: shown, assets: fleet, tracks: contacts, zones: drawn } = live.current
      const ground = drawHeight(3300)
      const lifted = (p: LatLon) => Cartesian3.fromDegrees(p.lon, p.lat, (groundAt(p.lat, p.lon) ?? ground) + drawHeight(ZONE_LIFT_M))
      const circle = (c: LatLon, radiusM: number, steps: number) =>
        Array.from({ length: steps + 1 }, (_, i) => advance(c.lat, c.lon, ((i % steps) * 360) / steps, radiusM))
      const at = (id: string) => fleet.find((a) => a.id === id) ?? contacts.find((t) => t.id === id)
      const from = (assetId: string) => {
        const asset = fleet.find((a) => a.id === assetId)
        return asset ? Cartesian3.fromDegrees(asset.lon, asset.lat, heightOf(asset)) : null
      }
      for (const { preview, bright } of shown) {
        seen.add(preview.id)
        const moving = [...preview.legs, ...preview.rings].map((l) => l.assetId).concat(preview.marks).map((id) => {
          const x = at(id)
          return x ? `${x.lat} ${x.lon}` : ''
        })
        const signature = `${bright} ${terrainEpoch} ${moving.join(',')}`
        const existing = previewEntities.get(preview.id)
        if (existing?.signature === signature) continue
        // What it draws, in order: a moving asset moves the lines that start at it, nothing else.
        const parts: Drawn[] = []
        for (const zone of preview.zones) {
          const points = outline(zone, 40, ZONE_MAX_POINTS)
          const line = points.map(lifted)
          const top = points.reduce((best, p, i) => (p.lat > points[best].lat ? i : best), 0)
          parts.push({ line, width: 1.5 }, { at: line[top], text: `${zone.name} · proposed` })
        }
        for (const leg of preview.legs) {
          const start = from(leg.assetId)
          if (!start) continue
          const head = lifted(leg.to)
          parts.push({ line: [start, head], width: 1.5, follows: true }, { at: head, text: leg.label })
        }
        for (const r of preview.rings) {
          const ring = circle(r.center, r.radiusM, 72).map(lifted)
          parts.push({ line: ring, width: 1.5 }, { at: ring[0], text: r.label })
          const start = from(r.assetId)
          if (start) parts.push({ line: [start, ring[0]], width: 1, follows: true })
        }
        for (const id of preview.marks) {
          const zone = drawn.find((z) => z.id === id)
          if (zone) {
            parts.push({ line: outline(zone, 40, ZONE_MAX_POINTS).map(lifted), width: 2 })
            continue
          }
          const x = at(id)
          if (!x) continue
          const asset = fleet.find((a) => a.id === id)
          const h = asset ? heightOf(asset) : (groundAt(x.lat, x.lon) ?? ground) + drawHeight(ZONE_LIFT_M)
          parts.push({ line: circle(x, MARK_M, 36).map((p) => Cartesian3.fromDegrees(p.lon, p.lat, h)), width: 1.5 })
        }
        changed = true
        const shape = `${bright} ${parts.map((d) => ('line' in d ? `l${d.width}` : `t${d.text}`)).join(' ')}`
        if (existing?.shape === shape) {
          // The same drawing, moved: positions are written in place, so the lines never blink out
          // while Cesium builds new ones.
          parts.forEach((d, i) => {
            const e = existing.entities[i]
            const was = existing.parts[i]
            if ('line' in d && d.follows) existing.follow[i].line = d.line
            else if ('line' in d && 'line' in was && !samePoints(d.line, was.line) && e.polyline) e.polyline.positions = d.line as never
            else if ('at' in d && 'at' in was && !Cartesian3.equals(d.at, was.at)) e.position = d.at as never
          })
          existing.parts = parts
          existing.signature = signature
          continue
        }
        if (existing) for (const e of existing.entities) viewer.entities.remove(e)
        const color = PREVIEW_LINE.withAlpha(bright ? 0.95 : 0.5)
        const follow = parts.map((d) => ({ line: 'line' in d ? d.line : [] }))
        const entities = parts.map((d, i) =>
          'line' in d
            ? viewer.entities.add({
                polyline: {
                  positions: d.follows ? new CallbackProperty(() => follow[i].line, false) : d.line,
                  width: d.width,
                  arcType: ArcType.NONE,
                  material: new PolylineDashMaterialProperty({ color, dashLength: 10 }),
                  ...NO_DEPTH_TEST,
                },
              })
            : viewer.entities.add({ position: d.at, label: { text: d.text, ...tag(color) } }),
        )
        previewEntities.set(preview.id, { entities, parts, follow, shape, signature })
      }
      for (const [id, p] of previewEntities) {
        if (seen.has(id)) continue
        for (const e of p.entities) viewer.entities.remove(e)
        previewEntities.delete(id)
        changed = true
      }
      return changed
    }

    GroundPrimitive.initializeTerrainHeights().then(() => {
      if (viewer.isDestroyed()) return
      groundReady = true
      if (syncZones()) scene.requestRender()
    })

    // --- Ground detail: names, roads, built-up areas, buildings ------------------
    // The terrain style's only detail besides the contours (see map/features.ts), all drawn as
    // geometry and text so it is as sharp as the rest of the map. Shown with the terrain style
    // only: satellite imagery carries its own.
    //
    // Read around wherever the camera is looking, a vector tile at a time and tier by tier
    // (FEATURE_TIERS): city names from far out, roads and built-up areas nearer, building outlines
    // only close to the ground. Each tile is its own chunk of labels and primitives, so a new one
    // never rebuilds what is already on screen, and the least recently needed are let go.
    let detailShown = true
    const placeLabels = scene.primitives.add(new LabelCollection({ scene })) as LabelCollection
    interface Chunk {
      key: string
      tier: FeatureTier
      /** null while the tile is loading. */
      features: MapFeatures | null
      labels: { place: Place; label: Label }[]
      /** Its roads and its rivers, each the one on screen and a re-draped one being built to replace it. */
      lines: Record<LineKind, { shown: Primitive | null; pending: Primitive | null }>
      areas: GroundPrimitive | null
      buildings: Primitive | null
      /** When it was last in range of the camera. */
      used: number
    }
    const chunks = new Map<string, Chunk>()
    /** Whether a layer is drawn: the terrain style is on, and the operator hasn't turned it off. */
    const layerShown = (layer: keyof MapLayers) => detailShown && displayRef.current[layer]
    const placeShown = (p: Place) => displayRef.current[p.kind === 'peak' ? 'peaks' : 'places']
    /** Shows or hides every layer's pieces as the style and the operator's choices say. */
    const applyLayers = () => {
      placeLabels.show = detailShown
      for (const c of chunks.values()) {
        for (const { place, label } of c.labels) label.show = placeShown(place)
        for (const kind of LINE_KINDS) for (const p of [c.lines[kind].shown, c.lines[kind].pending]) if (p) p.show = layerShown(kind)
        if (c.areas) c.areas.show = layerShown('builtUp')
        if (c.buildings) c.buildings.show = layerShown('buildings')
      }
      scene.requestRender()
    }
    detailRef.current = (on) => {
      detailShown = on
      applyLayers()
    }
    applyLayersRef.current = applyLayers

    const PLACE_LIFT_M = 30 // true metres above the ground, so the text never dips into a slope
    const placePosition = ({ lat, lon }: Place) =>
      Cartesian3.fromDegrees(lon, lat, (groundAt(lat, lon) ?? drawHeight(3000)) + drawHeight(PLACE_LIFT_M))
    const addPlace = (place: Place) => {
      const style = PLACE_STYLE[place.kind]
      const label = placeLabels.add({
        position: placePosition(place),
        text: place.kind === 'peak' && place.ele ? `${place.name} ${Math.round(place.ele)} m` : place.name,
        font: `${MAP_WEIGHT} ${px(style.size)}px ${MAP_FONT}`,
        style: LabelStyle.FILL_AND_OUTLINE,
        outlineWidth: px(1),
        outlineColor: HALO,
        fillColor: Color.fromCssColorString('#f5f5f7').withAlpha(style.alpha),
        verticalOrigin: VerticalOrigin.CENTER,
        horizontalOrigin: HorizontalOrigin.CENTER,
        scale: LABEL_SCALE,
        disableDepthTestDistance: Number.POSITIVE_INFINITY,
        distanceDisplayCondition: new DistanceDisplayCondition(0, style.maxM),
        show: placeShown(place),
      })
      return { place, label }
    }

    // Roads and building outlines are draped: sampled on the ground and lifted a few metres, like
    // the zone outlines, and depth tested so a ridge hides them. Where the drawn terrain is coarser
    // than the heights they were sampled from, a hidden road still shows, faintly, rather than
    // breaking up.
    const ROAD_STEP_M = 80
    const ROAD_LIFT_M = 6
    const BUILDING_LIFT_M = 3
    const BUILDING_MAX_M = 12_000
    const BUILDING_COLOR = Color.fromCssColorString('#d8d8dc').withAlpha(0.3)
    const onGround = (lon: number, lat: number, lift: number) =>
      Cartesian3.fromDegrees(lon, lat, (groundAt(lat, lon) ?? drawHeight(3000)) + drawHeight(lift))
    const drape = (path: Road['path']) => {
      const out: Cartesian3[] = []
      for (let i = 0; i < path.length - 1; i++) {
        const [lon0, lat0] = path[i]
        const [lon1, lat1] = path[i + 1]
        const steps = Math.max(1, Math.ceil(metresBetween(lat0, lon0, lat1, lon1) / ROAD_STEP_M))
        for (let k = 0; k < steps; k++) {
          out.push(onGround(lon0 + ((lon1 - lon0) * k) / steps, lat0 + ((lat1 - lat0) * k) / steps, ROAD_LIFT_M))
        }
      }
      const [lon, lat] = path[path.length - 1]
      out.push(onGround(lon, lat, ROAD_LIFT_M))
      return out
    }
    /** A tile's roads or its rivers, draped as lines, each in its class's style. */
    const buildLines = (c: Chunk, kind: LineKind) => {
      const items = kind === 'roads'
        ? (c.features?.roads ?? []).map((r) => ({ path: r.path, style: ROAD_STYLE[r.cls] }))
        : (c.features?.waterways ?? []).map((w) => ({ path: w.path, style: WATER_STYLE[w.cls] }))
      if (!items.length) return
      const lines = c.lines[kind]
      // Built off the main thread; the one on screen stays until this one is ready (swapLines).
      if (lines.pending) scene.primitives.remove(lines.pending)
      lines.pending = scene.primitives.add(
        new Primitive({
          geometryInstances: items.map(
            ({ path, style }) =>
              new GeometryInstance({
                geometry: new PolylineGeometry({
                  positions: drape(path),
                  width: style.width,
                  arcType: ArcType.NONE,
                  vertexFormat: PolylineMaterialAppearance.VERTEX_FORMAT,
                }),
                attributes: {
                  color: ColorGeometryInstanceAttribute.fromColor(Color.fromCssColorString(style.color)),
                  distanceDisplayCondition: new DistanceDisplayConditionGeometryInstanceAttribute(0, style.maxM),
                },
              }),
          ),
          appearance: new PolylineColorAppearance(),
          depthFailAppearance: new PolylineMaterialAppearance({
            material: Material.fromType('Color', { color: Color.fromCssColorString('#a8a8ae').withAlpha(0.18) }),
          }),
          show: layerShown(kind),
        }),
      ) as Primitive
    }
    /**
     * A tile's building outlines as one batch of 1 px lines: thousands of footprints per tile, so
     * they share a single geometry rather than being a polyline each.
     */
    const buildBuildings = (c: Chunk) => {
      const rings = c.features?.buildings
      if (!rings?.length) return
      let vertices = 0
      for (const r of rings) vertices += r.length
      const positions = new Float64Array(vertices * 3)
      const indices = new Uint32Array((vertices - rings.length) * 2)
      let v = 0
      let k = 0
      for (const ring of rings) {
        for (let i = 0; i < ring.length; i++, v++) {
          const p = onGround(ring[i][0], ring[i][1], BUILDING_LIFT_M)
          positions[v * 3] = p.x
          positions[v * 3 + 1] = p.y
          positions[v * 3 + 2] = p.z
          if (i) {
            indices[k++] = v - 1
            indices[k++] = v
          }
        }
      }
      const next = scene.primitives.add(
        new Primitive({
          geometryInstances: new GeometryInstance({
            geometry: new Geometry({
              attributes: {
                position: new GeometryAttribute({ componentDatatype: ComponentDatatype.DOUBLE, componentsPerAttribute: 3, values: positions }),
              } as unknown as GeometryAttributes,
              indices,
              primitiveType: PrimitiveType.LINES,
              boundingSphere: BoundingSphere.fromVertices(positions as unknown as number[]),
            }),
            attributes: {
              color: ColorGeometryInstanceAttribute.fromColor(BUILDING_COLOR),
              distanceDisplayCondition: new DistanceDisplayConditionGeometryInstanceAttribute(0, BUILDING_MAX_M),
            },
          }),
          appearance: new PerInstanceColorAppearance({ flat: true, translucent: true }),
          asynchronous: false, // a raw geometry can't go to Cesium's workers; it needs no tessellating anyway
          show: layerShown('buildings'),
        }),
      ) as Primitive
      if (c.buildings) scene.primitives.remove(c.buildings)
      c.buildings = next
    }
    const addAreas = (areas: Area[]) =>
      areas.length
        ? (scene.groundPrimitives.add(
            new GroundPrimitive({
              geometryInstances: areas.map(
                (a) =>
                  new GeometryInstance({
                    geometry: new PolygonGeometry({
                      polygonHierarchy: new PolygonHierarchy(
                        a.outer.map(([lon, lat]) => Cartesian3.fromDegrees(lon, lat)),
                        a.holes.map((h) => new PolygonHierarchy(h.map(([lon, lat]) => Cartesian3.fromDegrees(lon, lat)))),
                      ),
                    }),
                    attributes: { color: ColorGeometryInstanceAttribute.fromColor(Color.WHITE.withAlpha(0.09)) },
                  }),
              ),
              appearance: new PerInstanceColorAppearance({ flat: true, translucent: true }),
              classificationType: ClassificationType.TERRAIN,
              show: layerShown('builtUp'),
            }),
          ) as GroundPrimitive)
        : null

    const showChunk = (c: Chunk, features: MapFeatures) => {
      c.features = features
      c.labels = features.places.map(addPlace)
      c.areas = addAreas(features.areas)
      for (const kind of LINE_KINDS) buildLines(c, kind)
      buildBuildings(c)
      scene.requestRender()
    }
    const dropChunk = (c: Chunk) => {
      for (const { label } of c.labels) placeLabels.remove(label)
      for (const p of [...LINE_KINDS.flatMap((k) => [c.lines[k].shown, c.lines[k].pending]), c.buildings]) if (p) scene.primitives.remove(p)
      if (c.areas) scene.groundPrimitives.remove(c.areas)
      chunks.delete(c.key)
    }

    /** The ground point the camera is looking at, kept within a few camera heights of below it. */
    const lookingAt = () => {
      const below = camera.positionCartographic
      const lat = CesiumMath.toDegrees(below.latitude)
      const lon = CesiumMath.toDegrees(below.longitude)
      const hit = camera.pickEllipsoid(new Cartesian2(scene.canvas.clientWidth / 2, scene.canvas.clientHeight / 2))
      if (!hit) return { lat, lon, height: below.height }
      const at = Cartographic.fromCartesian(hit)
      const atLat = CesiumMath.toDegrees(at.latitude)
      const atLon = CesiumMath.toDegrees(at.longitude)
      // Looking out toward the horizon, the centre of the view can be a long way off: stop short.
      const t = Math.min(1, (3 * below.height) / Math.max(1, metresBetween(lat, lon, atLat, atLon)))
      return { lat: lat + (atLat - lat) * t, lon: lon + (atLon - lon) * t, height: below.height }
    }

    let source: FeatureSource | null = null
    let queue: { tier: FeatureTier; tile: TileId; key: string }[] = []
    let loading = 0
    const LOADS_AT_ONCE = 4
    /** Starts loading the queued tiles, nearest first, a few at a time. */
    const pump = () => {
      while (source && loading < LOADS_AT_ONCE && queue.length && !viewer.isDestroyed()) {
        const { tier, tile, key } = queue.shift()!
        if (chunks.has(key)) continue
        const chunk: Chunk = {
          key, tier, features: null, labels: [], areas: null, buildings: null,
          lines: { roads: { shown: null, pending: null }, rivers: { shown: null, pending: null } },
          used: performance.now(),
        }
        chunks.set(key, chunk)
        loading++
        fetchFeatureTile(source, tier, tile)
          .then((f) => chunks.get(key) === chunk && !viewer.isDestroyed() && showChunk(chunk, f))
          .catch(() => chunks.get(key) === chunk && chunks.delete(key)) // tried again when next in range
          .finally(() => {
            loading--
            pump()
          })
      }
    }
    // Each tier keeps this many times the tiles its radius covers, so turning back is instant.
    const KEEP_FACTOR = 3
    let detailEpoch = 0
    /** Queues the tiles in range of the camera; lets go of the ones longest out of range. */
    const updateDetail = () => {
      if (!source || viewer.isDestroyed()) return
      const { lat, lon, height } = lookingAt()
      detailEpoch = performance.now()
      queue = []
      // Finest first: the closer the camera, the more of the view is the detail only it carries.
      for (const tier of [...FEATURE_TIERS].reverse()) {
        if (height > tier.maxHeightM) continue
        const z = Math.min(tier.zoom, source.maxZoom)
        const tiles = tilesAround(lat, lon, tier.radiusM, z)
        for (const tile of tiles) {
          const key = `${tier.zoom}/${tile.x}/${tile.y}`
          const held = chunks.get(key)
          if (held) held.used = detailEpoch
          else queue.push({ tier, tile, key })
        }
        const mine = [...chunks.values()].filter((c) => c.tier === tier && c.features)
        const keep = KEEP_FACTOR * tiles.length
        if (mine.length > keep) {
          mine.sort((a, b) => a.used - b.used)
          for (const c of mine.slice(0, mine.length - keep)) dropChunk(c)
        }
      }
      pump()
    }
    camera.moveEnd.addEventListener(updateDetail)

    if (basemap?.places) {
      const { tileJson, credit } = basemap.places
      viewer.creditDisplay.addStaticCredit(new Credit(credit))
      if (basemap.buildings) viewer.creditDisplay.addStaticCredit(new Credit(basemap.buildings.credit))
      Promise.all([
        featureSource(tileJson, basemap.buildings),
        // Canvas text falls back to another face silently if the font isn't loaded yet.
        document.fonts.load(`${MAP_WEIGHT} ${px(12)}px ${MAP_FONT}`),
        // Ground-clamped fills need Cesium's terrain-height table first.
        GroundPrimitive.initializeTerrainHeights(),
      ])
        .then(([found]) => {
          if (viewer.isDestroyed()) return
          source = found
          updateDetail()
        })
        .catch((err) => console.warn('Map detail unavailable', err))
    }

    // Terrain refines as the camera moves, and roads and buildings were draped on whatever had
    // loaded. The ones in range are re-draped when tiles settle, at most every few seconds: each
    // is a whole new primitive.
    let lastDrape = -Infinity
    let drapeTimer: ReturnType<typeof setTimeout> | undefined
    const DRAPE_EVERY_MS = 4000
    const scheduleDrape = () => {
      clearTimeout(drapeTimer)
      drapeTimer = setTimeout(() => {
        lastDrape = performance.now()
        if (viewer.isDestroyed()) return
        for (const c of chunks.values()) {
          if (c.used < detailEpoch || !c.features) continue
          for (const kind of LINE_KINDS) buildLines(c, kind)
          buildBuildings(c)
        }
        scene.requestRender()
      }, Math.max(0, lastDrape + DRAPE_EVERY_MS - performance.now()))
    }
    /** The ground under the detail has refined: lift the names back onto it, re-drape the rest. */
    const syncGroundDetail = () => {
      layerOverlay.reground()
      for (const c of chunks.values()) for (const { place, label } of c.labels) label.position = placePosition(place)
      if (chunks.size) scheduleDrape()
    }
    /** Swaps in re-draped roads and rivers once they're built; keeps frames coming until then. */
    const swapLines = () => {
      for (const c of chunks.values()) {
        for (const kind of LINE_KINDS) {
          const lines = c.lines[kind]
          if (!lines.pending) continue
          if (!lines.pending.ready) {
            scene.requestRender()
            continue
          }
          if (lines.shown) scene.primitives.remove(lines.shown)
          lines.shown = lines.pending
          lines.pending = null
          scene.requestRender()
        }
      }
    }

    // --- Altitude poles ----------------------------------------------------
    // Real 3D entities (not screen-space): a solid hairline from the ground straight
    // up to the asset, plus a label with its altitude, so height reads correctly
    // from any camera angle.
    const poles = new Map<string, { label: ReturnType<typeof viewer.entities.add> }>()
    const syncAltitudePoles = () => {
      const { assets } = live.current
      const seen = new Set<string>()
      for (const a of assets) {
        seen.add(a.id)
        if (poles.has(a.id) && !dirty.has(a.id)) continue
        // Foot of the pole is the terrain under the asset, not sea level.
        const drawnHeight = heightOf(a)
        const ground = Cartesian3.fromDegrees(a.lon, a.lat, grounds.get(a.id) ?? drawnHeight)
        const top = Cartesian3.fromDegrees(a.lon, a.lat, drawnHeight)
        // The label reports true metres, undoing the globe's exaggeration.
        const altitude = `${Math.round(drawnHeight / EXAGGERATION)} m`
        let p = poles.get(a.id)
        if (!p) {
          viewer.entities.add({
            id: `pole-${a.id}`,
            polyline: {
              positions: [ground, top],
              width: 1,
              material: new ColorMaterialProperty(Color.fromCssColorString('#f5f5f7').withAlpha(0.3)),
            },
          })
          const label = viewer.entities.add({
            id: `pole-label-${a.id}`,
            position: top,
            label: {
              text: altitude,
              ...tag(LABEL_TEXT, 10),
              heightReference: HeightReference.NONE,
            },
          })
          p = { label }
          poles.set(a.id, p)
        } else {
          const line = viewer.entities.getById(`pole-${a.id}`)
          if (line?.polyline) line.polyline.positions = [ground, top] as never
          p.label.position = top as never
          if (p.label.label) p.label.label.text = altitude as never
        }
      }
      for (const [id, p] of poles) {
        if (seen.has(id)) continue
        viewer.entities.removeById(`pole-${id}`)
        viewer.entities.remove(p.label)
        poles.delete(id)
      }
    }
    // --- Aircraft bodies ----------------------------------------------------
    // A real 3D cone entity per asset (nose = sensor direction), lit and
    // occluded by terrain like any other object in the scene — not a flat sprite.
    const bodies = new Map<string, { entity: ReturnType<typeof viewer.entities.add>; color: number }>()
    const hprScratch = new HeadingPitchRoll()
    const syncBodies = () => {
      const { assets } = live.current
      const seen = new Set<string>()
      for (const a of assets) {
        seen.add(a.id)
        if (bodies.has(a.id) && !dirty.has(a.id)) continue
        const position = Cartesian3.fromDegrees(a.lon, a.lat, heightOf(a))
        hprScratch.heading = CesiumMath.toRadians(a.heading)
        hprScratch.pitch = CesiumMath.toRadians(-90) // swings the cone's vertical axis into the horizontal heading direction
        hprScratch.roll = 0
        const orientation = Transforms.headingPitchRollQuaternion(position, hprScratch)
        const rgb = assetColor(a)
        const color = cesiumColor(rgb)
        let body = bodies.get(a.id)
        if (!body) {
          const entity = viewer.entities.add({
            id: `body-${a.id}`,
            position,
            orientation,
            // Glass rather than paint: a faint tinted body, so close up it sits behind the overlay's lit mark
            // rather than reading as a solid lump of colour. No outline: its slices drew as hatching.
            cylinder: {
              length: 90,
              topRadius: 0,
              bottomRadius: 26,
              material: new ColorMaterialProperty(color.withAlpha(BODY_ALPHA)),
              heightReference: HeightReference.NONE,
            },
          })
          body = { entity, color: rgb }
          bodies.set(a.id, body)
        } else {
          body.entity.position = position as never
          body.entity.orientation = orientation as never
          // Only on an actual colour change: swapping in a new material makes Cesium rebuild the
          // cylinder's primitive, and the colour is the same one it already has on every other tick.
          if (body.color !== rgb && body.entity.cylinder) {
            body.entity.cylinder.material = new ColorMaterialProperty(color.withAlpha(BODY_ALPHA)) as never
            body.color = rgb
          }
        }
      }
      for (const [id, body] of bodies) {
        if (seen.has(id)) continue
        viewer.entities.remove(body.entity)
        bodies.delete(id)
      }
    }
    // --- Progressive disclosure -------------------------------------------------
    // Detail text belongs to what the operator is looking at, not to everything at once: an
    // order's label and an asset's altitude show only for the selected asset. The lines (task
    // legs, objective stakes, altitude poles) stay for all, so the picture is still complete.
    const labelShown = new Map<Entity, boolean>()
    /** Returns whether any label appeared or went. */
    const syncLabels = () => {
      const selected = live.current.selectedId
      let changed = false
      const show = (label: Entity, on: boolean) => {
        if (labelShown.get(label) === on) return
        label.show = on
        labelShown.set(label, on)
        changed = true
      }
      for (const e of taskEntities.values()) show(e.label, e.assetId === selected)
      for (const [id, p] of poles) show(p.label, id === selected)
      for (const label of labelShown.keys()) if (!viewer.entities.contains(label)) labelShown.delete(label)
      return changed
    }

    resolveHeights()
    syncBodies()
    syncAltitudePoles()
    syncTasks()
    syncZones()
    syncPreviews()
    syncLabels()
    scene.requestRender()

    syncAltitude.current = () => {
      resolveHeights()
      // Runs first and reports for itself: the task array is rebuilt every tick whether or not
      // any order actually changed, so its identity says nothing about whether a redraw is due.
      const tasksChanged = syncTasks()
      const zonesChanged = syncZones()
      const previewsChanged = syncPreviews()
      // Nothing moved, no order or zone changed and nothing left the fleet: leave the frame as it is.
      const labelsChanged = syncLabels()
      if (!dirty.size && !tasksChanged && !zonesChanged && !previewsChanged && !labelsChanged && bodies.size === live.current.assets.length) return
      syncBodies()
      syncAltitudePoles()
      // One request for the whole sync, rather than one per sub-step.
      scene.requestRender()
    }
    // Exactly one overlay draw per frame, in step with the globe. postUpdate runs every frame
    // (the camera is final by then), so it drives the selected marker's animation even when
    // the globe itself has nothing new to render; otherwise draw only when the globe renders.
    const removePostUpdate = scene.postUpdate.addEventListener(() => {
      if (live.current.selectedId) draw()
    })
    const removePostRender = scene.postRender.addEventListener(() => {
      if (!live.current.selectedId) draw()
      drawDraft()
      swapLines()
    })

    // --- Interaction ------------------------------------------------------
    // The marker nearest a screen point, else the smallest zone under it, else nothing.
    const markerAt = (position: Cartesian2): string | null => {
      let best: string | null = null
      let bestD = 22
      for (const p of projected) {
        const d = Math.hypot(p.x - position.x, p.y - position.y)
        if (d < bestD) {
          best = p.id
          bestD = d
        }
      }
      return best
    }
    /** The selected order's route point under the pointer, within a few pixels. */
    const routePointAt = (position: Cartesian2): string | null => {
      let best: string | null = null
      let bestD = 8
      for (const t of routeTargets.current) {
        const w = SceneTransforms.worldToWindowCoordinates(scene, t.at, routeScratch)
        if (!w) continue
        const d = Math.hypot(w.x - position.x, w.y - position.y)
        if (d < bestD) {
          best = t.id
          bestD = d
        }
      }
      return best
    }
    const routeScratch = new Cartesian2()
    const pickAt = (position: Cartesian2): string | null => {
      let best = markerAt(position)
      // Then an outside layer's item: drawn under the marks, picked after them.
      best ??= layerOverlay.pick(position)
      // Nothing close enough on the marker layer: a click inside a zone selects the zone. The
      // smallest wins, so a zone drawn inside AO can still be picked rather than AO every time.
      if (!best) {
        const ray = camera.getPickRay(position)
        const hit = ray && groundPick(scene, ray, groundAt)
        if (hit) {
          const c = Cartographic.fromCartesian(hit)
          const lat = CesiumMath.toDegrees(c.latitude)
          const lon = CesiumMath.toDegrees(c.longitude)
          // With weather drawn, the ground under the pointer is what is asked about: its sounding
          // (WEATHER_PLAN.md step 6). Zones stay a click away in their list.
          if (live.current.weatherOn) return soundingId(lat, lon)
          const under = live.current.zones.filter((z) => contains(z, lat, lon))
          under.sort((a, b) => areaKm2(a) - areaKm2(b))
          best = under[0]?.id ?? null
        }
      }
      return best
    }
    const handler = new ScreenSpaceEventHandler(scene.canvas)
    handler.setInputAction((e: ScreenSpaceEventHandler.PositionedEvent) => {
      // Drawing a zone: every click is a corner (or the centre, or the radius) on the ground.
      if (live.current.drawing) {
        const ray = camera.getPickRay(e.position)
        const hit = ray && groundPick(scene, ray, groundAt)
        if (hit) drawer.current?.click(e.position, hit)
        return
      }
      // Choosing an objective: the click names a point on the ground, not an asset.
      if (live.current.picking) {
        const ray = camera.getPickRay(e.position)
        const hit = ray && groundPick(scene, ray, groundAt)
        if (!hit) return
        const c = Cartographic.fromCartesian(hit)
        live.current.onPickObjective(CesiumMath.toDegrees(c.latitude), CesiumMath.toDegrees(c.longitude))
        return
      }
      live.current.onSelect(pickAt(e.position))
    }, ScreenSpaceEventType.LEFT_CLICK)
    // Right-click names the same thing a left click would, but opens its menu instead of selecting.
    handler.setInputAction((e: ScreenSpaceEventHandler.PositionedEvent) => {
      if (live.current.drawing || live.current.picking) return
      const box = scene.canvas.getBoundingClientRect()
      const id = pickAt(e.position)
      // The ground under the pointer too: the menu offers to make things there.
      let ground: { lat: number; lon: number } | null = null
      const ray = camera.getPickRay(e.position)
      const hit = ray && groundPick(scene, ray, groundAt)
      if (hit) {
        const c = Cartographic.fromCartesian(hit)
        ground = { lat: CesiumMath.toDegrees(c.latitude), lon: CesiumMath.toDegrees(c.longitude) }
      }
      live.current.onContextMenu?.(id, box.left + e.position.x, box.top + e.position.y, ground)
    }, ScreenSpaceEventType.RIGHT_CLICK)
    // Picking tests terrain triangles on the main thread; skip it while the camera moves
    // (a drag keeps the same ground point under the cursor anyway).
    let lastPick = 0
    let lastReadout = 0
    // The asset or track the card is showing for. Markers are already projected, so this costs a
    // loop over a handful of points, not a terrain pick, and runs on every move; the callback
    // fires only when the answer changes. Not while the camera moves or a zone is being drawn.
    let hovered: string | null = null
    // The zone under the cursor whose card says something (times in force or levels), from the last ground pick:
    // a marker over it still wins.
    let zoneHovered: string | null = null
    const setHovered = (id: string | null, e?: { x: number; y: number }) => {
      if (id === hovered) return
      hovered = id
      const box = scene.canvas.getBoundingClientRect()
      live.current.onHover?.(id, box.left + (e?.x ?? 0), box.top + (e?.y ?? 0))
    }
    const hoverCanvasLeave = () => setHovered(null)
    scene.canvas.addEventListener('pointerleave', hoverCanvasLeave)
    scene.canvas.addEventListener('pointerdown', hoverCanvasLeave)
    handler.setInputAction((e: ScreenSpaceEventHandler.MotionEvent) => {
      const now = performance.now()
      setHovered(moving || live.current.drawing ? null : (markerAt(e.endPosition) ?? routePointAt(e.endPosition) ?? zoneHovered), e.endPosition)
      const drawing = live.current.drawing !== null
      // Hovering is picked at most every 60 ms. While drawing, the rubber band has to keep up with
      // the cursor, so it picks on every mouse event (the browser delivers one per frame).
      if (moving || now - lastPick < (drawing ? 0 : 60)) return
      lastPick = now
      const ray = camera.getPickRay(e.endPosition)
      const hit = ray && groundPick(scene, ray, groundAt)
      // The same pick drives the draft's rubber band, so drawing costs no extra terrain picks.
      // The band is drawn from the cursor's screen position straight away, not on the next frame.
      if (drawing) {
        drawer.current?.move(e.endPosition, hit ?? null)
        drawDraft()
      }
      // The coordinate readout re-renders React, which the rubber band doesn't need: keep it at
      // the hover rate even while drawing.
      if (now - lastReadout < 60) return
      lastReadout = now
      if (!hit) {
        zoneHovered = null
        return setCursor(null)
      }
      const c = Cartographic.fromCartesian(hit)
      const lat = CesiumMath.toDegrees(c.latitude)
      const lon = CesiumMath.toDegrees(c.longitude)
      setCursor({ lat, lon })
      // The smallest such zone under the cursor, as a click picks the smallest.
      const under = drawing || live.current.picking ? [] : live.current.zones.filter((z) => limitsText(z, live.current.time) && contains(z, lat, lon))
      zoneHovered = under.sort((a, b) => areaKm2(a) - areaKm2(b))[0]?.id ?? null
      if (!moving && !markerAt(e.endPosition)) setHovered(routePointAt(e.endPosition) ?? zoneHovered, e.endPosition)
      // React bails out of an unchanged string, so this only re-renders when the verdict changes.
      // Cleared whenever not picking, so the next pick never opens on the last one's warning.
      setPickWarning(live.current.picking ? pickConflict(live.current, lat, lon) : null)
    }, ScreenSpaceEventType.MOUSE_MOVE)

    return () => {
      cancelAnimationFrame(raf)
      detailRef.current = null
      applyLayersRef.current = null
      clearTimeout(drapeTimer)
      camera.moveEnd.removeEventListener(updateDetail)
      handler.destroy()
      scene.canvas.removeEventListener('pointerleave', hoverCanvasLeave)
      scene.canvas.removeEventListener('pointerdown', hoverCanvasLeave)
      removePostRender()
      scene.globe.tileLoadProgressEvent.removeEventListener(onTiles)
      scene.globe.tileLoadProgressEvent.removeEventListener(refreshWatchers)
      removePostUpdate()
      removePreRender()
      removeRouteDeclutter()
      drawOverlay.current = null
      syncAltitude.current = null
      drawer.current?.stop()
      drawer.current = null
      bodies.clear()
      poles.clear()
      taskEntities.clear()
      zoneEntities.clear()
      observer.disconnect()
      overlay.dispose()
      layerOverlay.destroy()
      layerOverlayRef.current = null
      weatherRef.current?.destroy()
      weatherRef.current = null
      terrain?.destroy()
      viewer.destroy()
      viewerRef.current = null
    }
  }, [])

  // Swap the ground for the chosen style; terrain, camera and markers stay as they are. Terrain is
  // the grey shader with place names over it; satellite is imagery with its own names baked in.
  useEffect(() => {
    const viewer = viewerRef.current
    const style = basemap?.styles[mapStyle]
    if (!viewer || !style) return
    const { scene, imageryLayers: layers } = viewer
    const terrain = mapStyle === 'terrain'
    groundRef.current ??= groundMaterial(EXAGGERATION)
    scene.globe.material = terrain ? groundRef.current : undefined
    detailRef.current?.(terrain)
    layers.removeAll(true)
    // Texture filtering is left alone on purpose: ImageryLayer only accepts NEAREST or LINEAR,
    // and for power-of-two tiles Cesium already upgrades LINEAR to LINEAR_MIPMAP_LINEAR with
    // anisotropic filtering internally, so mipmapping is on by default.
    for (const l of style.layers) {
      layers.addImageryProvider(
        new UrlTemplateImageryProvider({
          url: l.url,
          subdomains: l.subdomains,
          credit: l.credit,
          maximumLevel: l.maxZoom,
          tilingScheme: new WebMercatorTilingScheme(),
        }),
      )
    }

    // Pull this style's tiles onto disk so exploring the area does not wait on the network.
    const stopWarming = warmTileCache({
      layers: style.layers,
      // The node's zoomed-out tiles: those deeper are made as they're asked for, and the browser keeps them as they come.
      terrain: basemap.terrain && { ...basemap.terrain, maxZoom: basemap.terrain.edgeToEdgeFrom - 1 },
      regions: PREFETCH_REGIONS,
    })

    // The weather is drawn again by the new style's ground, or over its imagery.
    weatherRef.current?.restack()
    scene.requestRender()
    return () => {
      stopWarming()
    }
  }, [mapStyle])

  // The operator's display settings. Brightness is the terrain style's ground, or the satellite imagery (the
  // terrain style's imagery layers are its place names, which stay as they are); the layers are the terrain
  // style's own detail and contours.
  const { brightness, contours } = display
  useEffect(() => {
    const viewer = viewerRef.current
    if (!viewer) return
    const terrain = mapStyle === 'terrain'
    if (groundRef.current) {
      groundRef.current.uniforms.brightness = brightness
      groundRef.current.uniforms.contours = contours ? 1 : 0
    }
    for (let i = 0; i < viewer.imageryLayers.length; i++) viewer.imageryLayers.get(i).brightness = terrain ? 1 : brightness
    viewer.scene.requestRender()
  }, [brightness, contours, mapStyle])
  // The weather drawn: above the base imagery (the satellite style's pictures; the terrain style has none) and
  // under the place names.
  useEffect(() => {
    const w = weatherRef.current
    if (!w) return
    w.onView = onWeatherView ?? null
    w.onFrame = onWeatherFrame ?? null
    const ground = mapStyle === 'terrain' ? groundRef.current : null
    w.set(weather ? { ...weather, ground } : { run: null, timeMs: 0, levelM: 0, field: null, wind: false, probe: false, limitMs: null, ground: null })
  })
  useEffect(() => {
    weatherRef.current?.setStations(stations)
  }, [stations])
  // The ticked outside layers, and which of their items is selected.
  useEffect(() => {
    layerOverlayRef.current?.set(layerItems, selectedId)
  }, [layerItems, selectedId])

  useEffect(() => {
    displayRef.current = display
    applyLayersRef.current?.()
  }, [display])

  // The selected asset's or track's trail: a hairline in its colour, faint, so it reads as where it
  // has been rather than as a route. Ground trails follow the terrain as sampled now.
  // One line for the life of the view, its points read through a callback and its material kept: a polyline given new
  // fixed points (or a new material) is rebuilt in the background, and blinked out, or showed old and new at once,
  // each time the trail grew.
  const trailLine = useRef<{ positions: Cartesian3[]; material: PolylineGlowMaterialProperty; color: number } | null>(null)
  useEffect(() => {
    const viewer = viewerRef.current
    if (!viewer) return
    const existing = viewer.entities.getById('trail')
    if (!trail || trail.points.length < 2) {
      if (existing) viewer.entities.remove(existing)
      trailLine.current = null
      viewer.scene.requestRender()
      return
    }
    const groundAt = groundAtRef.current
    const positions = trail.points.map((p) => {
      const ground = trail.onGround ? groundAt?.(p.lat, p.lon) : undefined
      const height = ground !== undefined ? ground + TRAIL_LIFT_M * EXAGGERATION : p.alt * EXAGGERATION
      return Cartesian3.fromDegrees(p.lon, p.lat, height)
    })
    const line = trailLine.current
    if (existing && line) {
      line.positions = positions
      if (line.color !== trail.color) {
        line.material.color = cesiumColor(trail.color).withAlpha(0.5) as never
        line.color = trail.color
      }
    } else {
      if (existing) viewer.entities.remove(existing)
      // A thin lit line in a soft glow, like the marks it leads to.
      const material = new PolylineGlowMaterialProperty({ color: cesiumColor(trail.color).withAlpha(0.5), glowPower: 0.3 })
      const state = { positions, material, color: trail.color }
      trailLine.current = state
      viewer.entities.add({
        id: 'trail',
        polyline: { positions: new CallbackProperty(() => state.positions, false), width: 3, material, arcType: ArcType.NONE, ...NO_DEPTH_TEST },
      })
    }
    viewer.scene.requestRender()
  }, [trail])

  // A stored route pointed at in the order's Route section (step 4.3c): dashed in the route's colour at its heights,
  // along each leg's geodesic, from the order's B to where it goes; gone when the pointer leaves the line.
  useEffect(() => {
    const viewer = viewerRef.current
    if (!viewer) return
    const existing = viewer.entities.getById('stored-route')
    if (existing) viewer.entities.remove(existing)
    const pts = storedRoute?.points ?? []
    if (pts.length > 1) {
      const at = (lat: number, lon: number, altM: number) => Cartesian3.fromDegrees(lon, lat, altM * EXAGGERATION)
      const positions = [
        at(pts[0].lat, pts[0].lon, pts[0].altM),
        ...pts.slice(1).flatMap((b, i) => {
          const a = pts[i]
          return alongGeodesic(a, b, 20_000).map((q) => at(q.lat, q.lon, a.altM + (b.altM - a.altM) * q.f))
        }),
      ]
      viewer.entities.add({
        id: 'stored-route',
        polyline: {
          positions,
          width: 1,
          arcType: ArcType.NONE,
          material: new PolylineDashMaterialProperty({ color: Color.fromCssColorString(OBJECTIVE_CSS), dashLength: 10 }),
          ...NO_DEPTH_TEST,
        },
      })
    }
    viewer.scene.requestRender()
  }, [storedRoute])

  // Start or end drawing with the mode; switching shape starts the draft over.
  useEffect(() => {
    if (drawing) drawer.current?.start(drawing)
    else if (drawer.current?.active) drawer.current.stop()
  }, [drawing])

  // Keys while drawing: Enter finishes a polygon, Backspace takes back a corner, Esc gives up.
  useEffect(() => {
    if (!drawing) return
    const onKey = (e: KeyboardEvent) => {
      if (e.target instanceof HTMLInputElement) return
      if (e.key === 'Enter') drawer.current?.finish()
      else if (e.key === 'Backspace') drawer.current?.undo()
      else if (e.key === 'Escape') onCancelDraw()
      else return
      e.preventDefault()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [drawing, onCancelDraw])

  // Selecting anything leaves the camera where the operator put it: no fly-to, for a zone, team, signal, point, asset
  // or track alike. The view moves only when asked (Reset, or framing an agent's proposal).

  return (
    <div className={`map${picking || drawing ? ' map--picking' : ''}`}>
      <div ref={mapRef} className="map__cesium" />
      <canvas ref={windRef} className="map__wind" />
      <canvas ref={overlayRef} className="map__overlay" />
      <div ref={ringLabelsRef} className="map__ring-labels" />
      <canvas ref={draftRef} className="map__overlay" />
      <span ref={fpsRef} className="map__fps" />
      {picking &&
        (pickWarning ? (
          // A warning, not a block: the operator may mean to send it there.
          <p className="map__hint">
            <span className="map__hint-error">{pickWarning}</span> · click to send anyway · <kbd>Esc</kbd> to cancel
          </p>
        ) : (
          <p className="map__hint">
            {pickPrompt} · <kbd>Esc</kbd> to cancel
          </p>
        ))}
      {!picking && pickPrompt && (
        <p className="map__hint">
          {pickPrompt} · <kbd>Esc</kbd> to cancel
        </p>
      )}
      {/* Drawing a zone: the draft's own panel carries the shape picker, the coordinates and the
          hint, so there is nothing left for the hint pill to say. */}
      {drawing && draft && (
        <ZoneDraftPanel
          draft={draft}
          onShape={onDrawShape}
          onSetNode={(i, lat, lon) => drawer.current?.setNode(i, lat, lon)}
          onInsertAfter={(i) => drawer.current?.insertNodeAfter(i)}
          onRemove={(i) => drawer.current?.removeNode(i)}
          onSelect={(i) => drawer.current?.select(i)}
          onSetRadius={(m) => drawer.current?.setRadius(m)}
          onFinish={() => drawer.current?.finish()}
          onCancel={onCancelDraw}
        />
      )}
    </div>
  )
}

/**
 * The zone a point picked for an asset would break, judged as the asset will find it: zones in force when it gets
 * there, at the height it flies, cruising straight from where it is. For a team, or an asset not known, now and
 * any height.
 */
function pickConflict(
  l: { zones: Zone[]; assets: Asset[]; time: number; pickFor?: { assetId: string; startAt?: number } | null },
  lat: number,
  lon: number,
): string | null {
  const a = l.pickFor ? l.assets.find((x) => x.id === l.pickFor!.assetId) : undefined
  const leave = Math.max(l.time, l.pickFor?.startAt ?? l.time)
  if (!a) return objectiveConflict(l.zones, lat, lon, leave)
  const knots = a.speed > 1 ? a.speed : vehicleOf(a).cruiseKnots
  const arrive = leave + metresBetween(a.lat, a.lon, lat, lon) / Math.max(1, knots * KNOT_MS)
  return objectiveConflict(l.zones, lat, lon, arrive, a.alt)
}
