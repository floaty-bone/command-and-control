import * as THREE from 'three'
import { LineMaterial } from 'three/examples/jsm/lines/LineMaterial.js'
import { LineSegments2 } from 'three/examples/jsm/lines/LineSegments2.js'
import { LineSegmentsGeometry } from 'three/examples/jsm/lines/LineSegmentsGeometry.js'
import { FRAME, type Disposition, type Frame } from '../data/disposition'
import { COLORS, DISPOSITION_COLOR, INK } from './tokens'
import { FIELD_HALF_PX, FIELD_MAX_PX, fieldFor } from './symbolField'

export interface ProjectedTrack {
  id: string
  x: number
  y: number
  heading: number
  /** Whether to draw the heading tick: a standing contact has no direction worth showing. */
  moving: boolean
  disposition: Disposition
  /** Unseen for a while: drawn faded at its last known position, with no heading. */
  stale: boolean
  /** Seconds since it was last seen: a stale track's ellipse fades with it. */
  age: number
  selected: boolean
  /** Operators' flags: a red dot off the frame's top right for a threat, a star off its top left for high value. */
  threat: boolean
  highValue: boolean
  /** Its error ellipse's outline in window pixels, x and y in turn; null when not drawn. */
  ellipse: Float32Array | null
  /** Its name, tagged beside it while selected; null otherwise. */
  label: string | null
  /** Its NATO symbol id, when the map draws NATO symbols; null for the usual frame. */
  sidc: string | null
}

/** Points round an ellipse's outline (`outlineOf`'s default). */
const ELLIPSE_POINTS = 48

/** A ring on the ground, already projected: an asset's reach, a threat's range. */
export interface ProjectedRing {
  /** Stable while it is shown, so its buffers are kept. */
  key: string
  /** Its outline in window pixels, x and y in turn. */
  points: Float32Array
  color: number
  opacity: number
  dashed: boolean
  /** A line with two ends rather than a loop. */
  open?: boolean
}

const TRACK_R = 5 // px: nominal mark radius
const STROKE = 1.5 // px: a mark's lit line, and its heading tick

const ASSET_R = 5 // px: an asset's ring
const LAMP = 1.5 // px: half an asset's centre lamp, a 3px square

/**
 * Half the selection brackets' square, in px, and the length and weight of each arm: whole pixels, so with the
 * brackets snapped to a whole pixel (`placeSelection`) every edge falls on one and stays as sharp as the tag.
 */
const BRACKET = { half: 10, arm: 4, weight: 1 }

/**
 * The selection brackets: four corner Ls round the mark, as filled rectangles so each edge falls on a pixel
 * rather than being a line's soft quad. `pad` grows each rectangle all round, for the keyline under them.
 */
const bracketGeometry = (pad = 0) => {
  const { half: h, arm: a, weight: w } = BRACKET
  const shapes: THREE.Shape[] = []
  const rect = (x0: number, y0: number, x1: number, y1: number) => {
    const [l, r, b, t] = [Math.min(x0, x1) - pad, Math.max(x0, x1) + pad, Math.min(y0, y1) - pad, Math.max(y0, y1) + pad]
    shapes.push(new THREE.Shape([new THREE.Vector2(l, b), new THREE.Vector2(r, b), new THREE.Vector2(r, t), new THREE.Vector2(l, t)]))
  }
  for (const sx of [-1, 1])
    for (const sy of [-1, 1]) {
      rect(sx * h, sy * h, sx * (h - a), sy * (h - w))
      rect(sx * h, sy * h, sx * (h - w), sy * (h - a))
    }
  return new THREE.ShapeGeometry(shapes)
}

/** The name tag's type: the interface's mono at 10px, capitals, on a block of the mark's own colour. */
const TAG_FONT = `600 10px 'Geist Mono Variable', ui-monospace, monospace`
const TAG_H = 14 // px
const TAG_PAD = 4 // px either side of the text
const TAG_GAP = 4 // px from the brackets

const SHAPE: Record<Frame, number> = { circle: 0, diamond: 1, square: 2, quatrefoil: 3 }
/** The shader's shape for a NATO symbol, read from its distance field. */
const FIELD_SHAPE = 4
/** A NATO symbol's heading tick, from and to px out: just past its widest frame. */
const FIELD_TICK: [number, number] = [14, 19]
/** Half the square a mark is drawn in: room for the frame, its heading tick and the edge round both. */
const GLYPH_HALF = 26

