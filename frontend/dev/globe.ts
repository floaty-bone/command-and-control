// The globe the mesh viewer draws on, for development only: the app's own globe (its terrain, ground shader, dark
// space and light, as `MapView` sets them up), and a light point and line renderer for the mesh. A drawn set is a
// `Batch`: float positions about its own centre, uploaded once and drawn as one command, so millions of states cost
// a few draw calls and no geometry pipeline. The planner's frame (`c2_route::geo::Frame`) places them: s along the
// great circle from A to B, d across it to the right, heights above the ground's reference (exaggerated as the
// terrain is).

import '../src/cesium-setup'
import * as Cesium from 'cesium'
import {
  BoundingSphere,
  Cartesian3,
  Color,
  DirectionalLight,
  Ellipsoid,
  HeadingPitchRange,
  Intersect,
  Ion,
  Math as CesiumMath,
  Matrix4,
  Occluder,
  PrimitiveType,
  Viewer,
  type Material,
  type TerrainProvider,
} from 'cesium'
import 'cesium/Build/Cesium/Widgets/widgets.css'
import { getBasemap } from '../src/map/basemap'
import { groundMaterial } from '../src/map/ground'
import { TerrariumTerrainProvider } from '../src/map/TerrariumTerrainProvider'

Ion.defaultAccessToken = ''

/** Cesium's renderer, which its public types leave out: buffers, vertex arrays, shaders and draw commands. */
const R = Cesium as unknown as {
  Buffer: { createVertexBuffer(o: { context: unknown; typedArray: ArrayBufferView; usage: unknown }): unknown }
  BufferUsage: { STATIC_DRAW: unknown }
  VertexArray: new (o: { context: unknown; attributes: unknown[] }) => { destroy(): void }
  ShaderProgram: { fromCache(o: { context: unknown; vertexShaderSource: unknown; fragmentShaderSource: unknown; attributeLocations: Record<string, number> }): unknown }
  ShaderSource: new (o: { sources: string[] }) => unknown
  RenderState: { fromCache(o: unknown): unknown }
  DrawCommand: new (o: Record<string, unknown>) => unknown
  Pass: { OPAQUE: number; TRANSLUCENT: number }
  BlendingState: { ALPHA_BLEND: unknown }
  ComponentDatatype: { FLOAT: number; UNSIGNED_BYTE: number }
}

interface FrameState {
  context: unknown
  commandList: unknown[]
  cullingVolume: { computeVisibility(s: BoundingSphere): Intersect }
  passes: { render: boolean }
}

const EARTH_R = 6_371_008.8
const RAD = Math.PI / 180
/** The longest piece a line is drawn in, km: its chord sags 8 m under the curve. */
const LINE_STEP_KM = 20

