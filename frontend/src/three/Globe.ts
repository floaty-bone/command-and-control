import * as THREE from 'three'
import {
  IMAGERY_URL,
  TERRAIN_EXAGGERATION,
  TERRAIN_URL,
  WGS84_A,
  WGS84_B,
  geodeticToEcef,
  loadElevation,
  loadImagery,
  tileToLat,
  tileToLon,
  tileWidthMeters,
} from './geo'

const ROOT_LEVEL = 2 // 16 root tiles: the globe reads as a sphere from the first frame
const MAX_LEVEL = 15 // the Terrarium elevation source's deepest level
const ELEV_MIN_LEVEL = 4 // below this, relief is smaller than a pixel
const SEG = 24 // quads per tile edge
// Subdivide while a tile covers more than this many screen pixels, i.e. aim for roughly
// one tile texel per pixel. Drives both detail and how many tiles are in flight.
const TILE_PIXELS = 320
const MAX_IN_FLIGHT = 10
const EVICT_AFTER_FRAMES = 240

type State = 'idle' | 'loading' | 'ready' | 'failed'

class TileNode {
  children: TileNode[] | null = null
  mesh: THREE.Mesh | null = null
  state: State = 'idle'
  lastUsed = 0
  abort: AbortController | null = null
  readonly center = new THREE.Vector3()
  readonly normal = new THREE.Vector3()
  radius: number

  constructor(
    readonly level: number,
    readonly x: number,
    readonly y: number,
  ) {
    const lon = (tileToLon(x, level) + tileToLon(x + 1, level)) / 2
    const lat = (tileToLat(y, level) + tileToLat(y + 1, level)) / 2
    geodeticToEcef(lon, lat, 0, this.center)
    this.normal.copy(this.center).normalize()
    // Corner distance bounds the patch, plus slack for terrain. Kept proportional: a
    // fixed allowance would dwarf a deep tile's own radius and defeat culling entirely.
    const corner = geodeticToEcef(tileToLon(x, level), tileToLat(y, level), 0, new THREE.Vector3())
    const cornerDistance = corner.distanceTo(this.center)
    this.radius = cornerDistance * 1.05 + Math.min(cornerDistance * 0.2, 20_000) + 500
  }

  get key() {
    return `${this.level}/${this.x}/${this.y}`
  }
}

/**
 * A streaming WGS84 globe: Web Mercator imagery and Terrarium elevation tiles on a
 * quadtree that subdivides toward the camera by screen-space error.
 *
 * Deliberately a fraction of what Cesium does — no imagery layer blending, no tile
 * skirts (so LOD seams can show hairline cracks), and Mercator's ±85° limit leaves
 * the poles to the base ellipsoid.
 */
export class Globe {
  readonly group = new THREE.Group()
  private roots: TileNode[] = []
  private nodes = new Map<string, TileNode>()
  private visible = new Set<TileNode>()
  private queue: TileNode[] = []
  private inFlight = 0
  private frame = 0
  private frustum = new THREE.Frustum()
  private projScreen = new THREE.Matrix4()
  private scratch = new THREE.Vector3()
  private bounds = new THREE.Sphere()
  private base: THREE.Mesh

  constructor() {
    // Stands in for tiles that have not arrived yet, and for the poles Mercator omits.
    const geo = new THREE.SphereGeometry(1, 64, 48)
    geo.scale(WGS84_A * 0.999, WGS84_A * 0.999, WGS84_B * 0.999)
    this.base = new THREE.Mesh(geo, new THREE.MeshStandardMaterial({ color: 0x2c2c2e, roughness: 1 }))
    this.group.add(this.base)

    const n = 2 ** ROOT_LEVEL
    for (let y = 0; y < n; y++) {
      for (let x = 0; x < n; x++) {
        const node = new TileNode(ROOT_LEVEL, x, y)
        this.nodes.set(node.key, node)
        this.roots.push(node)
      }
    }
  }

  /** Choose and show the tile set for this camera. Call once per frame. */
  update(camera: THREE.PerspectiveCamera, screenHeight: number) {
    this.frame++
    for (const node of this.visible) if (node.mesh) node.mesh.visible = false
    this.visible.clear()

    this.projScreen.multiplyMatrices(camera.projectionMatrix, camera.matrixWorldInverse)
    this.frustum.setFromProjectionMatrix(this.projScreen)
    // Pixels of screen-space error per metre of geometric error at unit distance.
    const pixelsPerMetre = screenHeight / (2 * Math.tan((camera.fov * Math.PI) / 360))

    for (const root of this.roots) this.select(root, camera, pixelsPerMetre)
    this.pump()
    if (this.frame % 120 === 0) this.evict()
  }

  private select(node: TileNode, camera: THREE.PerspectiveCamera, pixelsPerMetre: number) {
    this.bounds.set(node.center, node.radius)
    if (!this.frustum.intersectsSphere(this.bounds)) return
    // Drop tiles on the far side of the globe.
    if (node.level >= 3) {
      const above = this.scratch.subVectors(camera.position, node.center).dot(node.normal)
      if (above < -node.radius) return
    }

    node.lastUsed = this.frame
    const distance = Math.max(1, camera.position.distanceTo(node.center) - node.radius)
    const onScreen = tileWidthMeters(node.level) * (pixelsPerMetre / distance)

    if (node.level < MAX_LEVEL && onScreen > TILE_PIXELS) {
      const children = this.ensureChildren(node)
      if (children.every((c) => c.state === 'ready')) {
        for (const c of children) this.select(c, camera, pixelsPerMetre)
        return
      }
    }

    if (node.state === 'ready' && node.mesh) {
      node.mesh.visible = true
      this.visible.add(node)
    } else {
      this.request(node)
    }
  }