/**
 * Every mark on the map, drawn as a distance field in px round its centre, as an instrument mark
 * (BRUTALIST_THREAD_PLAN step 6): one flat line in its colour, no glow and no tint, over a hard 1px edge in the
 * ground's dark tone so it reads on light ground and imagery. An asset's centre is a small square lamp, lit in its
 * colour while it reports and dark once its link is lost. A stale frame is broken into dashes. The heading tick is
 * part of the same field. The four frames are sized to read as one size: a circle, a diamond and a square on their
 * points' radii 1.3 and 1.2 R, and a four-lobed rose.
 */
const GLYPH_VERTEX = /* glsl */ `
  varying vec2 vP;
  void main() {
    vP = position.xy;
    gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
  }
`
const GLYPH_FRAGMENT = /* glsl */ `
  uniform vec3 uColor;
  uniform float uOpacity;
  uniform int uShape;
  uniform float uR;
  uniform float uStroke;
  uniform float uFill;
  uniform float uCore;
  uniform float uLamp;
  uniform float uDash;
  uniform float uHeading;
  uniform vec2 uTick;
  uniform sampler2D uField;
  varying vec2 vP;

  float frame(vec2 p) {
    if (uShape == 1) return (abs(p.x) + abs(p.y) - uR * 1.3) * 0.7071;
    if (uShape == 2) {
      vec2 d = abs(p) - vec2(uR * 1.2 * 0.7071);
      return length(max(d, 0.0)) + min(max(d.x, d.y), 0.0);
    }
    float r = length(p);
    if (uShape == 3) return r - uR * (1.0 + 0.18 * cos(4.0 * atan(p.y, p.x)));
    return r - uR;
  }

  void over(inout vec4 acc, vec3 c, float a) {
    acc.rgb = c * a + acc.rgb * (1.0 - a);
    acc.a = a + acc.a * (1.0 - a);
  }

  void main() {
    float d;
    float line;
    if (uShape == 4) {
      // A NATO symbol: its distance field gives how far the nearest stroke is, and whether this is inside the frame.
      vec4 f = texture2D(uField, vP / ${(2 * FIELD_HALF_PX).toFixed(1)} + 0.5);
      line = f.r * ${FIELD_MAX_PX.toFixed(1)};
      d = (0.5 - f.g) * 2.0;
    } else {
      d = frame(vP);
      line = abs(d);
      // Stale: the frame in uDash dashes round it, each a little over half on.
      if (uDash > 0.0 && fract(atan(vP.y, vP.x) / 6.28318 * uDash) > 0.55) line = 1e3;
    }
    if (uTick.y > uTick.x) {
      vec2 dir = vec2(sin(uHeading), cos(uHeading));
      float t = clamp(dot(vP, dir), uTick.x, uTick.y);
      line = min(line, length(vP - dir * t));
    }
    float aa = 0.6;
    float half_ = uStroke * 0.5;
    vec3 ground = vec3(0.07, 0.07, 0.08);
    // The square lamp at the centre.
    float lamp = max(abs(vP.x), abs(vP.y));
    vec4 acc = vec4(0.0);
    // A hard 1px edge in the ground's tone round the line and the lamp: no soft shade, no glow.
    over(acc, ground, 0.55 * (1.0 - smoothstep(half_ + 1.0 - aa, half_ + 1.0 + aa, line)));
    if (uCore > 0.0) over(acc, ground, 0.55 * (1.0 - smoothstep(uCore + 1.0 - aa, uCore + 1.0 + aa, lamp)));
    over(acc, uColor, uFill * (1.0 - smoothstep(-aa, aa, d)));
    over(acc, uColor, 1.0 - smoothstep(half_ - aa, half_ + aa, line));
    if (uCore > 0.0) over(acc, mix(ground, uColor, uLamp), 1.0 - smoothstep(uCore - aa, uCore + aa, lamp));
    if (acc.a < 0.003) discard;
    gl_FragColor = vec4(acc.rgb / acc.a, acc.a * uOpacity);
  }
`

/** What one mark looks like; anything left out keeps its value. */
interface GlyphLook {
  color?: number
  opacity?: number
  shape?: Frame
  r?: number
  fill?: number
  /** Half the centre lamp's square, px; 0 for none. */
  core?: number
  /** The lamp lit (1) or dark (0). */
  lamp?: number
  /** Dashes round the frame; 0 for a solid line. */
  dash?: number
  /** Heading on screen, degrees clockwise from up. */
  heading?: number
  /** The heading tick, from and to px out from the centre; [0, 0] for none. */
  tick?: [number, number]
  /** A NATO symbol's distance field: drawn from it rather than from `shape`. */
  field?: THREE.Texture | null
}

