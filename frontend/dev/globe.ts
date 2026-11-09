// The mesh on a Cesium globe, for development only: the same points and lines the flat view draws, placed by the
// planner's own frame (`c2_route::geo::Frame`): s along the great circle from A to B, d across it to the right,
// heights above the sphere (exaggerated as the flat view's are).

import '../src/cesium-setup'
import {
  Appearance,
  BlendingState,
  BoundingSphere,
  Cartesian3,
  Color,
  ComponentDatatype,
  Geometry,
  GeometryAttribute,
  GeometryInstance,
  HeadingPitchRange,
  Ion,
  Math as CesiumMath,
  Matrix4,
  Primitive,
  PrimitiveType,
  UrlTemplateImageryProvider,
  Viewer,
  WebMercatorTilingScheme,
} from 'cesium'
import 'cesium/Build/Cesium/Widgets/widgets.css'
import { getBasemap } from '../src/map/basemap'

Ion.defaultAccessToken = ''

const EARTH_R = 6_371_008.8
/** The longest piece a line is drawn in on the globe, km: its chord sags 8 m under the curve. */
const LINE_STEP_KM = 20
const RAD = Math.PI / 180
type V3 = [number, number, number]

const vecOf = (lat: number, lon: number): V3 => [Math.cos(lat * RAD) * Math.cos(lon * RAD), Math.cos(lat * RAD) * Math.sin(lon * RAD), Math.sin(lat * RAD)]
const cross = (a: V3, b: V3): V3 => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
const unit = (a: V3): V3 => {
  const n = Math.hypot(a[0], a[1], a[2])
  return n === 0 ? a : [a[0] / n, a[1] / n, a[2] / n]
}

/** The planner's frame of A→B: `to_latlon` as `geo.rs` has it. */
export class Frame {
  private av: V3
  private tv: V3
  private nv: V3
  constructor(a: [number, number], b: [number, number]) {
    this.av = vecOf(a[0], a[1])
    const bv = vecOf(b[0], b[1])
    const same = Math.hypot(this.av[0] - bv[0], this.av[1] - bv[1], this.av[2] - bv[2]) * EARTH_R < 1
    if (same) {
      const [la, lo] = [a[0] * RAD, a[1] * RAD]
      this.nv = unit(cross(this.av, [-Math.sin(la) * Math.cos(lo), -Math.sin(la) * Math.sin(lo), Math.cos(la)]))
    } else this.nv = unit(cross(this.av, bv))
    this.tv = unit(cross(this.nv, this.av))
  }
  /** Lat, lon (degrees) of a point `s` metres along and `d` across. */
  toLatLon(s: number, d: number): [number, number] {
    const sig = s / EARTH_R
    const del = d / EARTH_R
    const on = [0, 1, 2].map((i) => this.av[i] * Math.cos(sig) + this.tv[i] * Math.sin(sig))
    const v = [0, 1, 2].map((i) => on[i] * Math.cos(del) - this.nv[i] * Math.sin(del))
    return [Math.atan2(v[2], Math.hypot(v[0], v[1])) / RAD, Math.atan2(v[1], v[0]) / RAD]
  }
}

const VS = (size: number) => `
in vec3 position3DHigh;
in vec3 position3DLow;
in vec4 color;
in float batchId;
out vec4 v_color;
void main() {
  vec4 p = czm_computePosition();
  v_color = color;
  gl_Position = czm_modelViewProjectionRelativeToEye * p;
  gl_PointSize = ${size.toFixed(1)};
}`
const FS = `
in vec4 v_color;
void main() { out_FragColor = v_color; }`

/** A linear 0–1 channel (as three.js keeps colours) as an sRGB byte: three converts on output, Cesium doesn't. */
const srgb = (c: number) => 255 * (c <= 0.0031308 ? 12.92 * c : 1.055 * c ** (1 / 2.4) - 0.055)

/** One drawn set: its primitive, and its points in world coordinates for picking. */
interface Drawn {
  primitive: Primitive
  world: Float64Array
}