/** The planner's frame of A→B: `to_latlon` as `geo.rs` has it. */
export class Frame {
  private a: number[]
  private t: number[]
  private n: number[]
  constructor(a: [number, number], b: [number, number]) {
    const vec = (lat: number, lon: number) => [Math.cos(lat * RAD) * Math.cos(lon * RAD), Math.cos(lat * RAD) * Math.sin(lon * RAD), Math.sin(lat * RAD)]
    const cross = (u: number[], v: number[]) => [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]
    const unit = (u: number[]) => {
      const m = Math.hypot(u[0], u[1], u[2])
      return m === 0 ? u : u.map((x) => x / m)
    }
    this.a = vec(a[0], a[1])
    const bv = vec(b[0], b[1])
    if (Math.hypot(this.a[0] - bv[0], this.a[1] - bv[1], this.a[2] - bv[2]) * EARTH_R < 1) {
      const [la, lo] = [a[0] * RAD, a[1] * RAD]
      this.n = unit(cross(this.a, [-Math.sin(la) * Math.cos(lo), -Math.sin(la) * Math.sin(lo), Math.cos(la)]))
    } else this.n = unit(cross(this.a, bv))
    this.t = unit(cross(this.n, this.a))
  }
  /** Lat, lon (degrees) of a point `s` metres along and `d` across, into `out`. */
  toLatLon(s: number, d: number, out: [number, number] = [0, 0]): [number, number] {
    const cs = Math.cos(s / EARTH_R)
    const ss = Math.sin(s / EARTH_R)
    const cd = Math.cos(d / EARTH_R)
    const sd = Math.sin(d / EARTH_R)
    const { a, t, n } = this
    const x = (a[0] * cs + t[0] * ss) * cd - n[0] * sd
    const y = (a[1] * cs + t[1] * ss) * cd - n[1] * sd
    const z = (a[2] * cs + t[2] * ss) * cd - n[2] * sd
    out[0] = Math.atan2(z, Math.hypot(x, y)) / RAD
    out[1] = Math.atan2(y, x) / RAD
    return out
  }
  /** The ground point under (s, d) and the up there: `fromDegrees(lon, lat, h)` is `base + up·h`. */
  place(s: number, d: number, base: Float64Array, up: Float32Array, i: number) {
    const ll = this.toLatLon(s, d, scratchLL)
    const c = Cartesian3.fromDegrees(ll[1], ll[0], 0, Ellipsoid.WGS84, scratchC)
    const u = Ellipsoid.WGS84.geodeticSurfaceNormal(c, scratchU)
    base[i * 3] = c.x
    base[i * 3 + 1] = c.y
    base[i * 3 + 2] = c.z
    up[i * 3] = u.x
    up[i * 3 + 1] = u.y
    up[i * 3 + 2] = u.z
  }
  /** The track's initial course at A, radians from north. */
  course(): number {
    const [lat0, lon0] = this.toLatLon(0, 0)
    const [lat1, lon1] = this.toLatLon(1000, 0)
    const y = Math.sin((lon1 - lon0) * RAD) * Math.cos(lat1 * RAD)
    const x = Math.cos(lat0 * RAD) * Math.sin(lat1 * RAD) - Math.sin(lat0 * RAD) * Math.cos(lat1 * RAD) * Math.cos((lon1 - lon0) * RAD)
    return Math.atan2(y, x)
  }
}
const scratchLL: [number, number] = [0, 0]
const scratchC = new Cartesian3()
const scratchU = new Cartesian3()

/** A colour as bytes: [r, g, b]. */
export type Rgb = [number, number, number]
export const rgb = (hex: string): Rgb => [parseInt(hex.slice(1, 3), 16), parseInt(hex.slice(3, 5), 16), parseInt(hex.slice(5, 7), 16)]

/** One draw: points or line segments, positions about the batch's centre (float), colours as RGBA bytes. */
export interface Item {
  pos: Float32Array
  col: Uint8Array<ArrayBufferLike>
  lines: boolean
  /** Point size, CSS pixels. */
  size: number
  /** For picking: which point in the drawing each one is (-1 not pickable). */
  pickable?: boolean
}

const VS = `
in vec3 position;
in vec4 color;
uniform float u_size;
out vec4 v_color;
void main() {
  v_color = color;
  gl_Position = czm_modelViewProjection * vec4(position, 1.0);
  gl_PointSize = u_size;
}`
const FS = `
in vec4 v_color;
void main() { out_FragColor = v_color; }`

/** A set of draws about one centre, uploaded on first draw and freed by `destroy`. */
export class Batch {
  readonly sphere: BoundingSphere
  readonly center: Cartesian3
  /** How many points it holds, for the cache's budget. */
  readonly size: number
  private model: Matrix4
  private commands: unknown[] | null = null
  private arrays: { destroy(): void }[] = []
  readonly items: Item[]
  constructor(center: Cartesian3, items: Item[]) {
    this.items = items
    this.center = Cartesian3.clone(center)
    this.model = Matrix4.fromTranslation(this.center)
    let r = 0
    let n = 0
    for (const it of items) {
      const p = it.pos
      n += p.length / 3
      for (let i = 0; i < p.length; i += 3) r = Math.max(r, p[i] * p[i] + p[i + 1] * p[i + 1] + p[i + 2] * p[i + 2])
    }
    this.size = n
    this.sphere = new BoundingSphere(this.center, Math.sqrt(r) + 1)
  }

  draw(fs: FrameState) {
    if (!this.commands) this.upload(fs.context)
    for (const c of this.commands!) fs.commandList.push(c)
  }

