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
  selected: boolean
}

const TRACK_R = 9 // px: nominal frame radius
const STROKE = 1.75 // px: frame and heading-tick line weight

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
      return around(96, (a) => TRACK_R * (1 + 0.22 * Math.cos(4 * a)))
  }
}

/** A stroked outline: the shape with a slightly shrunk copy of itself cut out as a hole. */
const frameGeometry = (frame: Frame) => {
  const outer = framePoints(frame)
  const shape = new THREE.Shape(outer)
  const inset = 1 - STROKE / TRACK_R
  shape.holes.push(new THREE.Path(outer.map((p) => p.clone().multiplyScalar(inset)).reverse()))
  return new THREE.ShapeGeometry(shape)
}

interface TrackObjects {
  group: THREE.Group
  fill: THREE.Mesh
  frame: THREE.Mesh
  tick: THREE.Mesh
  cage: THREE.Mesh
  disposition: Disposition | null
}

export interface ProjectedMarker {
  id: string
  x: number
  y: number
  heading: number
  color: number
  selected: boolean
  /** Sensor pickup radius, in screen pixels at this marker's position; only drawn when selected. */
  rangePx: number
}

interface MarkerObjects {
  group: THREE.Group
  /** The cone's outline: the two edges and the arc between them. */
  edge: THREE.LineLoop
  cone: THREE.Mesh
  dot: THREE.Mesh
  cage: THREE.Mesh
}

/**
 * Transparent Three.js layer drawn on top of the Cesium globe. Markers are
 * positioned in screen space from Cesium's projection each frame. The aircraft
 * body itself is a real 3D Cesium entity (see MapView); this layer only draws
 * the ground-plane sensor footprint, a click target dot, and the selection cage.
 */
export class MarkerOverlay {
  private renderer: THREE.WebGLRenderer
  private scene = new THREE.Scene()
  private camera = new THREE.OrthographicCamera(0, 1, 1, 0, -100, 100)
  private markers = new Map<string, MarkerObjects>()
  private width = 1
  private height = 1

  private dotGeo = new THREE.CircleGeometry(4, 24)
  // Unit-radius sensor cone (60° field of view, nose-forward), scaled per-marker by the sensor's
  // pixel radius at render time: a faint fill, and its outline as a line, not a mesh band: a
  // band is a fixed fraction of the radius, so zoomed in it swelled into a thick soft stripe.
  // A line stays one pixel at any size.
  private coneGeo = (() => {
    const s = new THREE.Shape()
    s.moveTo(0, 0)
    s.absarc(0, 0, 1, Math.PI / 2 - Math.PI / 6, Math.PI / 2 + Math.PI / 6, false)
    s.closePath()
    return new THREE.ShapeGeometry(s)
  })()
  private edgeGeo = new THREE.BufferGeometry().setFromPoints([
    new THREE.Vector3(0, 0, 0),
    ...Array.from({ length: 25 }, (_, i) => {
      const a = Math.PI / 2 - Math.PI / 6 + (i / 24) * (Math.PI / 3)
      return new THREE.Vector3(Math.cos(a), Math.sin(a), 0)
    }),
  ])
  private cageGeo = new THREE.OctahedronGeometry(14)