export class Globe {
  readonly viewer: Viewer
  private drawn: Drawn[] = []
  private frame: Frame | null = null
  private bounds: BoundingSphere | null = null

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
    })
    const s = this.viewer.scene
    s.backgroundColor = Color.fromCssColorString('#19191b')
    s.globe.baseColor = Color.fromCssColorString('#2a2a2e')
    if (s.skyAtmosphere) s.skyAtmosphere.show = false
    s.fog.enabled = false
    s.globe.showGroundAtmosphere = false
    // The points float above the ground: they are drawn over it, not hidden by its curve where they are near it.
    s.globe.depthTestAgainstTerrain = false
    for (const l of getBasemap()?.styles.satellite.layers.slice(0, 1) ?? []) {
      const layer = this.viewer.imageryLayers.addImageryProvider(
        new UrlTemplateImageryProvider({ url: l.url, subdomains: l.subdomains, credit: l.credit, maximumLevel: l.maxZoom, tilingScheme: new WebMercatorTilingScheme() }),
      )
      layer.brightness = 0.55
      layer.saturation = 0.4
    }
  }

  setFrame(a: [number, number], b: [number, number]) {
    this.frame = new Frame(a, b)
  }

  clear() {
    for (const d of this.drawn) this.viewer.scene.primitives.remove(d.primitive)
    this.drawn = []
    this.bounds = null
  }

  /** `pos` as the flat view has it: x along (km), y height (km, exaggerated), z across (km). */
  private world(pos: ArrayLike<number>): Float64Array {
    const f = this.frame!
    const out = new Float64Array(pos.length)
    const c = new Cartesian3()
    for (let i = 0; i < pos.length; i += 3) {
      const [lat, lon] = f.toLatLon(pos[i] * 1000, pos[i + 2] * 1000)
      Cartesian3.fromDegrees(lon, lat, pos[i + 1] * 1000, undefined, c)
      out[i] = c.x
      out[i + 1] = c.y
      out[i + 2] = c.z
    }
    return out
  }

  private add(world: Float64Array, colors: Uint8Array, type: PrimitiveType, size: number, translucent: boolean): Drawn | null {
    if (world.length < 3) return null
    const sphere = BoundingSphere.fromVertices(world as unknown as number[])
    const geometry = new Geometry({
      attributes: {
        position: new GeometryAttribute({ componentDatatype: ComponentDatatype.DOUBLE, componentsPerAttribute: 3, values: world }),
        color: new GeometryAttribute({ componentDatatype: ComponentDatatype.UNSIGNED_BYTE, componentsPerAttribute: 4, normalize: true, values: colors }),
      } as never,
      primitiveType: type,
      boundingSphere: sphere,
    })
    const primitive = new Primitive({
      geometryInstances: new GeometryInstance({ geometry }),
      appearance: new Appearance({
        translucent,
        renderState: { depthTest: { enabled: true }, depthMask: !translucent, blending: translucent ? BlendingState.ALPHA_BLEND : undefined },
        vertexShaderSource: VS(size),
        fragmentShaderSource: FS,
      }),
      asynchronous: false,
      compressVertices: false,
      vertexCacheOptimize: false,
      interleave: false,
      allowPicking: false,
    })
    this.viewer.scene.primitives.add(primitive)
    const d = { primitive, world }
    this.drawn.push(d)
    this.bounds = this.bounds ? BoundingSphere.union(this.bounds, sphere) : sphere
    this.viewer.scene.requestRender()
    return d
  }

  /** Points, coloured each by `col` (0–1 RGB triples). Returns the world positions, for picking. */
  points(pos: ArrayLike<number>, col: ArrayLike<number>, size: number): Float64Array | null {
    if (!this.frame) return null
    const n = pos.length / 3
    const colors = new Uint8Array(n * 4)
    for (let i = 0; i < n; i++) {
      colors[i * 4] = srgb(col[i * 3])
      colors[i * 4 + 1] = srgb(col[i * 3 + 1])
      colors[i * 4 + 2] = srgb(col[i * 3 + 2])
      colors[i * 4 + 3] = 255
    }
    return this.add(this.world(pos), colors, PrimitiveType.POINTS, size * (window.devicePixelRatio || 1), false)?.world ?? null
  }

  /** Line segments, two points each, in one colour (0–1 RGB). */
  lines(flat: ArrayLike<number>, rgb: [number, number, number], opacity: number) {
    if (!this.frame) return
    // A long segment is cut into pieces of at most `LINE_STEP_KM` in the frame, so it follows the Earth's curve as
    // the frame does; its two ends alone would be joined by a chord under the ground.
    const pos: number[] = []
    for (let i = 0; i + 5 < flat.length; i += 6) {
      const a = [flat[i], flat[i + 1], flat[i + 2]]
      const b = [flat[i + 3], flat[i + 4], flat[i + 5]]
      const n = Math.max(1, Math.ceil(Math.hypot(b[0] - a[0], b[2] - a[2]) / LINE_STEP_KM))
      for (let k = 0; k < n; k++) {
        const [f0, f1] = [k / n, (k + 1) / n]
        for (const f of [f0, f1]) pos.push(a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, a[2] + (b[2] - a[2]) * f)
      }
    }
    const n = pos.length / 3
    const colors = new Uint8Array(n * 4)
    for (let i = 0; i < n; i++) colors.set([srgb(rgb[0]), srgb(rgb[1]), srgb(rgb[2]), opacity * 255], i * 4)
    this.add(this.world(pos), colors, PrimitiveType.LINES, 1, opacity < 1)
  }

  /** Looks at what is drawn: from overhead, from the side of the track, or along it from A. */
  look(v: string) {
    if (!this.bounds || !this.frame) return
    const b = this.bounds
    // The track's heading at the corridor's middle, from two points either side of it along s.
    const [lat0, lon0] = this.frame.toLatLon(0, 0)
    const [lat1, lon1] = this.frame.toLatLon(1000, 0)
    const y = Math.sin((lon1 - lon0) * RAD) * Math.cos(lat1 * RAD)
    const x = Math.cos(lat0 * RAD) * Math.sin(lat1 * RAD) - Math.sin(lat0 * RAD) * Math.cos(lat1 * RAD) * Math.cos((lon1 - lon0) * RAD)
    const track = Math.atan2(y, x)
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

  /** The drawn point nearest the pixel `(px, py)` within `within` pixels, in the first set with one: which set and
   * which point. */
  nearest(sets: (Float64Array | null)[], px: number, py: number, within = 6): { set: number; index: number } | null {
    const cam = this.viewer.camera
    const canvas = this.viewer.scene.canvas
    const w = canvas.clientWidth
    const h = canvas.clientHeight
    const vp = Matrix4.multiply(cam.frustum.projectionMatrix, cam.viewMatrix, new Matrix4())
    const m = Matrix4.toArray(vp)
    // The globe hides what is behind it: a point is kept only if it faces the camera's side of the Earth.
    const eye = cam.positionWC
    let best: { set: number; index: number } | null = null
    let bestD = within * within
    // The sets in order of preference, as the flat view picks: a hit in an earlier one wins.
    sets.forEach((p, k) => {
      if (!p || best) return
      for (let i = 0; i < p.length; i += 3) {
        const [x, yy, z] = [p[i], p[i + 1], p[i + 2]]
        const cw = m[3] * x + m[7] * yy + m[11] * z + m[15]
        if (cw <= 0) continue
        const sx = ((m[0] * x + m[4] * yy + m[8] * z + m[12]) / cw + 1) * 0.5 * w
        const sy = (1 - (m[1] * x + m[5] * yy + m[9] * z + m[13]) / cw) * 0.5 * h
        const dd = (sx - px) ** 2 + (sy - py) ** 2
        if (dd >= bestD) continue
        // Over the horizon: the point faces away from the eye.
        if (x * (eye.x - x) + yy * (eye.y - yy) + z * (eye.z - z) < 0) continue
        bestD = dd
        best = { set: k, index: i / 3 }
      }
    })
    return best
  }
}