  private upload(context: unknown) {
    this.commands = []
    const dpr = window.devicePixelRatio || 1
    for (const it of this.items) {
      if (!it.pos.length) continue
      const va = new R.VertexArray({
        context,
        attributes: [
          { index: 0, vertexBuffer: R.Buffer.createVertexBuffer({ context, typedArray: it.pos, usage: R.BufferUsage.STATIC_DRAW }), componentsPerAttribute: 3, componentDatatype: R.ComponentDatatype.FLOAT },
          { index: 1, vertexBuffer: R.Buffer.createVertexBuffer({ context, typedArray: it.col, usage: R.BufferUsage.STATIC_DRAW }), componentsPerAttribute: 4, componentDatatype: R.ComponentDatatype.UNSIGNED_BYTE, normalize: true },
        ],
      })
      this.arrays.push(va)
      const translucent = it.lines
      const size = it.size * dpr
      this.commands.push(
        new R.DrawCommand({
          vertexArray: va,
          count: it.pos.length / 3,
          primitiveType: it.lines ? PrimitiveType.LINES : PrimitiveType.POINTS,
          shaderProgram: R.ShaderProgram.fromCache({
            context,
            vertexShaderSource: new R.ShaderSource({ sources: [VS] }),
            fragmentShaderSource: new R.ShaderSource({ sources: [FS] }),
            attributeLocations: { position: 0, color: 1 },
          }),
          renderState: R.RenderState.fromCache({
            depthTest: { enabled: true },
            depthMask: !translucent,
            blending: translucent ? R.BlendingState.ALPHA_BLEND : undefined,
          }),
          uniformMap: { u_size: () => size },
          modelMatrix: this.model,
          boundingVolume: this.sphere,
          cull: true,
          pass: translucent ? R.Pass.TRANSLUCENT : R.Pass.OPAQUE,
          owner: this,
        }),
      )
    }
  }

  destroy() {
    for (const a of this.arrays) a.destroy()
    this.arrays = []
    this.commands = null
  }
}

/** Builds a batch from world positions (doubles), about their middle. */
export function batchOf(parts: { world: ArrayLike<number>; col: Uint8Array; lines: boolean; size: number; pickable?: boolean }[]): Batch | null {
  let n = 0
  const c = new Cartesian3()
  for (const p of parts)
    for (let i = 0; i < p.world.length; i += 3) {
      c.x += p.world[i]
      c.y += p.world[i + 1]
      c.z += p.world[i + 2]
      n++
    }
  if (!n) return null
  Cartesian3.divideByScalar(c, n, c)
  return new Batch(
    c,
    parts.map((p) => {
      const pos = new Float32Array(p.world.length)
      for (let i = 0; i < pos.length; i += 3) {
        pos[i] = p.world[i] - c.x
        pos[i + 1] = p.world[i + 1] - c.y
        pos[i + 2] = p.world[i + 2] - c.z
      }
      return { pos, col: p.col, lines: p.lines, size: p.size, pickable: p.pickable }
    }),
  )
}

/** Colours for `n` vertices of one colour. */
export function solid(n: number, c: Rgb, alpha = 1): Uint8Array {
  const out = new Uint8Array(n * 4)
  const a = Math.round(alpha * 255)
  for (let i = 0; i < n; i++) {
    out[i * 4] = c[0]
    out[i * 4 + 1] = c[1]
    out[i * 4 + 2] = c[2]
    out[i * 4 + 3] = a
  }
  return out
}

export interface PickHit {
  batch: Batch
  item: number
  index: number
}

export class Globe {
  readonly viewer: Viewer
  frame: Frame | null = null
  /** Called before each frame is drawn, to say what to draw: the batches it returns. */
  onDraw: ((fs: FrameState) => Batch[]) | null = null
  /** What was drawn last frame, for picking. */
  drawn: Batch[] = []
  private ground: Material | null = null
  private occluder: Occluder

