import { useEffect, useRef } from 'react'
import * as THREE from 'three'
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js'
import type { Asset } from '../data/assets'
import { COLORS } from '../lib/tokens'
import './MapView.css'

interface Props {
  assets: Asset[]
  selectedId: string | null
  onSelect: (id: string | null) => void
}

const STATUS_COLOR = { active: COLORS.green, idle: COLORS.secondary, alert: COLORS.red }

// Same keyless sources as the Cesium view (see map/basemap.ts), fetched directly here
// instead of through Cesium's imagery/terrain pipeline — this view is plain three.js.
const IMAGERY_URL = (z: number, x: number, y: number) =>
  `https://services.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/${z}/${y}/${x}`
const TERRAIN_URL = (z: number, x: number, y: number) =>
  `https://s3.amazonaws.com/elevation-tiles-prod/terrarium/${z}/${x}/${y}.png`

const ZOOM = 13
const TILE_SPAN = 2 // 2x2 tiles, enough to cover the ~1 km asset cluster with margin
const CENTER_LAT = 31.0509
const CENTER_LON = -7.9123

function lonLatToTile(lon: number, lat: number, z: number) {
  const n = 2 ** z
  const x = ((lon + 180) / 360) * n
  const latRad = (lat * Math.PI) / 180
  const y = ((1 - Math.log(Math.tan(latRad) + 1 / Math.cos(latRad)) / Math.PI) / 2) * n
  return { x, y }
}

function tileToLonLat(x: number, y: number, z: number) {
  const n = 2 ** z
  const lon = (x / n) * 360 - 180
  const lat = (Math.atan(Math.sinh(Math.PI * (1 - (2 * y) / n))) * 180) / Math.PI
  return { lon, lat }
}

/** Decode a Terrarium-encoded elevation tile into a Float32Array of metres, `size`×`size`. */
async function loadElevation(url: string, size: number): Promise<Float32Array> {
  const img = await new Promise<HTMLImageElement>((resolve, reject) => {
    const im = new Image()
    im.crossOrigin = 'anonymous'
    im.onload = () => resolve(im)
    im.onerror = reject
    im.src = url
  })
  const canvas = document.createElement('canvas')
  canvas.width = size
  canvas.height = size
  const ctx = canvas.getContext('2d')!
  ctx.drawImage(img, 0, 0, size, size)
  const { data } = ctx.getImageData(0, 0, size, size)
  const out = new Float32Array(size * size)
  for (let i = 0; i < size * size; i++) {
    const r = data[i * 4], g = data[i * 4 + 1], b = data[i * 4 + 2]
    out[i] = r * 256 + g + b / 256 - 32768
  }
  return out
}

async function loadTexture(url: string): Promise<THREE.Texture> {
  const img = await new Promise<HTMLImageElement>((resolve, reject) => {
    const im = new Image()
    im.crossOrigin = 'anonymous'
    im.onload = () => resolve(im)
    im.onerror = reject
    im.src = url
  })
  const tex = new THREE.Texture(img)
  tex.colorSpace = THREE.SRGBColorSpace
  tex.needsUpdate = true
  return tex
}

const M_PER_DEG_LAT = 111_320

/**
 * Pure three.js alternative to MapView: a local flat-earth terrain patch built
 * from the same Terrarium elevation + Esri satellite tiles, with no Cesium
 * involved. For comparison only — no globe curvature, no terrain streaming
 * past the loaded tiles, no sensor cones.
 */
