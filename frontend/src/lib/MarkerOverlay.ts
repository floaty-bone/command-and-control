import * as THREE from 'three'
import { FRAME, type Disposition, type Frame } from '../data/disposition'
import { COLORS, DISPOSITION_COLOR } from './tokens'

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
}

const TRACK_R = 5 // px: nominal mark radius
const STROKE = 1.25 // px: heading-tick line weight

/** Outline of each frame, as points round the centre, sized so all four read as the same size. */
const framePoints = (frame: Frame): THREE.Vector2[] => {
  const around = (n: number, r: (a: number) => number) =>
    Array.from({ length: n }, (_, i) => {
      const a = (i / n) * Math.PI * 2
      return new THREE.Vector2(Math.cos(a) * r(a), Math.sin(a) * r(a))
    })
  switch (frame) {
    case 'circle':
      return around(48, () => TRACK_R)
    case 'diamond':
      return around(4, () => TRACK_R * 1.3)
    case 'square':
      return around(4, () => TRACK_R * 1.2).map((p) => p.rotateAround(new THREE.Vector2(), Math.PI / 4))
    case 'quatrefoil':
      // Four lobes on the axes: a polar rose, which every ray from the centre crosses once, so
      // shrinking it toward the centre (below) still gives an even stroke.
      return around(96, (a) => TRACK_R * (1 + 0.18 * Math.cos(4 * a)))
  }
}

const KEYLINE = 1 // px: the dark edge round a mark, which keeps it crisp on any terrain

/** A solid mark in the frame's shape, `edge` px larger all round for the keyline under it. */
const frameGeometry = (frame: Frame, edge = 0) =>
  new THREE.ShapeGeometry(new THREE.Shape(framePoints(frame).map((p) => p.multiplyScalar(1 + edge / TRACK_R))))

interface TrackObjects {
  group: THREE.Group
  keyline: THREE.Mesh
  frame: THREE.Mesh
  tick: THREE.Mesh
  cage: THREE.Mesh
  /** The flags, each a mark over a dark disc that parts it from the frame and the ground. */
  threat: THREE.Group
  highValue: THREE.Group
  disposition: Disposition | null
  /** The error ellipse, in window space rather than in the group: a hairline round it and a faint wash inside. */
  ring: THREE.LineLoop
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
  /** Field of view either side of the heading, in degrees; 180 is all the way round. */
  halfAngleDeg: number
  /** A degraded sensor, drawn fainter than a working one. */
  dim: boolean
  /** How much shorter than wide a circle on the ground looks from the camera's pitch. */
  squash: number
}

interface MarkerObjects {
  group: THREE.Group
  /** The field of view, laid on the ground: scaled to range and flattened by the camera's pitch. */
  fov: THREE.Group
  /** Turns the shape to the heading, inside the flattening, so it turns as the ground would. */
  spin: THREE.Group
  /** The outline: the two edges and the arc between them, or just the rim when it sees all round. */
  edge: THREE.LineLoop
  cone: THREE.Mesh
  halfAngleDeg: number | null
  dot: THREE.Mesh
  /** A dark ring under the dot, so it reads as one sharp mark rather than melting into its body and the ground. */
  dotEdge: THREE.Mesh
  cage: THREE.Mesh
}

/**
 * Transparent Three.js layer drawn on top of the Cesium globe. Markers are
 * positioned in screen space from Cesium's projection each frame. The aircraft
 * body itself is a real 3D Cesium entity (see MapView); this layer only draws
 * the ground-plane sensor field of view, a click target dot, and the selection cage.
 */
export class MarkerOverlay {
  private renderer: THREE.WebGLRenderer
  private scene = new THREE.Scene()
  private camera = new THREE.OrthographicCamera(0, 1, 1, 0, -100, 100)
  private markers = new Map<string, MarkerObjects>()
  private width = 1
  private height = 1