  constructor(container: HTMLElement) {
    this.viewer = new Viewer(container, {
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
      scene3DOnly: true,
      requestRenderMode: true,
      maximumRenderTimeChange: Infinity,
      useBrowserRecommendedResolution: false,
      msaaSamples: 2,
      orderIndependentTranslucency: false,
      contextOptions: { webgl: { antialias: false } },
    })
    const { scene, camera } = this.viewer
    scene.postProcessStages.fxaa.enabled = false
    // As the app's globe (MapView): flat dark space behind a clean horizon, the terrain style's grey ground with its
    // contours on Terrarium terrain, and a light from over the viewer's shoulder.
    scene.backgroundColor = Color.fromCssColorString('#050507')
    scene.globe.baseColor = Color.fromCssColorString('#2c2c2e')
    scene.globe.showGroundAtmosphere = false
    if (scene.skyAtmosphere) scene.skyAtmosphere.show = false
    if (scene.skyBox) scene.skyBox.show = false
    if (scene.sun) scene.sun.show = false
    if (scene.moon) scene.moon.show = false
    scene.globe.enableLighting = false
    scene.globe.dynamicAtmosphereLighting = false
    scene.fog.enabled = true
    scene.fog.renderable = false
    scene.fog.density = 1.5e-4
    scene.fog.screenSpaceErrorFactor = 4
    scene.globe.tileCacheSize = 384
    scene.globe.preloadSiblings = true
    // The mesh is drawn over the ground, not hidden by it: states closed by terrain are under it.
    scene.globe.depthTestAgainstTerrain = false
    const basemap = getBasemap()
    if (basemap?.terrain) {
      scene.terrainProvider = new TerrariumTerrainProvider(basemap.terrain.tileUrl, basemap.terrain.maxZoom, basemap.terrain.credit, basemap.places?.tileJson) as unknown as TerrainProvider
      this.ground = groundMaterial(1)
      scene.globe.material = this.ground
    }
    const light = new DirectionalLight({ direction: new Cartesian3(1, 0, 0), color: Color.fromCssColorString('#fff2e0'), intensity: 1.6 })
    scene.light = light
    const up = new Cartesian3()
    const v = new Cartesian3()
    const t = new Cartesian3()
    const flat = (a: Cartesian3, out: Cartesian3) => Cartesian3.subtract(a, Cartesian3.multiplyByScalar(up, Cartesian3.dot(a, up), t), out)
    scene.preRender.addEventListener(() => {
      Ellipsoid.WGS84.geodeticSurfaceNormal(camera.positionWC, up)
      flat(camera.directionWC, v)
      if (Cartesian3.magnitudeSquared(v) < 1e-6) flat(camera.upWC, v)
      Cartesian3.normalize(v, v)
      const side = Cartesian3.normalize(flat(camera.rightWC, new Cartesian3()), new Cartesian3())
      Cartesian3.add(v, Cartesian3.multiplyByScalar(side, 0.45, t), v)
      Cartesian3.normalize(v, v)
      Cartesian3.multiplyByScalar(v, Math.cos(55 * RAD), light.direction)
      Cartesian3.subtract(light.direction, Cartesian3.multiplyByScalar(up, Math.sin(55 * RAD), t), light.direction)
      Cartesian3.normalize(light.direction, light.direction)
      if (this.ground) this.ground.uniforms.eyeM = Math.max(500, camera.positionCartographic.height)
    })
    this.occluder = new Occluder(new BoundingSphere(Cartesian3.ZERO, 6_356_000), camera.positionWC)
    // The mesh's own primitive: what `onDraw` says, each frame.
    scene.primitives.add({
      update: (fs: FrameState) => {
        if (!fs.passes.render) return
        this.drawn = this.onDraw?.(fs) ?? []
        for (const b of this.drawn) b.draw(fs)
      },
      isDestroyed: () => false,
      destroy: () => undefined,
    })
  }

  setFrame(a: [number, number], b: [number, number]) {
    this.frame = new Frame(a, b)
  }

  /** The terrain drawn `ex` times its height, as the mesh is. */
  setExaggeration(ex: number) {
    this.viewer.scene.verticalExaggeration = ex
    if (this.ground) this.ground.uniforms.exaggeration = ex
    this.redraw()
  }

  redraw() {
    this.viewer.scene.requestRender()
  }

  /** Whether a sphere is on screen and this side of the Earth. */
  visible(fs: FrameState, s: BoundingSphere): boolean {
    if (fs.cullingVolume.computeVisibility(s) === Intersect.OUTSIDE) return false
    this.occluder.cameraPosition = this.viewer.camera.positionWC
    return this.occluder.isBoundingSphereVisible(s)
  }

  /** Metres a screen pixel spans at `distance` from the eye. */
  metresPerPixel(distance: number): number {
    const f = this.viewer.camera.frustum as unknown as { sseDenominator: number }
    return (Math.max(1, distance) * f.sseDenominator) / Math.max(1, this.viewer.scene.drawingBufferHeight / (window.devicePixelRatio || 1))
  }

