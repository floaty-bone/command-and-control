import * as THREE from 'three'
import { COLORS } from './tokens'

export interface ProjectedMarker {
  id: string
  x: number
  y: number
  heading: number
  color: number
  selected: boolean
  /** Sensor pickup radius, in screen pixels at this marker's position. */
  rangePx: number
}

interface MarkerObjects {
  group: THREE.Group
  ring: THREE.Mesh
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
  private height = 1

  private dotGeo = new THREE.CircleGeometry(4, 24)
  // Unit-radius sensor cone (60° field of view, nose-forward) and full-range ring; both
  // scaled per-marker by the sensor's pixel radius at render time.
  private coneGeo = (() => {
    const s = new THREE.Shape()
    s.moveTo(0, 0)
    s.absarc(0, 0, 1, Math.PI / 2 - Math.PI / 6, Math.PI / 2 + Math.PI / 6, false)
    s.closePath()
    return new THREE.ShapeGeometry(s)
  })()
  private ringGeo = new THREE.RingGeometry(0.985, 1, 64)
  private cageGeo = new THREE.OctahedronGeometry(14)

  constructor(canvas: HTMLCanvasElement) {
    // Same GPU as Cesium (which asks for high-performance), so dual-GPU laptops don't split the work.
    this.renderer = new THREE.WebGLRenderer({ canvas, alpha: true, antialias: true, powerPreference: 'high-performance' })
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2))
    this.renderer.setClearColor(0x000000, 0)
  }

  resize(width: number, height: number) {
    this.height = height
    this.renderer.setSize(width, height, false)
    this.camera.right = width
    this.camera.top = height
    this.camera.updateProjectionMatrix()
  }

  private create(): MarkerObjects {
    const group = new THREE.Group()
    const ring = new THREE.Mesh(
      this.ringGeo,
      new THREE.MeshBasicMaterial({ transparent: true, opacity: 0.55 }),
    )
    const cone = new THREE.Mesh(
      this.coneGeo,
      new THREE.MeshBasicMaterial({ transparent: true, opacity: 0.12 }),
    )
    const dot = new THREE.Mesh(this.dotGeo, new THREE.MeshBasicMaterial())
    const cage = new THREE.Mesh(
      this.cageGeo,
      new THREE.MeshBasicMaterial({ color: COLORS.accent, wireframe: true }),
    )
    // Render order: range ring/cone under the click-target dot, selection cage on top.
    group.add(ring, cone, dot, cage)
    this.scene.add(group)
    return { group, ring, cone, dot, cage }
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
      ;(o.ring.material as THREE.MeshBasicMaterial).color.setHex(m.color)
      ;(o.cone.material as THREE.MeshBasicMaterial).color.setHex(m.color)
      o.cone.rotation.z = -THREE.MathUtils.degToRad(m.heading)
      o.ring.scale.setScalar(Math.max(m.rangePx, 0))
      o.cone.scale.setScalar(Math.max(m.rangePx, 0))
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

  render() {
    this.renderer.render(this.scene, this.camera)
  }

  dispose() {
    this.dotGeo.dispose()
    this.coneGeo.dispose()
    this.ringGeo.dispose()
    this.cageGeo.dispose()
    this.renderer.dispose()
  }
}
