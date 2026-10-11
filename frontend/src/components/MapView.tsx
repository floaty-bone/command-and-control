import '../cesium-setup'
import {
  ArcType,
  ClassificationType,
  BoundingSphere,
  Camera,
  Cartesian2,
  Cartesian3,
  Cartographic,
  Color,
  ColorMaterialProperty,
  DirectionalLight,
  type Entity,
  HeadingPitchRange,
  HeadingPitchRoll,
  TerrainProvider,
  WebMercatorTilingScheme,
  EllipsoidalOccluder,
  Ellipsoid,
  GroundPrimitive,
  HeightReference,
  type ImageryProvider,
  Ion,
  LabelStyle,
  Math as CesiumMath,
  NearFarScalar,
  CatmullRomSpline,
  PolygonHierarchy,
  PolylineDashMaterialProperty,
  Rectangle,
  SceneTransforms,
  ScreenSpaceEventHandler,
  ScreenSpaceEventType,
  Transforms,
  UrlTemplateImageryProvider,
  VerticalOrigin,
  Viewer,
} from 'cesium'
import 'cesium/Build/Cesium/Widgets/widgets.css'
import { useEffect, useImperativeHandle, useRef, useState, type Ref } from 'react'
import { isActive as isAlertActive, worstLevel, type Alert, type AlertLevel } from '../data/alerts'
import type { Asset } from '../data/assets'
import { isAirborne } from '../data/contacts'
import { isStale, type Track } from '../data/tracks'
import { areaKm2, contains, objectiveConflict, outline, ZONE_KIND_LABEL, type LatLon, type Zone, type ZoneKind, type ZoneShape } from '../data/zones'
import { advance, metresBetween } from '../data/geo'
import { destination, isActive, TASK_DEFS, TASK_STATUS_LABEL, type Task } from '../data/tasks'
import { MarkerOverlay, type ProjectedMarker, type ProjectedTrack } from '../lib/MarkerOverlay'
import { setCursor } from '../lib/cursorStore'
import { getBasemap, type MapStyle, type TileLayer } from '../map/basemap'
import { warmTileCache } from '../map/prefetch'
import { streetsProvider } from '../map/WorkerImageryProvider'
import { TerrariumTerrainProvider } from '../map/TerrariumTerrainProvider'
import { ZoneDrawer, type DrawShape, type DrawStatus } from '../map/ZoneDrawer'
import { groundPick, type GroundHeight } from '../map/groundPick'
import { ALERT_COLOR, DISPOSITION_COLOR } from '../lib/tokens'
import './MapView.css'

export interface MapHandle {
  zoomIn: () => void
  zoomOut: () => void
  reset: () => void
}

interface Props {
  assets: Asset[]
  tasks: Task[]
  tracks: Track[]
  zones: Zone[]
  /** Active ones colour the zone they're about. */
  alerts: Alert[]
  /** Simulation clock, for which tracks have gone stale. */
  time: number
  selectedId: string | null
  onSelect: (id: string | null) => void
  /** While true a click picks an objective on the ground instead of selecting an asset. */
  picking: boolean
  /** The hint shown while picking, naming the order and the asset ("Click where ALPHA-1 should go"). */
  pickPrompt: string
  onPickObjective: (lat: number, lon: number) => void
  /** While set, clicks draw a zone of this shape instead of selecting. */
  drawing: DrawShape | null
  onDrawShape: (shape: DrawShape) => void
  onDrawn: (shape: ZoneShape) => void
  onCancelDraw: () => void
  mapStyle: MapStyle
  ref?: Ref<MapHandle>
}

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
/** Ambient-occlusion steps per direction while the camera is still (see the AO setup below). */
const AO_STEPS = 16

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
const basemap = getBasemap()

/**
 * Per-pixel noise for the ambient-occlusion stage, which rotates each pixel's first sampling
 * direction by this value. Its shader tiles the texture every 255 px (`randomTextureSize`), so
 * that is the size to make it; without it the whole frame marches in lockstep and the occlusion
 * comes out in visible fans instead of a smooth gradient.
 */
function noiseTexture() {
  const size = 255
  const canvas = document.createElement('canvas')
  canvas.width = canvas.height = size
  const ctx = canvas.getContext('2d')!
  const image = ctx.createImageData(size, size)
  for (let i = 0; i < image.data.length; i += 4) {
    image.data[i] = Math.random() * 255 // only the red channel is read
    image.data[i + 3] = 255
  }
  ctx.putImageData(image, 0, 0)
  return canvas
}
/** A 0xRRGGBB token as a Cesium colour. */
const cesiumColor = (hex: number) => Color.fromBytes((hex >> 16) & 255, (hex >> 8) & 255, hex & 255)

Camera.DEFAULT_VIEW_RECTANGLE = HOME
Camera.DEFAULT_VIEW_FACTOR = 0
Ion.defaultAccessToken = ''