/**
 * A sensor's field of view, on a unit-radius shape: nearly clear at the asset and brightening toward the edge of its
 * range, so it reads as a lit boundary round open ground rather than a tinted sheet over it.
 */
const coneMaterial = () =>
  new THREE.ShaderMaterial({
    vertexShader: /* glsl */ `
      varying vec2 vP;
      void main() {
        vP = position.xy;
        gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
      }
    `,
    fragmentShader: /* glsl */ `
      uniform vec3 uColor;
      uniform float uOpacity;
      varying vec2 vP;
      void main() {
        // Per pixel: the shape's triangles have their corners on the rim, so a radius interpolated from them is 1.
        gl_FragColor = vec4(uColor, uOpacity * (0.08 + 0.92 * pow(length(vP), 8.0)));
      }
    `,
    transparent: true,
    depthTest: false,
    depthWrite: false,
    uniforms: { uColor: { value: new THREE.Color() }, uOpacity: { value: 0.1 } },
  })

/** Thin lines' width, in CSS px: a hairline that still reads at 1x. */
const HAIRLINE = 1.1

/**
 * Segment pairs (x0 y0 z0 x1 y1 z1 each) joining `n` points given as x, y in turn, back to the first if `closed`.
 * `flip` is the window height when the points are window pixels (y down), to turn them into the overlay's y up.
 */
const segmentsOf = (xy: ArrayLike<number>, n: number, closed: boolean, flip?: number, out?: Float32Array) => {
  const count = closed ? n : n - 1
  const seg = out && out.length === count * 6 ? out : new Float32Array(count * 6)
  const y = (i: number) => (flip === undefined ? xy[i * 2 + 1] : flip - xy[i * 2 + 1])
  for (let i = 0; i < count; i++) {
    const j = (i + 1) % n
    seg.set([xy[i * 2], y(i), 0, xy[j * 2], y(j), 0], i * 6)
  }
  return seg
}

/**
 * Lays new points on a line, rewriting its buffer in place when the count is unchanged (they move every frame).
 * Dashes are measured afresh, since they run along the line.
 */
const setLine = (line: LineSegments2, xy: ArrayLike<number>, n: number, closed: boolean, flip: number) => {
  const geo = line.geometry as LineSegmentsGeometry
  const held = geo.getAttribute('instanceStart') as THREE.InterleavedBufferAttribute | undefined
  const before = held?.data.array as Float32Array | undefined
  const seg = segmentsOf(xy, n, closed, flip, before)
  if (held && seg === before) held.data.needsUpdate = true
  else geo.setPositions(seg)
  if ((line.material as LineMaterial).dashed) line.computeLineDistances()
}

const glyphMaterial = () =>
  new THREE.ShaderMaterial({
    vertexShader: GLYPH_VERTEX,
    fragmentShader: GLYPH_FRAGMENT,
    transparent: true,
    depthTest: false,
    depthWrite: false,
    uniforms: {
      uColor: { value: new THREE.Color() },
      uOpacity: { value: 1 },
      uShape: { value: 0 },
      uR: { value: TRACK_R },
      uStroke: { value: STROKE },
      uFill: { value: 0 },
      uCore: { value: 0 },
      uLamp: { value: 1 },
      uDash: { value: 0 },
      uHeading: { value: 0 },
      uTick: { value: new THREE.Vector2() },
      uField: { value: null },
    },
  })

const setGlyph = (mesh: THREE.Mesh, look: GlyphLook) => {
  const u = (mesh.material as THREE.ShaderMaterial).uniforms
  if (look.color !== undefined) u.uColor.value.setHex(look.color)
  if (look.opacity !== undefined) u.uOpacity.value = look.opacity
  if (look.shape !== undefined) u.uShape.value = SHAPE[look.shape]
  if (look.r !== undefined) u.uR.value = look.r
  if (look.fill !== undefined) u.uFill.value = look.fill
  if (look.core !== undefined) u.uCore.value = look.core
  if (look.lamp !== undefined) u.uLamp.value = look.lamp
  if (look.dash !== undefined) u.uDash.value = look.dash
  if (look.heading !== undefined) u.uHeading.value = THREE.MathUtils.degToRad(look.heading)
  if (look.tick) u.uTick.value.set(look.tick[0], look.tick[1])
  if (look.field) {
    u.uField.value = look.field
    u.uShape.value = FIELD_SHAPE
  }
}