export default function ThreeMapView({ assets, selectedId, onSelect }: Props) {
  const containerRef = useRef<HTMLDivElement>(null)
  const live = useRef({ assets, selectedId, onSelect })
  useEffect(() => {
    live.current = { assets, selectedId, onSelect }
  })

  useEffect(() => {
    const container = containerRef.current!
    let disposed = false

    const scene = new THREE.Scene()
    scene.background = new THREE.Color(0x1c1c1e)
    const camera = new THREE.PerspectiveCamera(55, 1, 1, 50_000)
    const renderer = new THREE.WebGLRenderer({ antialias: true, powerPreference: 'high-performance' })
    renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2))
    // setSize(..., false) below only sets the drawing-buffer resolution, not CSS size —
    // without this the bare <canvas> falls back to its 300×150 default box.
    renderer.domElement.style.width = '100%'
    renderer.domElement.style.height = '100%'
    renderer.domElement.style.display = 'block'
    container.appendChild(renderer.domElement)

    const sun = new THREE.DirectionalLight(0xffffff, 2.2)
    sun.position.set(1, 1.6, 0.6)
    scene.add(sun, new THREE.AmbientLight(0xffffff, 0.6))

    const controls = new OrbitControls(camera, renderer.domElement)
    controls.enableDamping = true
    camera.position.set(0, 1800, 2400)
    controls.target.set(0, 0, 0)
    controls.update()

    const assetGroup = new THREE.Group()
    scene.add(assetGroup)
    const coneGeo = new THREE.ConeGeometry(28, 90, 16)
    const meshes = new Map<string, THREE.Mesh>()

    // Origin tile (top-left of the loaded grid) anchors the local XZ plane.
    const originTile = lonLatToTile(CENTER_LON, CENTER_LAT, ZOOM)
    const originX = Math.floor(originTile.x) - Math.floor(TILE_SPAN / 2)
    const originY = Math.floor(originTile.y) - Math.floor(TILE_SPAN / 2)
    const GRID = 64 // vertices per tile edge
    let TILE_METERS = 0 // filled in once the first tile's geometry is known

    const load = async () => {
      // Tile side length in metres at this latitude/zoom (square-ish near this latitude band).
      const d0 = tileToLonLat(originX, originY, ZOOM)
      const d1 = tileToLonLat(originX + 1, originY, ZOOM)
      const mPerDegLon = M_PER_DEG_LAT * Math.cos((d0.lat * Math.PI) / 180)
      TILE_METERS = (d1.lon - d0.lon) * mPerDegLon

      for (let ty = 0; ty < TILE_SPAN; ty++) {
        for (let tx = 0; tx < TILE_SPAN; tx++) {
          const x = originX + tx
          const y = originY + ty
          const [elev, tex] = await Promise.all([
            loadElevation(TERRAIN_URL(ZOOM, x, y), GRID).catch(() => new Float32Array(GRID * GRID)),
            loadTexture(IMAGERY_URL(ZOOM, x, y)).catch(() => null),
          ])
          if (disposed) return
          const geo = new THREE.PlaneGeometry(TILE_METERS, TILE_METERS, GRID - 1, GRID - 1)
          geo.rotateX(-Math.PI / 2)
          const pos = geo.attributes.position
          for (let row = 0; row < GRID; row++) {
            for (let col = 0; col < GRID; col++) {
              // PlaneGeometry rows run bottom-to-top in local Z before rotation; sample accordingly.
              const sampleRow = GRID - 1 - row
              const h = elev[sampleRow * GRID + col]
              pos.setY(row * GRID + col, h)
            }
          }
          pos.needsUpdate = true
          geo.computeVertexNormals()
          const mat = new THREE.MeshStandardMaterial({ map: tex ?? undefined, color: tex ? 0xffffff : 0x3a3a3c, roughness: 1 })
          const mesh = new THREE.Mesh(geo, mat)
          // Tile grid centred at the origin.
          mesh.position.set((tx + 0.5 - TILE_SPAN / 2) * TILE_METERS, 0, (ty + 0.5 - TILE_SPAN / 2) * TILE_METERS)
          scene.add(mesh)
        }
      }
    }
    load().catch((err) => console.error('[ThreeMapView] tile load failed', err))

    function project(lon: number, lat: number) {
      const t = lonLatToTile(lon, lat, ZOOM)
      return {
        x: (t.x - originX - TILE_SPAN / 2) * TILE_METERS,
        z: (t.y - originY - TILE_SPAN / 2) * TILE_METERS,
      }
    }

    const sync = () => {
      const { assets, selectedId } = live.current
      const seen = new Set<string>()
      for (const a of assets) {
        seen.add(a.id)
        let mesh = meshes.get(a.id)
        if (!mesh) {
          mesh = new THREE.Mesh(coneGeo, new THREE.MeshStandardMaterial({ color: STATUS_COLOR[a.status] }))
          assetGroup.add(mesh)
          meshes.set(a.id, mesh)
        }
        const { x, z } = project(a.lon, a.lat)
        // Ground-truth terrain height isn't resampled here; asset `alt` (metres, roughly
        // MSL) is used directly, which separates air assets from ground ones visibly.
        mesh.position.set(x, a.alt - 1800, z)
        mesh.rotation.set(Math.PI / 2, 0, -THREE.MathUtils.degToRad(a.heading))
        ;(mesh.material as THREE.MeshStandardMaterial).color.setHex(STATUS_COLOR[a.status])
        mesh.scale.setScalar(a.id === selectedId ? 1.6 : 1)
      }
      for (const [id, mesh] of meshes) {
        if (seen.has(id)) continue
        assetGroup.remove(mesh)
        meshes.delete(id)
      }
    }

    let raf = 0
    const animate = () => {
      raf = requestAnimationFrame(animate)
      sync()
      controls.update()
      renderer.render(scene, camera)
    }
    animate()

    const resize = () => {
      const { clientWidth: w, clientHeight: h } = container
      renderer.setSize(w, h, false)
      camera.aspect = w / Math.max(h, 1)
      camera.updateProjectionMatrix()
    }
    resize()
    const observer = new ResizeObserver(resize)
    observer.observe(container)

    const handleClick = (e: MouseEvent) => {
      const rect = renderer.domElement.getBoundingClientRect()
      const ndc = new THREE.Vector2(
        ((e.clientX - rect.left) / rect.width) * 2 - 1,
        -((e.clientY - rect.top) / rect.height) * 2 + 1,
      )
      const raycaster = new THREE.Raycaster()
      raycaster.setFromCamera(ndc, camera)
      const hits = raycaster.intersectObjects([...meshes.values()])
      if (hits.length === 0) return live.current.onSelect(null)
      for (const [id, mesh] of meshes) {
        if (mesh === hits[0].object) return live.current.onSelect(id)
      }
    }
    renderer.domElement.addEventListener('click', handleClick)

    return () => {
      disposed = true
      cancelAnimationFrame(raf)
      observer.disconnect()
      renderer.domElement.removeEventListener('click', handleClick)
      controls.dispose()
      scene.traverse((obj) => {
        if (obj instanceof THREE.Mesh) {
          obj.geometry.dispose()
          const mats = Array.isArray(obj.material) ? obj.material : [obj.material]
          for (const m of mats) {
            if (m instanceof THREE.MeshStandardMaterial) m.map?.dispose()
            m.dispose()
          }
        }
      })
      renderer.dispose()
      container.removeChild(renderer.domElement)
    }
  }, [])

  return (
    <div className="map">
      <div ref={containerRef} className="map__cesium" />
    </div>
  )
}