export default function MapView({
  assets,
  tasks,
  tracks,
  zones,
  alerts,
  time,
  selectedId,
  onSelect,
  picking,
  pickPrompt,
  onPickObjective,
  drawing,
  onDrawShape,
  onDrawn,
  onCancelDraw,
  mapStyle,
  ref,
}: Props) {
  const mapRef = useRef<HTMLDivElement>(null)
  const overlayRef = useRef<HTMLCanvasElement>(null)
  const viewerRef = useRef<Viewer | null>(null)
  const drawOverlay = useRef<(() => void) | null>(null)
  const drawer = useRef<ZoneDrawer | null>(null)
  const [drawStatus, setDrawStatus] = useState<DrawStatus | null>(null)
  // While choosing an objective: the zone rule the point under the cursor would break, if any.
  const [pickWarning, setPickWarning] = useState<string | null>(null)

  // Latest props for the render loop and event handlers, without re-creating the viewer.
  const live = useRef({ assets, tasks, tracks, zones, alerts, time, selectedId, onSelect, picking, onPickObjective, drawing, onDrawn })
  const syncAltitude = useRef<(() => void) | null>(null)
  // MapView re-renders for reasons that have nothing to do with the map — a panel being dragged
  // re-renders App on every pointermove, and this effect has no dependency list because
  // `onSelect` must always be current. Without this guard each of those renders re-synced every
  // entity and requested a full globe render (AO + FXAA + MSAA at supersampled resolution) for a
  // scene that had not changed, i.e. a hundred full redraws a second while resizing a panel.
  const synced = useRef<{ assets: Asset[]; tasks: Task[]; tracks: Track[]; zones: Zone[]; selectedId: string | null } | null>(null)
  useEffect(() => {
    live.current = { assets, tasks, tracks, zones, alerts, time, selectedId, onSelect, picking, onPickObjective, drawing, onDrawn }
    const was = synced.current
    if (was?.assets === assets && was.tasks === tasks && was.tracks === tracks && was.zones === zones && was.selectedId === selectedId) return
    synced.current = { assets, tasks, tracks, zones, selectedId }
    // The fleet moved or the selection changed: only the marker layer needs redrawing. Heights
    // first, so the redraw places markers on this tick's terrain rather than the last one's.
    syncAltitude.current?.()
    drawOverlay.current?.()
  })

  useImperativeHandle(ref, () => ({
    zoomIn: () => viewerRef.current?.camera.zoomIn(viewerRef.current.camera.positionCartographic.height * 0.4),
    zoomOut: () => viewerRef.current?.camera.zoomOut(viewerRef.current.camera.positionCartographic.height * 0.6),
    reset: () => viewerRef.current?.camera.flyTo({ ...HOME_VIEW, duration: 1.2 }),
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
      // Render at the display's native pixel density rather than the browser's recommendation,
      // then supersample on top of it (viewer.resolutionScale below).
      useBrowserRecommendedResolution: false,
      // 4x, not 8x: with the supersampling below already resolving edges a second time, the
      // extra four samples were paying full bandwidth for a difference that does not survive
      // the downscale.
      msaaSamples: 4,
      // Nothing on the map is translucent: skip the OIT buffers and passes.
      orderIndependentTranslucency: false,
      // Cesium draws into its own MSAA framebuffer; a multisampled canvas would only add a second resolve.
      contextOptions: { webgl: { antialias: false } },
    })
    viewerRef.current = viewer
    const { scene, camera } = viewer

    // --- Image quality -----------------------------------------------------
    // Supersampling. MSAA only antialiases geometry *edges*; everything inside a triangle — the
    // imagery, the hillshade, the ridge detail — is still shaded once per output pixel, and on a
    // 1x display that single sample per pixel is what reads as "not quite crisp". resolutionScale
    // multiplies devicePixelRatio, so this renders the scene larger and lets the browser filter it
    // down, which samples the interiors too.
    //
    // 1.25, clamped against devicePixelRatio: this is the single most expensive setting on the
    // page, a multiplier on every other per-pixel cost including the AO pass below by the same
    // factor on top of its own (1.25 runs 1.56x the fragments of the untouched baseline; a flat
    // 1.5 runs 2.25x). The clamp is the free part — a Retina/HiDPI panel already supersamples by
    // virtue of its own pixel density, so forcing the same multiplier there on top buys no extra
    // sharpness for real cost. Below 2x device pixel density it still renders the full 1.25x.
    viewer.resolutionScale = Math.max(1, Math.min(1.25, 2 / window.devicePixelRatio))
    // Horizon-based ambient occlusion. The globe is deliberately lit flat (see below), which
    // leaves the terrain with no shading cue at all beyond the hillshade baked into the tiles —
    // and a baked hillshade is a picture of depth, not depth, so the relief reads as a flat map
    // seen at an angle rather than as ground with volume. AO darkens where the geometry itself
    // encloses a point, so valley floors, gully walls and the ground right around each asset sit
    // down into shadow from any camera angle. Its sampling radius scales with sqrt(eye distance),
    // so the defaults hold from a few metres up to the whole-range view.
    // On by default, but made explicit: a post-process pass over the resolved frame that cleans
    // up what MSAA can't — shader aliasing on the hillshade/AO and sub-pixel shimmer on the thin
    // altitude/trajectory lines, on top of the geometry-edge AA MSAA already provides above.
    scene.postProcessStages.fxaa.enabled = true
    const ao = scene.postProcessStages.ambientOcclusion
    ao.enabled = true
    ao.uniforms.randomTexture = noiseTexture()
    // Cesium's defaults (8 directions x 32 steps) are 256 depth taps per pixel, which is a
    // film-quality setting and was most of the frame time on its own. Halving both is a quarter
    // of the work for far less than a quarter of the quality, because the per-pixel random
    // rotation above already hides the banding that coarse sampling would otherwise show —
    // that is the whole point of the noise texture, and it is what makes 4 x 16 viable.
    //
    // These two are the first dial to turn if the frame rate still needs room.
    ao.uniforms.directionCount = 4
    ao.uniforms.stepCount = AO_STEPS
    // Held under the default 3.0 on purpose: the terrain is already vertically exaggerated, so
    // every gully is deeper than it really is and full strength would read as grime rather than
    // shape. This is the one number worth taste-testing — raise it for more bite, and set
    // `ao.uniforms.ambientOcclusionOnly = true` to see the occlusion on its own while tuning.
    ao.uniforms.intensity = 2.0

    // Render at most 60 fps, whatever the display's refresh rate, to keep the GPU cool.
    // (Cesium's targetFrameRate drops frames on 60 Hz screens: vsync jitter makes some
    // frames arrive a hair under 1/60 s.) The 1 ms slack absorbs that jitter, and
    // scheduling against `next` keeps an even 60 on 120 and 144 Hz screens too.
    const FRAME_MS = 1000 / 60
    let next = 0
    let raf = requestAnimationFrame(function loop(t) {
      raf = requestAnimationFrame(loop)
      if (t < next - 1) return
      next = Math.max(next, t - FRAME_MS) + FRAME_MS
      // No viewer.resize() here: it reads clientWidth/clientHeight, so calling it every frame
      // forces a layout flush 60 times a second. The ResizeObserver below already catches every
      // size change, which is the only thing resize() reacts to.
      viewer.render()
    })

    // True near-black, not the app's panel grey: a flat horizon cut into the same grey the UI
    // sits on read as murky, not crisp. The darker space behind it gives the atmosphere glow
    // below something to actually contrast against.
    scene.backgroundColor = Color.fromCssColorString('#050507')
    scene.globe.baseColor = Color.fromCssColorString('#2c2c2e')
    // A horizon glow instead of the globe cutting straight to flat space — without it there's no
    // falloff cue at all for "this is where the ground ends". Desaturated and dimmed well off
    // Cesium's default bright daytime blue so it reads as a dark, moody rim rather than a sky.
    scene.globe.showGroundAtmosphere = true
    scene.globe.atmosphereHueShift = -0.04
    scene.globe.atmosphereSaturationShift = -0.72
    scene.globe.atmosphereBrightnessShift = -0.42
    if (scene.skyAtmosphere) {
      scene.skyAtmosphere.show = true
      scene.skyAtmosphere.hueShift = -0.04
      scene.skyAtmosphere.saturationShift = -0.72
      scene.skyAtmosphere.brightnessShift = -0.42
    }
    if (scene.skyBox) scene.skyBox.show = false // no starfield — stick with the flat space color above
    if (scene.sun) scene.sun.show = false // no literal sun disc; the camera-following light stands in
    if (scene.moon) scene.moon.show = false
    // Off for good, not just as of this commit: HeightmapTessellator — the function that actually
    // builds the terrain mesh for heightmap-encoded data like Terrarium — never computes vertex
    // normals at all, in any configuration. There is no "enable lighting properly" path for this
    // terrain pipeline short of switching to an entirely different (quantized-mesh) data format;
    // enableLighting=true can only ever force GlobeFS's day/night branch (clamp(diffuse * 5.0 +
    // 0.3, 0, 1) against the *ellipsoid* normal, not the terrain's), which is the hardcoded
    // terminator/black-side bug earlier commits on this file fixed by turning this off. Shape
    // comes from the baked hillshade (relief.ts) and the AO pass below instead.
    scene.globe.enableLighting = false
    scene.globe.dynamicAtmosphereLighting = false
    scene.verticalExaggeration = EXAGGERATION
    const terrain = basemap?.terrain
      ? new TerrariumTerrainProvider(basemap.terrain.tileUrl, basemap.terrain.maxZoom, basemap.terrain.credit)
      : null
    if (terrain) scene.terrainProvider = terrain as unknown as TerrainProvider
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
    // The warm/cool split against the atmosphere's blue-grey horizon tint is what keeps it from
    // reading as flat even where this light and the AO pass agree.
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

    let moving = false
    // While the camera is moving (a zoom or a pan) every frame pays for the whole pipeline: the AO
    // pass, plus terrain at full detail. Neither is readable mid-motion, so the AO takes no samples
    // and the tile error is relaxed until the camera has been still for a moment, which is what
    // makes zooming into a busy area stay fluid. Both come back (and the globe is redrawn) afterwards.
    //
    // Zero steps, never `ao.enabled = false`: disabling a stage makes Cesium destroy the texture
    // it built from the noise canvas, and re-enabling only queues a new one for the frame after.
    // Disabled again in between (a fly-to starting just as the settle timer fires, which is what
    // clicking a zone does), it destroys the same texture twice and rendering stops with "This
    // object was destroyed". With no steps the shader samples nothing and outputs no occlusion.
    let settleTimer: ReturnType<typeof setTimeout> | undefined
    const setQuality = (full: boolean) => {
      ao.uniforms.stepCount = full ? AO_STEPS : 0
      scene.globe.maximumScreenSpaceError = full ? 2 : 4
      if (full) scene.requestRender()
    }
    camera.moveStart.addEventListener(() => {
      moving = true
      clearTimeout(settleTimer)
      setQuality(false)
    })
    camera.moveEnd.addEventListener(() => {
      moving = false
      clearTimeout(settleTimer)
      settleTimer = setTimeout(() => setQuality(true), 250)
    })
    // Fog culls fully fogged terrain and relaxes the screen-space error with distance, so the
    // horizon stops loading at full detail every time the camera turns — that part runs whether
    // or not the haze itself is drawn. The factor is raised a little because relief costs more
    // tiles than flat ground. The haze is now drawn too (renderable, lightly): it's the aerial-
    // perspective cue that makes distant ridgelines read as *far*, fading toward the same
    // atmosphere tone the horizon glow above uses, instead of staying full-contrast all the way
    // to the edge of the view and looking flat regardless of camera angle.
    scene.fog.enabled = true
    scene.fog.renderable = true
    scene.fog.density = 1.5e-4
    scene.fog.minimumBrightness = 0.0
    scene.fog.screenSpaceErrorFactor = 4
    camera.setView(HOME_VIEW)

    drawer.current = new ZoneDrawer(viewer, groundAt, setDrawStatus, (shape) => live.current.onDrawn(shape))

    // --- Three.js overlay -------------------------------------------------
    const overlay = new MarkerOverlay(overlayRef.current!)
    const resize = () => {
      const { clientWidth: w, clientHeight: h } = mapRef.current!
      viewer.resize()
      overlay.resize(w, h)
      scene.requestRender()
    }
    resize()
    const observer = new ResizeObserver(resize)
    observer.observe(mapRef.current!)

    // The globe is drawn with verticalExaggeration, which Cesium bakes into the terrain meshes
    // but not into entities, so every asset height needs the same scaling or it sinks into the
    // ground. (groundAt already comes back exaggerated, like the mesh.)
    const drawHeight = (metres: number) => metres * EXAGGERATION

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
        const signature = `${a.lon} ${a.lat} ${height} ${a.heading} ${a.disposition} ${surface}`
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
    const t0 = performance.now()
    const draw = () => {
      const { assets, selectedId } = live.current
      occluder.cameraPosition = camera.positionWC
      const items: ProjectedMarker[] = []
      projected = []
      for (const a of assets) {
        const pos = Cartesian3.fromDegrees(a.lon, a.lat, heightOf(a), Ellipsoid.WGS84, scratch)
        if (!occluder.isPointVisible(pos)) continue
        const win = SceneTransforms.worldToWindowCoordinates(scene, pos, winScratch)
        if (!win) continue
        boundsScratch.center = pos
        boundsScratch.radius = 0
        const metersPerPixel = camera.getPixelSize(
          boundsScratch,
          scene.drawingBufferWidth,
          scene.drawingBufferHeight,
        )
        items.push({
          id: a.id,
          x: win.x,
          y: win.y,
          heading: a.heading,
          color: DISPOSITION_COLOR[a.disposition],
          selected: a.id === selectedId,
          rangePx: metersPerPixel > 0 ? a.sensorRange / metersPerPixel : 0,
        })
        projected.push({ id: a.id, x: win.x, y: win.y })
      }
      const trackItems: ProjectedTrack[] = []
      for (const t of live.current.tracks) {
        const pos = Cartesian3.fromDegrees(t.lon, t.lat, trackHeights.get(t.id) ?? drawHeight(t.alt), Ellipsoid.WGS84, scratch)
        if (!occluder.isPointVisible(pos)) continue
        const win = SceneTransforms.worldToWindowCoordinates(scene, pos, winScratch)
        if (!win) continue
        trackItems.push({
          id: t.id,
          x: win.x,
          y: win.y,
          heading: t.heading,
          moving: t.speed > 0,
          disposition: t.disposition,
          stale: isStale(t, live.current.time),
          selected: t.id === selectedId,
        })
        projected.push({ id: t.id, x: win.x, y: win.y })
      }
      const time = (performance.now() - t0) / 1000
      overlay.update(items, time)
      overlay.updateTracks(trackItems, time)
      overlay.render()
    }
    drawOverlay.current = draw

    // --- Planned trajectory (Alpha-1) --------------------------------------
    // A route from Alpha-1's start, down out of the High Atlas to Marrakech
    // (~65 km), following the valley road's bends rather than a straight
    // shot. A handful of hand-picked anchors sketch that shape; they're far
    // too sparse and uneven to draw directly (visible elbows, uneven speed),
    // so a spline through them is resampled into waypoints ~1 km apart, and
    // that *resampled* point set is what actually gets splined into the
    // drawn curve and sampled again every ~100 m for the polyline — dense
    // enough to read as one smooth curve, not a faceted line. It's flown at
    // a constant height above the ground (not a fixed MSL altitude), so the
    // line should drop with the terrain as it descends from the mountains.
    const haversineMeters = (lat1: number, lon1: number, lat2: number, lon2: number) => {
      const M_PER_DEG = 111_320
      const dLat = (lat2 - lat1) * M_PER_DEG
      const dLon = (lon2 - lon1) * M_PER_DEG * Math.cos((((lat1 + lat2) / 2) * Math.PI) / 180)
      return Math.hypot(dLat, dLon)
    }
    /** Builds a Catmull-Rom spline through lat/lon points, chord-length parameterized. */
    const splineThrough = (points: { lat: number; lon: number }[]) => {
      const times = [0]
      for (let i = 1; i < points.length; i++) {
        times.push(times[i - 1] + haversineMeters(points[i - 1].lat, points[i - 1].lon, points[i].lat, points[i].lon))
      }
      return {
        spline: new CatmullRomSpline({ points: points.map((p) => new Cartesian3(p.lon, p.lat, 0)), times }),
        length: times[times.length - 1],
      }
    }
    const a1Start = live.current.assets.find((a) => a.id === 'a1')
    let trajectoryLine: ReturnType<typeof viewer.entities.add> | null = null
    const MARRAKECH = { lat: 31.6258, lon: -7.9891 }
    const MARRAKECH_GROUND_M = 466 // true metres; the plain Marrakech sits on
    /** Resamples the loose, hand-picked route shape into waypoints ~1 km apart, then splines through those. */
    const buildTrajectoryRoute = (start: { lat: number; lon: number }) => {
      // Loose shape of the valley road: Imlil, Asni, Tahannaout, then out onto the plain.
      const routeShape = [
        start,
        { lat: 31.095, lon: -7.93 },
        { lat: 31.139, lon: -7.913 },
        { lat: 31.263, lon: -7.973 },
        { lat: 31.347, lon: -7.953 },
        { lat: 31.47, lon: -7.95 },
        { lat: 31.57, lon: -7.96 },
        MARRAKECH,
      ]
      const shape = splineThrough(routeShape)
      const ANCHOR_SPACING_M = 1000
      const anchorCount = Math.round(shape.length / ANCHOR_SPACING_M)
      const scratch1 = new Cartesian3()
      const anchors: { lat: number; lon: number }[] = []
      for (let i = 0; i <= anchorCount; i++) {
        const { x: lon, y: lat } = shape.spline.evaluate((i / anchorCount) * shape.length, scratch1)
        anchors.push({ lat, lon })
      }
      return splineThrough(anchors)
    }
    const trajectoryRoute = a1Start ? buildTrajectoryRoute(a1Start) : null
    // Fine enough that the drawn chords disappear into the curve at any reasonable zoom. 100 m,
    // not 25: the route's tightest bend has a radius of kilometres, so at 25 m each chord deviated
    // from the curve by well under a millimetre of ground — invisible at every zoom, while the
    // polyline carried four times the vertices (and, at 2.5 px wide, four times the expanded quads
    // the polyline shader has to run over the whole 65 km).
    const TRAJECTORY_SPACING_M = 100
    const trajectorySampleCount = trajectoryRoute ? Math.round(trajectoryRoute.length / TRAJECTORY_SPACING_M) : 0
    const trajectoryScratch = new Cartesian3()
    // The route's shape and clearance only depend on Alpha-1's fixed start point, not on how the
    // fleet moves — recomputing every tick just re-samples the same (or, before the terrain tile
    // under the start point has streamed in, a fallback-vs-real) height and redraws the line,
    // which is what read as it flickering/popping. Settle on a height once real terrain is
    // available, then leave the line alone.
    let trajectorySettled = false
    const syncTrajectory = () => {
      if (!a1Start || !trajectoryRoute || trajectorySettled) return
      const startGround = groundAt(a1Start.lat, a1Start.lon)
      const startGroundTrue = startGround !== undefined ? startGround / EXAGGERATION : 3000
      trajectorySettled = startGround !== undefined
      const clearanceTrue = a1Start.alt - startGroundTrue
      const positions: Cartesian3[] = []
      for (let i = 0; i <= trajectorySampleCount; i++) {
        const frac = i / trajectorySampleCount
        const s = frac * trajectoryRoute.length
        const { x: lon, y: lat } = trajectoryRoute.spline.evaluate(s, trajectoryScratch)
        const groundTrue = startGroundTrue + (MARRAKECH_GROUND_M - startGroundTrue) * frac
        positions.push(Cartesian3.fromDegrees(lon, lat, drawHeight(groundTrue + clearanceTrue)))
      }
      const color = cesiumColor(DISPOSITION_COLOR[a1Start.disposition])
      if (!trajectoryLine) {
        trajectoryLine = viewer.entities.add({
          id: 'trajectory-a1',
          polyline: {
            positions,
            // Hairline, like the trajectory traces in flight-tracker apps: MSAA + FXAA keep a
            // ~1 px line clean, and anything thicker starts to read as a ribbon over the terrain.
            width: 1.2,
            // A plain solid fill, not PolylineOutlineMaterialProperty: that material paints the
            // line (and its outline) from a small procedural texture stretched along its length,
            // which is exactly what was showing up as visible square "pixels" — texels, really —
            // once the line ran for tens of kilometres. A flat color has nothing to stretch.
            material: new ColorMaterialProperty(color),
            arcType: ArcType.NONE,
            clampToGround: false,
            // Never let depth-sort haze or z-fight it into a soft/dashed look at range — same
            // trick as the altitude labels, kept crisp from close-up to the full 65 km overview.
            disableDepthTestDistance: Number.POSITIVE_INFINITY,
          },
        })
      } else if (trajectoryLine.polyline) {
        trajectoryLine.polyline.positions = positions as never
      }
    }

    // --- Tasks --------------------------------------------------------------
    // Each live order draws as a stake standing on the objective, labelled with the task and the
    // stage of its acknowledgement handshake, and a dashed leg from the assignee to it. Together
    // they answer the question the task list can't: where, on this ground, is it being sent.
    const OBJECTIVE_COLOR = Color.fromCssColorString('#0a84ff')
    const STAKE_M = 400 // true metres of stake above the objective, enough to clear local relief
    const taskEntities = new Map<string, { stake: Entity; label: Entity; leg: Entity | null; signature: string; epoch?: number }>()
    // Bumped whenever the globe finishes loading tiles, i.e. whenever heights may have changed.
    // A static shape on the terrain (an orbit ring) is rebuilt only then, not on every tick.
    let terrainEpoch = 0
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
          const text = `${task.name} · Search ${Math.round((task.progress ?? 0) * 100)}%
${TASK_STATUS_LABEL[task.status]}`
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
                disableDepthTestDistance: Number.POSITIVE_INFINITY,
              },
            })
            const label = viewer.entities.add({
              id: `objective-label-${task.id}`,
              position: labelAt,
              label: {
                text,
                font: '11px monospace',
                style: LabelStyle.FILL_AND_OUTLINE,
                outlineWidth: 2,
                outlineColor: Color.fromCssColorString('#000000').withAlpha(0.8),
                fillColor: Color.fromCssColorString('#e5e5ea'),
                verticalOrigin: VerticalOrigin.BOTTOM,
                pixelOffset: new Cartesian2(0, -6),
                disableDepthTestDistance: Number.POSITIVE_INFINITY,
                scaleByDistance: new NearFarScalar(1.0e3, 1.0, 5.0e5, 0.4),
              },
            })
            taskEntities.set(task.id, { stake, label, leg: null, signature })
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
          const text = `${task.name} · Orbit
${TASK_STATUS_LABEL[task.status]}`
          if (!existing) {
            const stake = viewer.entities.add({
              id: `objective-${task.id}`,
              polyline: {
                positions: ring,
                width: 2,
                arcType: ArcType.NONE,
                material: new ColorMaterialProperty(OBJECTIVE_COLOR),
                disableDepthTestDistance: Number.POSITIVE_INFINITY,
              },
            })
            const label = viewer.entities.add({
              id: `objective-label-${task.id}`,
              position: ring[0],
              label: {
                text,
                font: '11px monospace',
                style: LabelStyle.FILL_AND_OUTLINE,
                outlineWidth: 2,
                outlineColor: Color.fromCssColorString('#000000').withAlpha(0.8),
                fillColor: Color.fromCssColorString('#e5e5ea'),
                verticalOrigin: VerticalOrigin.BOTTOM,
                pixelOffset: new Cartesian2(0, -6),
                disableDepthTestDistance: Number.POSITIVE_INFINITY,
                scaleByDistance: new NearFarScalar(1.0e3, 1.0, 5.0e5, 0.4),
              },
            })
            taskEntities.set(task.id, { stake, label, leg: null, signature, epoch: terrainEpoch })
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
        // Signed so an unchanged task costs nothing: writing positions back rebuilds the
        // polyline's buffers, and the objective itself never moves once placed.
        const signature = `${asset.lon} ${asset.lat} ${heightOf(asset)} ${task.status} ${objectiveGround} ${to.lat} ${to.lon}`
        const existing = taskEntities.get(task.id)
        if (existing?.signature === signature) continue
        changed = true

        const base = objectiveGround ?? grounds.get(asset.id) ?? drawHeight(asset.alt)
        const foot = Cartesian3.fromDegrees(to.lon, to.lat, base)
        const head = Cartesian3.fromDegrees(to.lon, to.lat, base + drawHeight(STAKE_M))
        const from = Cartesian3.fromDegrees(asset.lon, asset.lat, heightOf(asset))
        const text = `${task.name} · ${TASK_DEFS[task.spec.type].label}
${TASK_STATUS_LABEL[task.status]}`

        if (!existing) {
          const stake = viewer.entities.add({
            id: `objective-${task.id}`,
            polyline: {
              positions: [foot, head],
              width: 2,
              material: new ColorMaterialProperty(OBJECTIVE_COLOR),
              disableDepthTestDistance: Number.POSITIVE_INFINITY,
            },
          })
          const label = viewer.entities.add({
            id: `objective-label-${task.id}`,
            position: head,
            label: {
              text,
              font: '11px monospace',
              style: LabelStyle.FILL_AND_OUTLINE,
              outlineWidth: 2,
              outlineColor: Color.fromCssColorString('#000000').withAlpha(0.8),
              fillColor: Color.fromCssColorString('#e5e5ea'),
              verticalOrigin: VerticalOrigin.BOTTOM,
              pixelOffset: new Cartesian2(0, -6),
              disableDepthTestDistance: Number.POSITIVE_INFINITY,
              scaleByDistance: new NearFarScalar(1.0e3, 1.0, 5.0e5, 0.4),
            },
          })
          // Dashed, so the leg reads as intent rather than as a path already flown — the solid
          // line on the map is Alpha-1's planned trajectory, and the two must not be confused.
          const leg = viewer.entities.add({
            id: `objective-leg-${task.id}`,
            polyline: {
              positions: [from, head],
              width: 1.5,
              material: new PolylineDashMaterialProperty({
                color: OBJECTIVE_COLOR.withAlpha(0.8),
                dashLength: 10,
              }),
              arcType: ArcType.NONE,
              disableDepthTestDistance: Number.POSITIVE_INFINITY,
            },
          })
          taskEntities.set(task.id, { stake, label, leg, signature })
          continue
        }
        if (existing.stake.polyline) existing.stake.polyline.positions = [foot, head] as never
        if (existing.leg?.polyline) existing.leg.polyline.positions = [from, head] as never
        existing.label.position = head as never
        if (existing.label.label) existing.label.label.text = text as never
        existing.signature = signature
      }
      for (const [id, e] of taskEntities) {
        if (seen.has(id)) continue
        viewer.entities.remove(e.stake)
        viewer.entities.remove(e.label)
        if (e.leg) viewer.entities.remove(e.leg)
        taskEntities.delete(id)
        changed = true
      }
      return changed
    }

    // --- Zones ---------------------------------------------------------------
    // Zones are context, not subject, so they're drawn in quiet white and told apart by line style
    // alone (see docs/ZONES_PLAN.md): every strong colour on this map already means a disposition.
    //
    // The outline is an ordinary polyline sampled every ~40 m and lifted just off the terrain, with
    // depth testing off like the trajectory and task legs, so it reads through ridges rather than
    // vanishing behind them. Cesium's ground-clamped polylines were the obvious tool but never drew
    // here (with this terrain provider and vertical exaggeration they came up empty), and sampling
    // the terrain is something this file already does for every asset. The fill is a ground-clamped
    // polygon, which does work, but only once Cesium's terrain-height table has loaded: entities
    // added before then were never picked up again.
    const ZONE_LINE = Color.fromCssColorString('#f5f5f7').withAlpha(0.9)
    const ZONE_LIFT_M = 8 // true metres above the sampled ground, clear of z-fighting with it
    const zoneStyle: Record<ZoneKind, { fill: number; dashLength?: number; dashPattern?: number }> = {
      // No fill on keep-in: it's usually the whole area of operations, and filling it would grey
      // out everything that matters.
      keepIn: { fill: 0 },
      keepOut: { fill: 0.1, dashLength: 16 },
      watch: { fill: 0.06, dashLength: 8, dashPattern: 0b0011001100110011 },
      loiter: { fill: 0.06, dashLength: 32, dashPattern: 0b0000111111111111 },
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
    }
    scene.globe.tileLoadProgressEvent.addEventListener(onTiles)
    const zoneEntities = new Map<
      string,
      {
        fill: Entity | null
        line: Entity
        label: Entity
        zone: Zone
        points: LatLon[]
        heights: number[]
        filled: boolean
        level: AlertLevel | null
        selected: boolean
      }
    >()
    /**
     * Returns whether anything was drawn differently. Zones are immutable, so a changed zone is a
     * new object; an unchanged one is only touched when the terrain under it has refined, or once
     * when fills become possible.
     */
    const syncZones = () => {
      const seen = new Set<string>()
      let changed = false
      const resample = terrainDirty
      terrainDirty = false
      // A zone with an active alert takes that alert's colour (the worst, if several), and a
      // heavier line: the only time a zone asks to be looked at. No pulse for a Warning, unlike
      // the plan: the globe renders on demand, and a pulse would mean redrawing all of it, AO and
      // supersampling included, every frame for as long as the breach lasts.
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
        const same =
          existing?.zone === zone && existing.filled === wantsFill && existing.level === level && existing.selected === selected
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
          // Only the ground moved: swap the positions, leave the fill and the style alone.
          existing.line.polyline!.positions = ring as never
          existing.label.position = ring[top] as never
          existing.heights = heights
          changed = true
          continue
        }
        if (existing) {
          for (const e of [existing.fill, existing.line, existing.label]) if (e) viewer.entities.remove(e)
        }
        changed = true

        const line = level ? Color.fromCssColorString(ALERT_COLOR[level]) : ZONE_LINE
        const fillAlpha = selected ? Math.max(style.fill, 0.05) + 0.08 : style.fill
        let fill: Entity | null = null
        if (groundReady && fillAlpha > 0) {
          // The fill needs only the shape's corners (a circle gets a coarse ring): triangulating
          // the dense outline made every rebuild expensive and bought nothing.
          const corners = 'polygon' in zone.shape ? zone.shape.polygon : outline(zone, 40, 72).slice(0, -1)
          fill = viewer.entities.add({
            polygon: {
              hierarchy: new PolygonHierarchy(corners.map((p) => Cartesian3.fromDegrees(p.lon, p.lat))),
              material: new ColorMaterialProperty(line.withAlpha(level ? Math.max(fillAlpha, 0.12) : fillAlpha)),
              classificationType: ClassificationType.TERRAIN,
            },
          })
        }
        const lineEntity = viewer.entities.add({
          polyline: {
            positions: ring,
            width: (level ? 1.75 : 1) + (selected ? 1 : 0),
            arcType: ArcType.NONE,
            material: style.dashLength
              ? new PolylineDashMaterialProperty({
                  color: line,
                  dashLength: style.dashLength,
                  ...(style.dashPattern !== undefined && { dashPattern: style.dashPattern }),
                })
              : new ColorMaterialProperty(line),
            disableDepthTestDistance: Number.POSITIVE_INFINITY,
          },
        })
        // The label hangs off the outline's northernmost sample, at that sample's height: a label
        // at the centre of a large zone lands on whatever it contains (for AO, the whole fleet),
        // while the top edge is reliably clear, and in the same place relative to every zone.
        const label = viewer.entities.add({
          position: ring[top],
          label: {
            text: `${zone.name} · ${ZONE_KIND_LABEL[zone.kind]}`,
            font: '11px monospace',
            style: LabelStyle.FILL_AND_OUTLINE,
            outlineWidth: 2,
            outlineColor: Color.fromCssColorString('#000000').withAlpha(0.8),
            fillColor: line,
            verticalOrigin: VerticalOrigin.BOTTOM,
            pixelOffset: new Cartesian2(0, -6),
            disableDepthTestDistance: Number.POSITIVE_INFINITY,
            scaleByDistance: new NearFarScalar(1.0e3, 1.0, 5.0e5, 0.4),
          },
        })
        zoneEntities.set(zone.id, { fill, line: lineEntity, label, zone, points, heights, filled: wantsFill, level, selected })
      }
      for (const [id, z] of zoneEntities) {
        if (seen.has(id)) continue
        for (const e of [z.fill, z.line, z.label]) if (e) viewer.entities.remove(e)
        zoneEntities.delete(id)
        changed = true
      }
      return changed
    }
    GroundPrimitive.initializeTerrainHeights().then(() => {
      if (viewer.isDestroyed()) return
      groundReady = true
      if (syncZones()) scene.requestRender()
    })

    // --- Altitude poles ----------------------------------------------------
    // Real 3D entities (not screen-space): a dashed line from the ground straight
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
              width: 1.5,
              material: new PolylineDashMaterialProperty({
                color: Color.fromCssColorString('#e5e5ea').withAlpha(0.55),
                dashLength: 8,
              }),
            },
          })
          const label = viewer.entities.add({
            id: `pole-label-${a.id}`,
            position: top,
            label: {
              text: altitude,
              font: '11px monospace',
              style: LabelStyle.FILL_AND_OUTLINE,
              outlineWidth: 2,
              outlineColor: Color.fromCssColorString('#000000').withAlpha(0.8),
              fillColor: Color.fromCssColorString('#e5e5ea'),
              verticalOrigin: VerticalOrigin.BOTTOM,
              pixelOffset: new Cartesian2(0, -10),
              disableDepthTestDistance: Number.POSITIVE_INFINITY,
              scaleByDistance: new NearFarScalar(1.0e3, 1.0, 5.0e5, 0.4),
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
    const bodies = new Map<string, { entity: ReturnType<typeof viewer.entities.add>; disposition: Asset['disposition'] }>()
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
        const color = cesiumColor(DISPOSITION_COLOR[a.disposition])
        let body = bodies.get(a.id)
        if (!body) {
          const entity = viewer.entities.add({
            id: `body-${a.id}`,
            position,
            orientation,
            cylinder: {
              length: 90,
              topRadius: 0,
              bottomRadius: 26,
              material: new ColorMaterialProperty(color),
              outline: true,
              outlineColor: Color.BLACK.withAlpha(0.5),
              heightReference: HeightReference.NONE,
            },
          })
          body = { entity, disposition: a.disposition }
          bodies.set(a.id, body)
        } else {
          body.entity.position = position as never
          body.entity.orientation = orientation as never
          // Only on an actual disposition change: swapping in a new material makes Cesium rebuild the
          // cylinder's primitive, and the colour is the same one it already has on every other tick.
          if (body.disposition !== a.disposition && body.entity.cylinder) {
            body.entity.cylinder.material = new ColorMaterialProperty(color) as never
            body.disposition = a.disposition
          }
        }
      }
      for (const [id, body] of bodies) {
        if (seen.has(id)) continue
        viewer.entities.remove(body.entity)
        bodies.delete(id)
      }
    }
    resolveHeights()
    syncBodies()
    syncAltitudePoles()
    syncTrajectory()
    syncTasks()
    syncZones()
    scene.requestRender()
    syncAltitude.current = () => {
      resolveHeights()
      // Runs first and reports for itself: the task array is rebuilt every tick whether or not
      // any order actually changed, so its identity says nothing about whether a redraw is due.
      const tasksChanged = syncTasks()
      const zonesChanged = syncZones()
      // Nothing moved, no order or zone changed and nothing left the fleet: leave the frame as it is.
      if (!dirty.size && !tasksChanged && !zonesChanged && trajectorySettled && bodies.size === live.current.assets.length) return
      syncBodies()
      syncAltitudePoles()
      syncTrajectory()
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
    })

    // --- Interaction ------------------------------------------------------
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
      let best: string | null = null
      let bestD = 22
      for (const p of projected) {
        const d = Math.hypot(p.x - e.position.x, p.y - e.position.y)
        if (d < bestD) {
          best = p.id
          bestD = d
        }
      }
      // Nothing close enough on the marker layer: a click inside a zone selects the zone. The
      // smallest wins, so a zone drawn inside AO can still be picked rather than AO every time.
      if (!best) {
        const ray = camera.getPickRay(e.position)
        const hit = ray && groundPick(scene, ray, groundAt)
        if (hit) {
          const c = Cartographic.fromCartesian(hit)
          const lat = CesiumMath.toDegrees(c.latitude)
          const lon = CesiumMath.toDegrees(c.longitude)
          const under = live.current.zones.filter((z) => contains(z, lat, lon))
          under.sort((a, b) => areaKm2(a) - areaKm2(b))
          best = under[0]?.id ?? null
        }
      }
      live.current.onSelect(best)
    }, ScreenSpaceEventType.LEFT_CLICK)
    // Picking tests terrain triangles on the main thread; skip it while the camera moves
    // (a drag keeps the same ground point under the cursor anyway).
    let lastPick = 0
    handler.setInputAction((e: ScreenSpaceEventHandler.MotionEvent) => {
      const now = performance.now()
      if (moving || now - lastPick < 60) return
      lastPick = now
      const ray = camera.getPickRay(e.endPosition)
      const hit = ray && groundPick(scene, ray, groundAt)
      // The same pick drives the draft's rubber band, so drawing costs no extra terrain picks.
      if (live.current.drawing) drawer.current?.move(hit ?? null)
      if (!hit) return setCursor(null)
      const c = Cartographic.fromCartesian(hit)
      const lat = CesiumMath.toDegrees(c.latitude)
      const lon = CesiumMath.toDegrees(c.longitude)
      setCursor({ lat, lon })
      // React bails out of an unchanged string, so this only re-renders when the verdict changes.
      // Cleared whenever not picking, so the next pick never opens on the last one's warning.
      setPickWarning(live.current.picking ? objectiveConflict(live.current.zones, lat, lon) : null)
    }, ScreenSpaceEventType.MOUSE_MOVE)

    return () => {
      cancelAnimationFrame(raf)
      clearTimeout(settleTimer)
      handler.destroy()
      removePostRender()
      scene.globe.tileLoadProgressEvent.removeEventListener(onTiles)
      scene.globe.tileLoadProgressEvent.removeEventListener(refreshWatchers)
      removePostUpdate()
      removePreRender()
      drawOverlay.current = null
      syncAltitude.current = null
      drawer.current?.stop()
      drawer.current = null
      bodies.clear()
      poles.clear()
      taskEntities.clear()
      zoneEntities.clear()
      if (trajectoryLine) viewer.entities.remove(trajectoryLine)
      trajectoryLine = null
      observer.disconnect()
      overlay.dispose()
      viewer.destroy()
      viewerRef.current = null
    }
  }, [])

  // Swap the imagery for the chosen style; terrain, camera and markers stay as they are.
  useEffect(() => {
    const viewer = viewerRef.current
    const style = basemap?.styles[mapStyle]
    if (!viewer || !style) return
    const { scene, imageryLayers: layers } = viewer
    layers.removeAll(true)
    // Texture filtering is left alone on purpose: ImageryLayer only accepts NEAREST or LINEAR,
    // and for power-of-two tiles Cesium already upgrades LINEAR to LINEAR_MIPMAP_LINEAR with
    // anisotropic filtering internally, so mipmapping is on by default.
    for (const l of style.layers) {
      if (!('kind' in l)) {
        layers.addImageryProvider(
          new UrlTemplateImageryProvider({
            url: l.url,
            subdomains: l.subdomains,
            credit: l.credit,
            maximumLevel: l.maxZoom,
            tilingScheme: new WebMercatorTilingScheme(),
          }),
        )
      } else if (basemap.terrain) {
        layers.addImageryProvider(
          streetsProvider(l.tileJson, l.credit, basemap.terrain, EXAGGERATION) as unknown as ImageryProvider,
        )
      }
    }

    // Pull this style's tiles onto disk so exploring the area does not wait on the network.
    const stopWarming = warmTileCache({
      layers: style.layers.filter((l): l is TileLayer => !('kind' in l)),
      terrain: basemap.terrain,
      regions: PREFETCH_REGIONS,
    })

    scene.requestRender()
    return () => {
      stopWarming()
    }
  }, [mapStyle])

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

  // Fly to the selected asset, track or zone.
  useEffect(() => {
    const viewer = viewerRef.current
    const zone = live.current.zones.find((z) => z.id === selectedId)
    if (viewer && zone) {
      // Frame the whole zone: a sphere round its outline at the area's rough ground height, seen
      // from far enough back to fit it, at the same pitch and bearing as an asset fly-to.
      const ring = outline(zone, 200).map((p) => Cartesian3.fromDegrees(p.lon, p.lat, 3300 * EXAGGERATION))
      const sphere = BoundingSphere.fromPoints(ring)
      viewer.camera.flyToBoundingSphere(sphere, {
        offset: new HeadingPitchRange(viewer.camera.heading, CesiumMath.toRadians(-50), Math.max(4_000, sphere.radius * 3)),
        duration: 1.2,
      })
      return
    }
    const a =
      live.current.assets.find((x) => x.id === selectedId) ??
      live.current.tracks.find((x) => x.id === selectedId)
    if (!viewer || !a) return
    // Orbit in on the selection itself, keeping the current bearing so the view doesn't spin.
    // (The camera used to be placed 0.6° south at 180 km, which at this pitch framed a point some
    // 60 km north — Marrakech — with the whole fleet a few pixels at the bottom of the screen.)
    // ~9 km out shows the selection with its neighbours and the sensor rings around it. Altitude
    // is the nominal one, exaggerated like the terrain: close enough to aim at from this range.
    viewer.camera.flyToBoundingSphere(
      new BoundingSphere(Cartesian3.fromDegrees(a.lon, a.lat, a.alt * EXAGGERATION), 0),
      {
        offset: new HeadingPitchRange(viewer.camera.heading, CesiumMath.toRadians(-50), 9_000),
        duration: 1.2,
      },
    )
  }, [selectedId])

  return (
    <div className={`map${picking || drawing ? ' map--picking' : ''}`}>
      <div ref={mapRef} className="map__cesium" />
      <canvas ref={overlayRef} className="map__overlay" />
      {picking &&
        (pickWarning ? (
          // A warning, not a block: the operator may mean to send it there.
          <p className="map__hint">
            <span className="map__hint-error">{pickWarning}</span> · click to send anyway · Esc to cancel
          </p>
        ) : (
          <p className="map__hint">{pickPrompt} · Esc to cancel</p>
        ))}
      {!picking && pickPrompt && <p className="map__hint">{pickPrompt} · Esc to cancel</p>}
      {drawing && (
        <div className="map__hint map__hint--draw">
          <div className="segmented" role="group" aria-label="Zone shape">
            <button className="btn" aria-pressed={drawing === 'polygon'} onClick={() => onDrawShape('polygon')}>
              Polygon
            </button>
            <button className="btn" aria-pressed={drawing === 'circle'} onClick={() => onDrawShape('circle')}>
              Circle
            </button>
          </div>
          <span className={drawStatus?.error ? 'map__hint-error' : undefined}>{drawStatus?.text}</span>
        </div>
      )}
    </div>
  )
}