interface TrackObjects {
  group: THREE.Group
  /** The frame and its heading tick, one lit mark. */
  glyph: THREE.Mesh
  select: Selection
  /** The flags, each a mark over a dark disc that parts it from the frame and the ground. */
  threat: THREE.Group
  highValue: THREE.Group
  disposition: Disposition | null
  /** The symbol drawn, when it is a NATO one. */
  sidc: string | null
  /** The error ellipse, in window space rather than in the group: a hairline round it and a faint wash inside. */
  ring: LineSegments2
  wash: THREE.Mesh
}

export interface ProjectedMarker {
  id: string
  x: number
  y: number
  heading: number
  color: number
  selected: boolean
  /** Where the sensor's field of view is centred on screen: the ground under the asset. */
  fovX: number
  fovY: number
  /** Sensor range in screen pixels at that point, 0 for no coverage; only drawn when selected. */
  rangePx: number
  /** Its callsign, tagged beside it while selected; null otherwise. */
  label: string | null
  /** Field of view either side of the heading, in degrees; 180 is all the way round. */
  halfAngleDeg: number
  /** A degraded sensor, drawn fainter than a working one. */
  dim: boolean
  /** Not heard from: its centre lamp goes dark. */
  linkLost?: boolean
  /** How much shorter than wide a circle on the ground looks from the camera's pitch. */
  squash: number
  /** Its NATO symbol id, when the map draws NATO symbols; null for the usual ring. */
  sidc: string | null
}

interface MarkerObjects {
  group: THREE.Group
  /** The field of view, laid on the ground: scaled to range and flattened by the camera's pitch. */
  fov: THREE.Group
  /** Turns the shape to the heading, inside the flattening, so it turns as the ground would. */
  spin: THREE.Group
  /** The outline: the two edges and the arc between them, or just the rim when it sees all round. */
  edge: LineSegments2
  cone: THREE.Mesh
  halfAngleDeg: number | null
  /** A lit ring with a bright centre and a tick the way the asset faces. */
  glyph: THREE.Mesh
  select: Selection
  /** The symbol drawn, when it is a NATO one. */
  sidc: string | null
}

/** What marks the selection: corner brackets over a keyline, and the name tag beside them. */
interface Selection {
  group: THREE.Group
  /** The brackets and their keyline, moved as one to land on a whole pixel. */
  brackets: THREE.Group
  tag: THREE.Mesh
  /** What the tag shows now, so its texture is only swapped when that changes. */
  tagKey: string | null
}

/**
 * Transparent Three.js layer drawn on top of the Cesium globe. Markers are
 * positioned in screen space from Cesium's projection each frame. The aircraft
 * body itself is a real 3D Cesium entity (see MapView); this layer only draws
 * the ground-plane sensor field of view, a click target, and the selection's brackets and tag.
 *
 * The marks are flat instrument marks rather than painted shapes: one line in their colour over a hard dark edge,
 * nothing that glows or wobbles. Selection is shown by what is added round a mark, not by the mark growing or pulsing.
 */
export class MarkerOverlay {
  private renderer: THREE.WebGLRenderer
  private scene = new THREE.Scene()
  private camera = new THREE.OrthographicCamera(0, 1, 1, 0, -100, 100)
  private markers = new Map<string, MarkerObjects>()
  private width = 1
  private height = 1

  private glyphGeo = new THREE.PlaneGeometry(GLYPH_HALF * 2, GLYPH_HALF * 2)
  private bracketGeo = bracketGeometry()
  private bracketEdgeGeo = bracketGeometry(1)
  private tagGeo = new THREE.PlaneGeometry(1, 1)
  /** Name tags drawn once per name and colour, then reused. */
  private tagTextures = new Map<string, { texture: THREE.CanvasTexture; width: number }>()
  // Unit-radius field-of-view shapes (nose-forward), one per half angle, scaled per marker by the
  // sensor's pixel radius at render time: a faint fill, and its outline as a line, not a mesh band:
  // a band is a fixed fraction of the radius, so zoomed in it swelled into a thick soft stripe.
  // A line stays one pixel at any size.
  private fovGeo = new Map<number, { cone: THREE.ShapeGeometry; edge: LineSegmentsGeometry }>()
  private fovShape(halfAngleDeg: number) {
    const cached = this.fovGeo.get(halfAngleDeg)
    if (cached) return cached
    const round = halfAngleDeg >= 180
    const half = THREE.MathUtils.degToRad(Math.min(halfAngleDeg, 180))
    const from = Math.PI / 2 - half
    const s = new THREE.Shape()
    if (round) s.absarc(0, 0, 1, 0, Math.PI * 2, false)
    else {
      s.moveTo(0, 0)
      s.absarc(0, 0, 1, from, Math.PI / 2 + half, false)
      s.closePath()
    }
    const steps = round ? 96 : Math.max(8, Math.round((halfAngleDeg / 180) * 96))
    const arc = Array.from({ length: steps + (round ? 0 : 1) }, (_, i) => {
      const a = from + (i / steps) * 2 * half
      return new THREE.Vector3(Math.cos(a), Math.sin(a), 0)
    })
    const geo = {
      cone: new THREE.ShapeGeometry(s, round ? 48 : 12),
      // A wedge's outline runs out from the centre and back; a full circle is just its rim.
      edge: new LineSegmentsGeometry().setPositions(
        segmentsOf((round ? arc : [new THREE.Vector3(), ...arc]).flatMap((p) => [p.x, p.y]), arc.length + (round ? 0 : 1), true),
      ),
    }
    this.fovGeo.set(halfAngleDeg, geo)
    return geo
  }