  private ensureChildren(node: TileNode) {
    if (!node.children) {
      node.children = []
      for (let dy = 0; dy < 2; dy++) {
        for (let dx = 0; dx < 2; dx++) {
          const key = `${node.level + 1}/${node.x * 2 + dx}/${node.y * 2 + dy}`
          let child = this.nodes.get(key)
          if (!child) {
            child = new TileNode(node.level + 1, node.x * 2 + dx, node.y * 2 + dy)
            this.nodes.set(key, child)
          }
          node.children.push(child)
        }
      }
    }
    for (const c of node.children) {
      c.lastUsed = this.frame
      this.request(c)
    }
    return node.children
  }

  private request(node: TileNode) {
    if (node.state !== 'idle') return
    node.state = 'loading'
    this.queue.push(node)
  }

  private pump() {
    // Selection order is roughly front-to-back, so draining the queue in order
    // already favours what the camera is pointed at.
    while (this.inFlight < MAX_IN_FLIGHT && this.queue.length > 0) {
      const node = this.queue.shift()!
      this.inFlight++
      this.build(node).finally(() => {
        this.inFlight--
      })
    }
  }

  private async build(node: TileNode) {
    const abort = new AbortController()
    node.abort = abort
    try {
      const [texture, elevation] = await Promise.all([
        loadImagery(IMAGERY_URL(node.level, node.x, node.y), abort.signal),
        node.level >= ELEV_MIN_LEVEL
          ? loadElevation(TERRAIN_URL(node.level, node.x, node.y), SEG + 1, abort.signal).catch(() => null)
          : null,
      ])
      if (abort.signal.aborted) {
        texture.dispose()
        return
      }
      const mesh = new THREE.Mesh(
        this.geometry(node, elevation),
        new THREE.MeshStandardMaterial({ map: texture, roughness: 1 }),
      )
      mesh.position.copy(node.center)
      mesh.visible = false
      node.mesh = mesh
      node.state = 'ready'
      this.group.add(mesh)
    } catch (err) {
      if (!abort.signal.aborted) {
        node.state = 'failed'
        console.error('[Globe] tile failed', node.key, err)
      }
    } finally {
      node.abort = null
    }
  }

  /** Curved tile patch, built relative to the tile centre to keep float32 precision usable. */
  private geometry(node: TileNode, elevation: Float32Array | null) {
    const size = SEG + 1
    const positions = new Float32Array(size * size * 3)
    const uvs = new Float32Array(size * size * 2)
    const p = new THREE.Vector3()
    for (let j = 0; j < size; j++) {
      const lat = tileToLat(node.y + j / SEG, node.level)
      for (let i = 0; i < size; i++) {
        const lon = tileToLon(node.x + i / SEG, node.level)
        const h = elevation ? elevation[j * size + i] * TERRAIN_EXAGGERATION : 0
        geodeticToEcef(lon, lat, h, p).sub(node.center)
        const v = (j * size + i) * 3
        positions[v] = p.x
        positions[v + 1] = p.y
        positions[v + 2] = p.z
        const t = (j * size + i) * 2
        uvs[t] = i / SEG
        uvs[t + 1] = j / SEG // V runs north-to-south, matching the image rows
      }
    }
    const indices = new Uint32Array(SEG * SEG * 6)
    let k = 0
    for (let j = 0; j < SEG; j++) {
      for (let i = 0; i < SEG; i++) {
        const a = j * size + i
        const b = a + 1
        const c = a + size
        const d = c + 1
        // Wound so the outward (up) face is the front face.
        indices[k++] = a
        indices[k++] = c
        indices[k++] = b
        indices[k++] = b
        indices[k++] = c
        indices[k++] = d
      }
    }
    const geo = new THREE.BufferGeometry()
    geo.setAttribute('position', new THREE.BufferAttribute(positions, 3))
    geo.setAttribute('uv', new THREE.BufferAttribute(uvs, 2))
    geo.setIndex(new THREE.BufferAttribute(indices, 1))
    geo.computeVertexNormals()
    geo.computeBoundingSphere()
    if (geo.boundingSphere) node.radius = geo.boundingSphere.radius * 1.05
    return geo
  }

  private evict() {
    for (const [key, node] of this.nodes) {
      if (node.level <= ROOT_LEVEL) continue
      if (this.frame - node.lastUsed < EVICT_AFTER_FRAMES) continue
      node.abort?.abort()
      if (node.mesh) {
        this.group.remove(node.mesh)
        node.mesh.geometry.dispose()
        const mat = node.mesh.material as THREE.MeshStandardMaterial
        mat.map?.dispose()
        mat.dispose()
        node.mesh = null
      }
      this.visible.delete(node)
      // Drop it from its parent so a later visit rebuilds from scratch.
      const parentKey = `${node.level - 1}/${node.x >> 1}/${node.y >> 1}`
      const parent = this.nodes.get(parentKey)
      if (parent?.children) parent.children = null
      this.nodes.delete(key)
    }
  }

  dispose() {
    for (const node of this.nodes.values()) {
      node.abort?.abort()
      if (!node.mesh) continue
      node.mesh.geometry.dispose()
      const mat = node.mesh.material as THREE.MeshStandardMaterial
      mat.map?.dispose()
      mat.dispose()
    }
    this.nodes.clear()
    this.base.geometry.dispose()
    ;(this.base.material as THREE.Material).dispose()
  }
}