  /** World positions of a polyline set in the frame (s, d, h in metres, h already exaggerated), cut every 20 km so
   * each piece follows the Earth's curve. */
  lineWorld(flat: ArrayLike<number>): Float64Array {
    const f = this.frame!
    const out: number[] = []
    const c = new Cartesian3()
    const ll: [number, number] = [0, 0]
    const put = (s: number, d: number, h: number) => {
      f.toLatLon(s, d, ll)
      Cartesian3.fromDegrees(ll[1], ll[0], h, Ellipsoid.WGS84, c)
      out.push(c.x, c.y, c.z)
    }
    for (let i = 0; i + 5 < flat.length; i += 6) {
      const [s0, d0, h0, s1, d1, h1] = [flat[i], flat[i + 1], flat[i + 2], flat[i + 3], flat[i + 4], flat[i + 5]]
      const n = Math.max(1, Math.ceil(Math.hypot(s1 - s0, d1 - d0) / (LINE_STEP_KM * 1000)))
      for (let k = 0; k < n; k++)
        for (const q of [k / n, (k + 1) / n]) put(s0 + (s1 - s0) * q, d0 + (d1 - d0) * q, h0 + (h1 - h0) * q)
    }
    return new Float64Array(out)
  }

  /** World positions of points in the frame (s, d, h metres, h exaggerated). */
  pointWorld(flat: ArrayLike<number>): Float64Array {
    const f = this.frame!
    const out = new Float64Array(flat.length)
    const c = new Cartesian3()
    const ll: [number, number] = [0, 0]
    for (let i = 0; i < flat.length; i += 3) {
      f.toLatLon(flat[i], flat[i + 1], ll)
      Cartesian3.fromDegrees(ll[1], ll[0], flat[i + 2], Ellipsoid.WGS84, c)
      out[i] = c.x
      out[i + 1] = c.y
      out[i + 2] = c.z
    }
    return out
  }

  /** Flies to a sphere: from overhead, from the side of the track, along it from A, or at an angle. */
  look(v: string, b: BoundingSphere) {
    if (!this.frame) return
    const track = this.frame.course()
    const range = b.radius * 2.6
    const hpr =
      v === 'top'
        ? new HeadingPitchRange(track, -CesiumMath.PI_OVER_TWO + 0.001, range)
        : v === 'side'
          ? new HeadingPitchRange(track + CesiumMath.PI_OVER_TWO, -0.25, range)
          : v === 'end'
            ? new HeadingPitchRange(track, -0.2, range)
            : new HeadingPitchRange(track + 0.6, -0.6, range)
    this.viewer.camera.flyToBoundingSphere(b, { offset: hpr, duration: 0.6 })
  }

  /** The pickable point drawn nearest the pixel `(px, py)` within `within` pixels; earlier batches in `order` win
   * over later ones whatever the distance (the route over the search over the states). */
  nearest(order: Batch[][], px: number, py: number, within = 6): PickHit | null {
    const cam = this.viewer.camera
    const canvas = this.viewer.scene.canvas
    const w = canvas.clientWidth
    const h = canvas.clientHeight
    const m = Matrix4.toArray(Matrix4.multiply(cam.frustum.projectionMatrix, cam.viewMatrix, new Matrix4()))
    const eye = cam.positionWC
    for (const set of order) {
      let best: PickHit | null = null
      let bestD = within * within
      for (const b of set) {
        if (!b) continue
        const { x: cx, y: cy, z: cz } = b.center
        b.items.forEach((it, k) => {
          if (!it.pickable) return
          const p = it.pos
          for (let i = 0; i < p.length; i += 3) {
            const x = p[i] + cx
            const y = p[i + 1] + cy
            const z = p[i + 2] + cz
            const cw = m[3] * x + m[7] * y + m[11] * z + m[15]
            if (cw <= 0) continue
            const sx = ((m[0] * x + m[4] * y + m[8] * z + m[12]) / cw + 1) * 0.5 * w
            const dx = sx - px
            if (dx * dx >= bestD) continue
            const sy = (1 - (m[1] * x + m[5] * y + m[9] * z + m[13]) / cw) * 0.5 * h
            const dd = dx * dx + (sy - py) ** 2
            if (dd >= bestD) continue
            // Over the horizon: the point faces away from the eye.
            if (x * (eye.x - x) + y * (eye.y - y) + z * (eye.z - z) < 0) continue
            bestD = dd
            best = { batch: b, item: k, index: i / 3 }
          }
        })
      }
      if (best) return best
    }
    return null
  }
}