  private tracks = new Map<string, TrackObjects>()
  private rings = new Map<string, LineSegments2>()
  // The high-value flag: a solid star.
  private starGeo = new THREE.ShapeGeometry(
    new THREE.Shape(
      Array.from({ length: 10 }, (_, i) => {
        const a = Math.PI / 2 + (i * Math.PI) / 5
        const r = i % 2 ? 1.9 : 4.6
        return new THREE.Vector2(Math.cos(a) * r, Math.sin(a) * r)
      }),
    ),
  )

  /** Every line's material, so each learns the window's size: their widths are in its pixels. */
  private lineMaterials = new Set<LineMaterial>()
  private lineMaterial(dashSize = 0, gapSize = 0) {
    const m = new LineMaterial({ linewidth: HAIRLINE, transparent: true, dashed: dashSize > 0, dashSize, gapSize })
    m.resolution.set(this.width, this.height)
    this.lineMaterials.add(m)
    return m
  }
  /** A line in the window's pixels, never culled: its points are rewritten every frame. */
  private line(material: LineMaterial) {
    const line = new LineSegments2(new LineSegmentsGeometry(), material)
    line.frustumCulled = false
    return line
  }

  constructor(canvas: HTMLCanvasElement) {
    // Same GPU as Cesium (which asks for high-performance), so dual-GPU laptops don't split the work.
    this.renderer = new THREE.WebGLRenderer({ canvas, alpha: true, antialias: true, powerPreference: 'high-performance' })
    // Supersampled 2x, as the globe under it is: drawn at twice the screen's pixels and smoothed by the browser
    // on the way down, so a hairline ellipse or a mark's edge has no stair steps even where MSAA is thin or absent.
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio * 2, 4))
    this.renderer.setClearColor(0x000000, 0)
  }

  /** A name tag's texture: the name in capitals, in ink, on a block of `color`, drawn at the buffer's density. */
  private tagTexture(text: string, color: number) {
    const key = `${text}|${color}`
    const held = this.tagTextures.get(key)
    if (held) return held
    const scale = Math.ceil(this.renderer.getPixelRatio())
    const hex = (c: number) => `#${c.toString(16).padStart(6, '0')}`
    const canvas = document.createElement('canvas')
    const ctx = canvas.getContext('2d')!
    ctx.font = TAG_FONT
    const label = text.toUpperCase()
    const width = Math.ceil(ctx.measureText(label).width) + TAG_PAD * 2
    canvas.width = width * scale
    canvas.height = TAG_H * scale
    ctx.scale(scale, scale)
    ctx.fillStyle = hex(color)
    ctx.fillRect(0, 0, width, TAG_H)
    ctx.font = TAG_FONT
    ctx.fillStyle = hex(INK)
    ctx.textBaseline = 'middle'
    ctx.fillText(label, TAG_PAD, TAG_H / 2 + 0.5)
    const texture = new THREE.CanvasTexture(canvas)
    texture.minFilter = THREE.LinearFilter
    texture.generateMipmaps = false
    texture.colorSpace = THREE.SRGBColorSpace
    const made = { texture, width }
    this.tagTextures.set(key, made)
    return made
  }

  private createSelection(): Selection {
    const group = new THREE.Group()
    const brackets = new THREE.Group()
    brackets.add(
      new THREE.Mesh(this.bracketEdgeGeo, new THREE.MeshBasicMaterial({ color: INK, transparent: true, opacity: 0.55 })),
      new THREE.Mesh(this.bracketGeo, new THREE.MeshBasicMaterial({ color: COLORS.text, transparent: true })),
    )
    const tag = new THREE.Mesh(this.tagGeo, new THREE.MeshBasicMaterial({ transparent: true }))
    group.add(brackets, tag)
    group.traverse((child) => (child.renderOrder = 2))
    return { group, brackets, tag, tagKey: null }
  }

  /**
   * Shows or hides the selection round a mark at window-space (x, y): the brackets, and the tag to their
   * right, its corner snapped to a whole pixel so the type stays sharp while the mark glides. A mark that keeps its
   * name unselected (starred, or in an emergency) has the tag alone.
   */
  private placeSelection(sel: Selection, selected: boolean, label: string | null, color: number, x: number, y: number) {
    sel.group.visible = selected || !!label
    if (!sel.group.visible) return
    sel.brackets.visible = selected
    sel.brackets.position.set(Math.round(x) - x, Math.round(y) - y, 0)
    sel.tag.visible = !!label
    if (!label) return
    const key = `${label}|${color}`
    const { texture, width } = this.tagTexture(label, color)
    if (sel.tagKey !== key) {
      const m = sel.tag.material as THREE.MeshBasicMaterial
      m.map = texture
      m.needsUpdate = true
      sel.tagKey = key
    }
    sel.tag.scale.set(width, TAG_H, 1)
    const left = Math.round(x) + BRACKET.half + TAG_GAP
    const top = Math.round(y - TAG_H / 2)
    sel.tag.position.set(left + width / 2 - x, top + TAG_H / 2 - y, 0)
  }

  resize(width: number, height: number) {
    this.width = width
    this.height = height
    this.renderer.setSize(width, height, false)
    for (const m of this.lineMaterials) m.resolution.set(width, height)
    this.camera.right = width
    this.camera.top = height
    this.camera.updateProjectionMatrix()
  }

  private create(): MarkerObjects {
    const group = new THREE.Group()
    const fov = new THREE.Group()
    const spin = new THREE.Group()
    const edge = new LineSegments2(undefined, this.lineMaterial())
    const cone = new THREE.Mesh(undefined, coneMaterial())
    const glyph = new THREE.Mesh(this.glyphGeo, glyphMaterial())
    setGlyph(glyph, { r: ASSET_R, fill: 0, core: LAMP, tick: [ASSET_R + 2, ASSET_R + 7] })
    glyph.renderOrder = 1
    const select = this.createSelection()
    // Render order: field of view under the mark, the selection on top. The field of
    // view is its own group, since it sits on the ground rather than at the asset.
    spin.add(edge, cone)
    fov.add(spin)
    group.add(glyph, select.group)
    this.scene.add(fov, group)
    return { group, fov, spin, edge, cone, glyph, select, halfAngleDeg: null, sidc: null }
  }

  update(items: ProjectedMarker[]) {
    const seen = new Set<string>()
    for (const m of items) {
      seen.add(m.id)
      let o = this.markers.get(m.id)
      if (!o) {
        o = this.create()
        this.markers.set(m.id, o)
      }
      o.group.position.set(m.x, this.height - m.y, 0)
      // Its NATO symbol, once its field is made; else (or with marks) the ring with a bright centre.
      const field = m.sidc ? fieldFor(m.sidc) : null
      const sidc = field ? m.sidc : null
      if (o.sidc !== sidc) {
        setGlyph(o.glyph, field ? { field, core: 0, tick: FIELD_TICK } : { shape: 'circle', core: LAMP, tick: [ASSET_R + 2, ASSET_R + 7] })
        o.sidc = sidc
      }
      setGlyph(o.glyph, { color: m.color, heading: m.heading, lamp: m.linkLost ? 0 : 1 })
      ;(o.edge.material as LineMaterial).color.setHex(m.color)
      const cone = (o.cone.material as THREE.ShaderMaterial).uniforms
      cone.uColor.value.setHex(m.color)
      // The field of view is shown for the selected asset only: a fleet's worth of them is clutter,
      // and the one the operator is looking at is the one whose coverage they want. Zoomed in, the
      // range is thousands of pixels: a translucent wash over the whole screen, which is pure
      // fill-rate and tells the operator nothing, so past a couple of screens' width it is skipped.
      const showRange = m.selected && m.rangePx > 0 && m.rangePx < 2 * Math.hypot(this.width, this.height)
      o.fov.visible = showRange
      if (showRange) {
        if (o.halfAngleDeg !== m.halfAngleDeg) {
          const geo = this.fovShape(m.halfAngleDeg)
          o.cone.geometry = geo.cone
          o.edge.geometry = geo.edge
          o.halfAngleDeg = m.halfAngleDeg
        }
        o.fov.position.set(m.fovX, this.height - m.fovY, 0)
        o.fov.scale.set(m.rangePx, m.rangePx * m.squash, 1)
        o.spin.rotation.z = -THREE.MathUtils.degToRad(m.heading)
        cone.uOpacity.value = m.dim ? 0.05 : 0.1
        ;(o.edge.material as LineMaterial).opacity = m.dim ? 0.25 : 0.55
      }
      this.placeSelection(o.select, m.selected, m.label, m.color, m.x, this.height - m.y)
      o.group.visible = true
    }
    for (const [id, o] of this.markers) {
      if (seen.has(id)) continue
      o.group.visible = false
      o.fov.visible = false
    }
  }

  private createTrack(): TrackObjects {
    const group = new THREE.Group()
    // The frame as one flat line, the ground showing through; unlike an asset's, no lamp. Transparent, with
    // renderOrder below, so tracks draw over the sensor cones.
    const glyph = new THREE.Mesh(this.glyphGeo, glyphMaterial())
    setGlyph(glyph, { r: TRACK_R, fill: 0 })
    const select = this.createSelection()
    // The flags, off the frame's upper corners, where the heading tick only passes on a diagonal: a solid square in
    // the hostile colour for a threat, a solid star for high value. Parts, not lights: no glow, no disc behind.
    const threat = new THREE.Group()
    const threatDot = new THREE.Mesh(this.glyphGeo, glyphMaterial())
    setGlyph(threatDot, { color: DISPOSITION_COLOR.hostile, shape: 'square', r: 2.2, fill: 1 })
    threat.add(threatDot)
    threat.position.set(TRACK_R * 1.6, TRACK_R * 1.6, 0)
    const highValue = new THREE.Group()
    highValue.add(new THREE.Mesh(this.starGeo, new THREE.MeshBasicMaterial({ color: COLORS.text, transparent: true })))
    highValue.position.set(-TRACK_R * 1.6, TRACK_R * 1.6, 0)
    group.add(glyph, threat, highValue)
    group.traverse((child) => (child.renderOrder = 1))
    group.add(select.group)
    // The ellipse's points move every frame, so each track has its own buffers: the outline, and a fan from
    // the centre (the last vertex) round it for the wash.
    const ring = this.line(this.lineMaterial(4, 3))
    const washGeo = new THREE.BufferGeometry()
    washGeo.setAttribute('position', new THREE.BufferAttribute(new Float32Array((ELLIPSE_POINTS + 1) * 3), 3))
    washGeo.setIndex(Array.from({ length: ELLIPSE_POINTS }, (_, i) => [ELLIPSE_POINTS, i, (i + 1) % ELLIPSE_POINTS]).flat())
    const wash = new THREE.Mesh(washGeo, new THREE.MeshBasicMaterial({ transparent: true, depthWrite: false }))
    wash.frustumCulled = false
    this.scene.add(wash, ring, group)
    return { group, glyph, select, threat, highValue, disposition: null, sidc: null, ring, wash }
  }

  /** Lays a track's ellipse on screen, or hides it. */
  private placeEllipse(o: TrackObjects, t: ProjectedTrack) {
    const shown = !!t.ellipse
    o.ring.visible = shown
    o.wash.visible = shown
    if (!t.ellipse) return
    const wash = o.wash.geometry.getAttribute('position') as THREE.BufferAttribute
    for (let i = 0; i < ELLIPSE_POINTS; i++) wash.setXYZ(i, t.ellipse[i * 2], this.height - t.ellipse[i * 2 + 1], 0)
    wash.setXYZ(ELLIPSE_POINTS, t.x, this.height - t.y, 0)
    wash.needsUpdate = true
    // Quiet unless selected; a stale one is dashed and fades as it ages and grows. (A gap of 0 is a solid line.)
    const fade = t.stale ? Math.max(0.3, 1 - t.age / 30) : 1
    const line = o.ring.material as LineMaterial
    line.opacity = (t.selected ? 0.7 : 0.35) * fade
    line.gapSize = t.stale ? 3 : 0
    setLine(o.ring, t.ellipse, ELLIPSE_POINTS, true, this.height)
    ;(o.wash.material as THREE.MeshBasicMaterial).opacity = (t.selected ? 0.06 : 0.035) * fade
  }

  updateTracks(items: ProjectedTrack[]) {
    const seen = new Set<string>()
    for (const t of items) {
      seen.add(t.id)
      let o = this.tracks.get(t.id)
      if (!o) {
        o = this.createTrack()
        this.tracks.set(t.id, o)
      }
      // Its frame by identity, or its NATO symbol once that symbol's field is made.
      const field = t.sidc ? fieldFor(t.sidc) : null
      const sidc = field ? t.sidc : null
      if (o.disposition !== t.disposition || o.sidc !== sidc) {
        const color = DISPOSITION_COLOR[t.disposition]
        setGlyph(o.glyph, field ? { field, color } : { shape: FRAME[t.disposition], color })
        ;(o.wash.material as THREE.MeshBasicMaterial).color.setHex(color)
        ;(o.ring.material as LineMaterial).color.setHex(color)
        o.disposition = t.disposition
        o.sidc = sidc
        // The flags sit off the frame's upper corners, further out round a NATO frame.
        const off = sidc ? 12 : TRACK_R * 1.6
        o.threat.position.set(off, off, 0)
        o.highValue.position.set(-off, off, 0)
      }
      o.group.position.set(t.x, this.height - t.y, 0)
      // The tick stands just off the frame's furthest point (the diamond's), so it reads the same on every shape.
      const moving = t.moving && !t.stale
      setGlyph(o.glyph, {
        // Stale: the frame in dashes, last known, rather than a fading blur.
        opacity: t.stale ? 0.7 : 1,
        dash: t.stale && !o.sidc ? 8 : 0,
        heading: t.heading,
        tick: moving ? (o.sidc ? FIELD_TICK : [TRACK_R * 1.3 + 2, TRACK_R * 1.3 + 7]) : [0, 0],
      })
      this.placeSelection(o.select, t.selected, t.label, DISPOSITION_COLOR[t.disposition], t.x, this.height - t.y)
      o.threat.visible = t.threat
      o.highValue.visible = t.highValue
      o.group.visible = true
      this.placeEllipse(o, t)
    }
    for (const [id, o] of this.tracks) {
      if (seen.has(id)) continue
      o.group.visible = false
      o.ring.visible = false
      o.wash.visible = false
    }
  }

  /** Brackets and a name tag for each of these, in window pixels (y down): a selected signal or point. */
  private tags = new Map<string, Selection>()
  updateTags(items: { key: string; x: number; y: number; label: string; color: number }[]) {
    const seen = new Set<string>()
    for (const t of items) {
      seen.add(t.key)
      let sel = this.tags.get(t.key)
      if (!sel) {
        sel = this.createSelection()
        this.scene.add(sel.group)
        this.tags.set(t.key, sel)
      }
      const y = this.height - t.y
      sel.group.position.set(t.x, y, 0)
      this.placeSelection(sel, true, t.label, t.color, t.x, y)
    }
    for (const [key, sel] of this.tags) if (!seen.has(key)) sel.group.visible = false
  }

  /** Draws these rings and hides any not among them. */
  updateRings(items: ProjectedRing[]) {
    const seen = new Set<string>()
    for (const r of items) {
      seen.add(r.key)
      let line = this.rings.get(r.key)
      if (!line) {
        line = this.line(this.lineMaterial(5, 4))
        this.scene.add(line)
        this.rings.set(r.key, line)
      }
      const m = line.material as LineMaterial
      m.color.setHex(r.color)
      m.opacity = r.opacity
      m.gapSize = r.dashed ? 4 : 0
      // Two points are a line of bearing, not a loop.
      const n = r.points.length / 2
      setLine(line, r.points, n, n > 2 && !r.open, this.height)
      line.visible = true
    }
    for (const [key, line] of this.rings) if (!seen.has(key)) line.visible = false
  }

  render() {
    this.renderer.render(this.scene, this.camera)
  }

  dispose() {
    for (const g of [this.glyphGeo, this.bracketGeo, this.bracketEdgeGeo, this.tagGeo]) g.dispose()
    for (const t of this.tagTextures.values()) t.texture.dispose()
    for (const g of this.fovGeo.values()) {
      g.cone.dispose()
      g.edge.dispose()
    }
    this.starGeo.dispose()
    for (const line of [...this.rings.values(), ...[...this.tracks.values()].map((o) => o.ring)]) line.geometry.dispose()
    for (const m of this.lineMaterials) m.dispose()
    this.renderer.dispose()
  }
}