  private dotGeo = new THREE.CircleGeometry(4, 24)
  private dotEdgeGeo = new THREE.CircleGeometry(4 + KEYLINE, 24)
  // Unit-radius field-of-view shapes (nose-forward), one per half angle, scaled per marker by the
  // sensor's pixel radius at render time: a faint fill, and its outline as a line, not a mesh band:
  // a band is a fixed fraction of the radius, so zoomed in it swelled into a thick soft stripe.
  // A line stays one pixel at any size.
  private fovGeo = new Map<number, { cone: THREE.ShapeGeometry; edge: THREE.BufferGeometry }>()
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
      edge: new THREE.BufferGeometry().setFromPoints(round ? arc : [new THREE.Vector3(0, 0, 0), ...arc]),
    }
    this.fovGeo.set(halfAngleDeg, geo)
    return geo
  }
  private cageGeo = new THREE.OctahedronGeometry(14)

  private tracks = new Map<string, TrackObjects>()
  private rings = new Map<string, THREE.LineLoop>()
  private frameGeo = Object.fromEntries(
    (['circle', 'diamond', 'square', 'quatrefoil'] as const).map((f) => [f, frameGeometry(f)]),
  ) as Record<Frame, THREE.ShapeGeometry>
  private keylineGeo = Object.fromEntries(
    (['circle', 'diamond', 'square', 'quatrefoil'] as const).map((f) => [f, frameGeometry(f, KEYLINE)]),
  ) as Record<Frame, THREE.ShapeGeometry>
  // Heading tick: a short hairline standing off the mark, pointing the way the contact is moving.
  private tickGeo = new THREE.PlaneGeometry(STROKE, 5).translate(0, TRACK_R * 1.3 + 4.5, 0)
  // Flag marks, off the frame's upper corners, where the heading tick only passes on a diagonal.
  private flagBackGeo = new THREE.CircleGeometry(5.5, 24)
  private threatGeo = new THREE.CircleGeometry(3.5, 24)
  private starGeo = new THREE.ShapeGeometry(
    new THREE.Shape(
      Array.from({ length: 10 }, (_, i) => {
        const a = Math.PI / 2 + (i * Math.PI) / 5
        const r = i % 2 ? 1.9 : 4.6
        return new THREE.Vector2(Math.cos(a) * r, Math.sin(a) * r)
      }),
    ),
  )

  constructor(canvas: HTMLCanvasElement) {
    // Same GPU as Cesium (which asks for high-performance), so dual-GPU laptops don't split the work.
    this.renderer = new THREE.WebGLRenderer({ canvas, alpha: true, antialias: true, powerPreference: 'high-performance' })
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2))
    this.renderer.setClearColor(0x000000, 0)
  }

  resize(width: number, height: number) {
    this.width = width
    this.height = height
    this.renderer.setSize(width, height, false)
    this.camera.right = width
    this.camera.top = height
    this.camera.updateProjectionMatrix()
  }

  private create(): MarkerObjects {
    const group = new THREE.Group()
    const fov = new THREE.Group()
    const spin = new THREE.Group()
    const edge = new THREE.LineLoop(undefined, new THREE.LineBasicMaterial({ transparent: true, opacity: 0.7 }))
    const cone = new THREE.Mesh(undefined, new THREE.MeshBasicMaterial({ transparent: true, opacity: 0.12 }))
    // Transparent (at full opacity) so it is drawn in the same pass as its edge, and after it.
    const dot = new THREE.Mesh(this.dotGeo, new THREE.MeshBasicMaterial({ transparent: true }))
    const dotEdge = new THREE.Mesh(this.dotEdgeGeo, new THREE.MeshBasicMaterial({ color: COLORS.bg, transparent: true, opacity: 0.7 }))
    dot.renderOrder = 1
    const cage = new THREE.Mesh(
      this.cageGeo,
      new THREE.MeshBasicMaterial({ color: COLORS.accent, wireframe: true }),
    )
    // Render order: field of view under the click-target dot, selection cage on top. The field of
    // view is its own group, since it sits on the ground rather than at the asset.
    spin.add(edge, cone)
    fov.add(spin)
    group.add(dotEdge, dot, cage)
    this.scene.add(fov, group)
    return { group, fov, spin, edge, cone, dot, dotEdge, cage, halfAngleDeg: null }
  }

  update(items: ProjectedMarker[], time: number) {
    const seen = new Set<string>()
    for (const m of items) {
      seen.add(m.id)
      let o = this.markers.get(m.id)
      if (!o) {
        o = this.create()
        this.markers.set(m.id, o)
      }
      o.group.position.set(m.x, this.height - m.y, 0)
      ;(o.dot.material as THREE.MeshBasicMaterial).color.setHex(m.color)
      ;(o.edge.material as THREE.LineBasicMaterial).color.setHex(m.color)
      ;(o.cone.material as THREE.MeshBasicMaterial).color.setHex(m.color)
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
        ;(o.cone.material as THREE.MeshBasicMaterial).opacity = m.dim ? 0.05 : 0.12
        ;(o.edge.material as THREE.LineBasicMaterial).opacity = m.dim ? 0.3 : 0.7
      }
      o.cage.visible = m.selected
      o.cage.rotation.x = time * 0.8
      o.cage.rotation.y = time * 1.1
      const pulse = m.selected ? 1 + 0.15 * Math.sin(time * 3) : 1
      o.dot.scale.setScalar(m.selected ? 1.5 * pulse : 1)
      o.dotEdge.scale.copy(o.dot.scale)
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
    // A small solid mark with a dark edge, like an asset's dot: an outline with a tinted wash read as a hazy blob
    // on grey terrain, where a solid mark stays sharp on light and dark ground alike.
    const keyline = new THREE.Mesh(undefined, new THREE.MeshBasicMaterial({ color: COLORS.bg, transparent: true, opacity: 0.7 }))
    // Transparent (at full opacity) only so these join the transparent pass, which three.js draws
    // after every opaque mesh: with renderOrder below, that puts tracks over the asset layer's
    // translucent sensor cones rather than under them.
    const frame = new THREE.Mesh(undefined, new THREE.MeshBasicMaterial({ transparent: true }))
    const tick = new THREE.Mesh(this.tickGeo, new THREE.MeshBasicMaterial({ transparent: true }))
    const cage = new THREE.Mesh(
      this.cageGeo,
      new THREE.MeshBasicMaterial({ color: COLORS.accent, wireframe: true, transparent: true }),
    )
    const flag = (geo: THREE.BufferGeometry, color: number, x: number) => {
      const mark = new THREE.Group()
      const back = new THREE.Mesh(this.flagBackGeo, new THREE.MeshBasicMaterial({ color: COLORS.bg, transparent: true, opacity: 0.85 }))
      mark.add(back, new THREE.Mesh(geo, new THREE.MeshBasicMaterial({ color, transparent: true })))
      mark.position.set(x, TRACK_R * 1.6, 0)
      return mark
    }
    const threat = flag(this.threatGeo, COLORS.red, TRACK_R * 1.6)
    const highValue = flag(this.starGeo, COLORS.text, -TRACK_R * 1.6)
    group.add(keyline, frame, tick, cage, threat, highValue)
    group.traverse((child) => (child.renderOrder = 1))
    // The ellipse's points move every frame, so each track has its own buffers: the outline, and a fan from
    // the centre (the last vertex) round it for the wash.
    const ringGeo = new THREE.BufferGeometry()
    ringGeo.setAttribute('position', new THREE.BufferAttribute(new Float32Array(ELLIPSE_POINTS * 3), 3))
    const ring = new THREE.LineLoop(ringGeo, new THREE.LineDashedMaterial({ transparent: true, dashSize: 4, gapSize: 3 }))
    const washGeo = new THREE.BufferGeometry()
    washGeo.setAttribute('position', new THREE.BufferAttribute(new Float32Array((ELLIPSE_POINTS + 1) * 3), 3))
    washGeo.setIndex(Array.from({ length: ELLIPSE_POINTS }, (_, i) => [ELLIPSE_POINTS, i, (i + 1) % ELLIPSE_POINTS]).flat())
    const wash = new THREE.Mesh(washGeo, new THREE.MeshBasicMaterial({ transparent: true, depthWrite: false }))
    for (const m of [ring, wash]) m.frustumCulled = false
    this.scene.add(wash, ring, group)
    return { group, keyline, frame, tick, cage, threat, highValue, disposition: null, ring, wash }
  }

  /** Lays a track's ellipse on screen, or hides it. */
  private placeEllipse(o: TrackObjects, t: ProjectedTrack) {
    const shown = !!t.ellipse
    o.ring.visible = shown
    o.wash.visible = shown
    if (!t.ellipse) return
    const ring = o.ring.geometry.getAttribute('position') as THREE.BufferAttribute
    const wash = o.wash.geometry.getAttribute('position') as THREE.BufferAttribute
    for (let i = 0; i < ELLIPSE_POINTS; i++) {
      const x = t.ellipse[i * 2]
      const y = this.height - t.ellipse[i * 2 + 1]
      ring.setXYZ(i, x, y, 0)
      wash.setXYZ(i, x, y, 0)
    }
    wash.setXYZ(ELLIPSE_POINTS, t.x, this.height - t.y, 0)
    ring.needsUpdate = true
    wash.needsUpdate = true
    // Quiet unless selected; a stale one is dashed and fades as it ages and grows.
    const fade = t.stale ? Math.max(0.3, 1 - t.age / 30) : 1
    const line = o.ring.material as THREE.LineDashedMaterial
    line.opacity = (t.selected ? 0.7 : 0.35) * fade
    line.gapSize = t.stale ? 3 : 0
    if (t.stale) o.ring.computeLineDistances()
    ;(o.wash.material as THREE.MeshBasicMaterial).opacity = (t.selected ? 0.1 : 0.06) * fade
  }

  updateTracks(items: ProjectedTrack[], time: number) {
    const seen = new Set<string>()
    for (const t of items) {
      seen.add(t.id)
      let o = this.tracks.get(t.id)
      if (!o) {
        o = this.createTrack()
        this.tracks.set(t.id, o)
      }
      if (o.disposition !== t.disposition) {
        const frame = FRAME[t.disposition]
        o.frame.geometry = this.frameGeo[frame]
        o.keyline.geometry = this.keylineGeo[frame]
        const color = DISPOSITION_COLOR[t.disposition]
        for (const m of [o.frame, o.tick, o.wash]) (m.material as THREE.MeshBasicMaterial).color.setHex(color)
        ;(o.ring.material as THREE.LineDashedMaterial).color.setHex(color)
        o.disposition = t.disposition
      }
      o.group.position.set(t.x, this.height - t.y, 0)
      ;(o.frame.material as THREE.MeshBasicMaterial).opacity = t.stale ? 0.45 : 1
      ;(o.keyline.material as THREE.MeshBasicMaterial).opacity = t.stale ? 0.3 : 0.7
      o.tick.visible = t.moving && !t.stale
      o.tick.rotation.z = -THREE.MathUtils.degToRad(t.heading)
      o.cage.visible = t.selected
      o.cage.rotation.x = time * 0.8
      o.cage.rotation.y = time * 1.1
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

  /** Draws these rings and hides any not among them. */
  updateRings(items: ProjectedRing[]) {
    const seen = new Set<string>()
    for (const r of items) {
      seen.add(r.key)
      const n = r.points.length / 2
      let line = this.rings.get(r.key)
      const held = line?.geometry.getAttribute('position') as THREE.BufferAttribute | undefined
      if (!line || !held || held.count !== n) {
        if (line) {
          this.scene.remove(line)
          line.geometry.dispose()
        }
        const geo = new THREE.BufferGeometry()
        geo.setAttribute('position', new THREE.BufferAttribute(new Float32Array(n * 3), 3))
        line = new THREE.LineLoop(geo, new THREE.LineDashedMaterial({ transparent: true, dashSize: 5, gapSize: 4 }))
        line.frustumCulled = false
        this.scene.add(line)
        this.rings.set(r.key, line)
      }
      const at = line.geometry.getAttribute('position') as THREE.BufferAttribute
      for (let i = 0; i < n; i++) at.setXYZ(i, r.points[i * 2], this.height - r.points[i * 2 + 1], 0)
      at.needsUpdate = true
      const m = line.material as THREE.LineDashedMaterial
      m.color.setHex(r.color)
      m.opacity = r.opacity
      m.gapSize = r.dashed ? 4 : 0
      if (r.dashed) line.computeLineDistances()
      line.visible = true
    }
    for (const [key, line] of this.rings) if (!seen.has(key)) line.visible = false
  }

  render() {
    this.renderer.render(this.scene, this.camera)
  }

  dispose() {
    this.dotGeo.dispose()
    this.dotEdgeGeo.dispose()
    for (const g of this.fovGeo.values()) {
      g.cone.dispose()
      g.edge.dispose()
    }
    this.cageGeo.dispose()
    this.tickGeo.dispose()
    for (const g of [this.flagBackGeo, this.threatGeo, this.starGeo]) g.dispose()
    for (const g of [...Object.values(this.frameGeo), ...Object.values(this.keylineGeo)]) g.dispose()
    this.renderer.dispose()
  }
}