  private tracks = new Map<string, TrackObjects>()
  private frameGeo = Object.fromEntries(
    (['circle', 'diamond', 'square', 'quatrefoil'] as const).map((f) => [f, frameGeometry(f)]),
  ) as Record<Frame, THREE.ShapeGeometry>
  private fillGeo = Object.fromEntries(
    (['circle', 'diamond', 'square', 'quatrefoil'] as const).map((f) => [f, new THREE.ShapeGeometry(new THREE.Shape(framePoints(f)))]),
  ) as Record<Frame, THREE.ShapeGeometry>
  // Heading tick: a short stroke standing off the frame, pointing the way the contact is moving.
  private tickGeo = new THREE.PlaneGeometry(STROKE, TRACK_R * 0.9).translate(0, TRACK_R * 1.75, 0)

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
    const edge = new THREE.LineLoop(this.edgeGeo, new THREE.LineBasicMaterial({ transparent: true, opacity: 0.7 }))
    const cone = new THREE.Mesh(
      this.coneGeo,
      new THREE.MeshBasicMaterial({ transparent: true, opacity: 0.12 }),
    )
    const dot = new THREE.Mesh(this.dotGeo, new THREE.MeshBasicMaterial())
    const cage = new THREE.Mesh(
      this.cageGeo,
      new THREE.MeshBasicMaterial({ color: COLORS.accent, wireframe: true }),
    )
    // Render order: sensor cone under the click-target dot, selection cage on top.
    group.add(edge, cone, dot, cage)
    this.scene.add(group)
    return { group, edge, cone, dot, cage }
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
      o.cone.rotation.z = -THREE.MathUtils.degToRad(m.heading)
      // The sensor cone is shown for the selected asset only: a fleet's worth of them is clutter,
      // and the one the operator is looking at is the one whose coverage they want. Zoomed in, the
      // range is thousands of pixels: a translucent wash over the whole screen, which is pure
      // fill-rate and tells the operator nothing, so past a couple of screens' width it is skipped.
      const showRange = m.selected && m.rangePx > 0 && m.rangePx < 2 * Math.hypot(this.width, this.height)
      o.edge.visible = showRange
      o.cone.visible = showRange
      o.edge.scale.setScalar(showRange ? m.rangePx : 0)
      o.cone.scale.setScalar(showRange ? m.rangePx : 0)
      o.edge.rotation.z = o.cone.rotation.z
      o.cage.visible = m.selected
      o.cage.rotation.x = time * 0.8
      o.cage.rotation.y = time * 1.1
      const pulse = m.selected ? 1 + 0.15 * Math.sin(time * 3) : 1
      o.dot.scale.setScalar(m.selected ? 1.5 * pulse : 1)
      o.group.visible = true
    }
    for (const [id, o] of this.markers) {
      if (!seen.has(id)) o.group.visible = false
    }
  }

  private createTrack(): TrackObjects {
    const group = new THREE.Group()
    // A faint wash inside the frame: enough to lift the symbol off busy terrain, not enough to
    // read as a filled (and so, by convention, different) symbol.
    const fill = new THREE.Mesh(undefined, new THREE.MeshBasicMaterial({ transparent: true, opacity: 0.18 }))
    // Transparent (at full opacity) only so these join the transparent pass, which three.js draws
    // after every opaque mesh: with renderOrder below, that puts tracks over the asset layer's
    // translucent sensor cones rather than under them.
    const frame = new THREE.Mesh(undefined, new THREE.MeshBasicMaterial({ transparent: true }))
    const tick = new THREE.Mesh(this.tickGeo, new THREE.MeshBasicMaterial({ transparent: true }))
    const cage = new THREE.Mesh(
      this.cageGeo,
      new THREE.MeshBasicMaterial({ color: COLORS.accent, wireframe: true, transparent: true }),
    )
    group.add(fill, frame, tick, cage)
    for (const child of group.children) child.renderOrder = 1
    this.scene.add(group)
    return { group, fill, frame, tick, cage, disposition: null }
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
        o.fill.geometry = this.fillGeo[frame]
        const color = DISPOSITION_COLOR[t.disposition]
        for (const m of [o.fill, o.frame, o.tick]) (m.material as THREE.MeshBasicMaterial).color.setHex(color)
        o.disposition = t.disposition
      }
      o.group.position.set(t.x, this.height - t.y, 0)
      ;(o.frame.material as THREE.MeshBasicMaterial).opacity = t.stale ? 0.4 : 1
      ;(o.fill.material as THREE.MeshBasicMaterial).opacity = t.stale ? 0.06 : 0.18
      o.tick.visible = t.moving && !t.stale
      o.tick.rotation.z = -THREE.MathUtils.degToRad(t.heading)
      o.cage.visible = t.selected
      o.cage.rotation.x = time * 0.8
      o.cage.rotation.y = time * 1.1
      o.group.visible = true
    }
    for (const [id, o] of this.tracks) {
      if (!seen.has(id)) o.group.visible = false
    }
  }

  render() {
    this.renderer.render(this.scene, this.camera)
  }

  dispose() {
    this.dotGeo.dispose()
    this.coneGeo.dispose()
    this.edgeGeo.dispose()
    this.cageGeo.dispose()
    this.tickGeo.dispose()
    for (const g of [...Object.values(this.frameGeo), ...Object.values(this.fillGeo)]) g.dispose()
    this.renderer.dispose()
  }
}
