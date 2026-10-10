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
const TILE_SPAN = 3 // 3x3 tiles (~12.6 km) with the asset cluster's tile in the middle
const GRID = 64 // terrain vertices per tile edge
const CENTER_LAT = 31.0509
const CENTER_LON = -7.9123
// Heights are drawn relative to this, so the terrain straddles y=0 instead of
// sitting 2 km above it — otherwise any sane camera starts buried underground.
const BASE_ELEV = 1600
const EXAGGERATION = 1.5 // matches the Cesium view
const M_PER_DEG_LAT = 111_320

function lonLatToTile(lon: number, lat: number, z: number) {
  const n = 2 ** z
  const x = ((lon + 180) / 360) * n
  const latRad = (lat * Math.PI) / 180
  const y = ((1 - Math.log(Math.tan(latRad) + 1 / Math.cos(latRad)) / Math.PI) / 2) * n
  return { x, y }
}

/** Decode a Terrarium-encoded elevation tile into a Float32Array of metres, `size`×`size`. */
async function loadElevation(url: string, size: number): Promise<Float32Array> {
  const res = await fetch(url)
  if (!res.ok) throw new Error(`${res.status} ${url}`)
  const bitmap = await createImageBitmap(await res.blob(), {
    premultiplyAlpha: 'none',
    colorSpaceConversion: 'none', // keep the encoded bytes exact
  })
  const canvas = new OffscreenCanvas(size, size)
  const ctx = canvas.getContext('2d', { willReadFrequently: true })!
  ctx.drawImage(bitmap, 0, 0, size, size)
  bitmap.close()
  const { data } = ctx.getImageData(0, 0, size, size)
  const out = new Float32Array(size * size)
  for (let i = 0; i < out.length; i++) {
    out[i] = data[i * 4] * 256 + data[i * 4 + 1] + data[i * 4 + 2] / 256 - 32768
  }
  return out
}

async function loadTexture(url: string): Promise<THREE.Texture> {
  const res = await fetch(url)
  if (!res.ok) throw new Error(`${res.status} ${url}`)
  const bitmap = await createImageBitmap(await res.blob())
  const tex = new THREE.Texture(bitmap)
  tex.colorSpace = THREE.SRGBColorSpace
  tex.needsUpdate = true
  return tex
}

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
    const camera = new THREE.PerspectiveCamera(55, 1, 10, 200_000)
    const renderer = new THREE.WebGLRenderer({ antialias: true, powerPreference: 'high-performance' })
    renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2))
    // setSize(..., false) only sets the drawing-buffer resolution, not CSS size.
    renderer.domElement.style.width = '100%'
    renderer.domElement.style.height = '100%'
    renderer.domElement.style.display = 'block'
    container.appendChild(renderer.domElement)

    const sun = new THREE.DirectionalLight(0xffffff, 2.4)
    sun.position.set(-1, 1.4, 0.8)
    scene.add(sun, new THREE.AmbientLight(0xffffff, 0.55))

    // Local metres-per-tile at this latitude. Computed up front so the first frame
    // already places assets correctly, before any tile has loaded.
    const mPerDegLon = M_PER_DEG_LAT * Math.cos((CENTER_LAT * Math.PI) / 180)
    const TILE_METERS = (360 / 2 ** ZOOM) * mPerDegLon

    // The cluster's exact position is the local origin; X+ is east, Z+ is south.
    const anchor = lonLatToTile(CENTER_LON, CENTER_LAT, ZOOM)
    const originX = Math.floor(anchor.x) - Math.floor(TILE_SPAN / 2)
    const originY = Math.floor(anchor.y) - Math.floor(TILE_SPAN / 2)
    const project = (lon: number, lat: number) => {
      const t = lonLatToTile(lon, lat, ZOOM)
      return { x: (t.x - anchor.x) * TILE_METERS, z: (t.y - anchor.y) * TILE_METERS }
    }
    const elevToY = (metres: number) => (metres - BASE_ELEV) * EXAGGERATION

    const camTarget = new THREE.Vector3(0, elevToY(2200), 0)
    const controls = new OrbitControls(camera, renderer.domElement)
    controls.enableDamping = true
    camera.position.set(0, elevToY(9000), 1.6 * TILE_METERS)
    controls.target.copy(camTarget)
    controls.update()

    const load = async () => {
      for (let ty = 0; ty < TILE_SPAN; ty++) {
        for (let tx = 0; tx < TILE_SPAN; tx++) {
          const x = originX + tx
          const y = originY + ty
          const [elev, tex] = await Promise.all([
            loadElevation(TERRAIN_URL(ZOOM, x, y), GRID).catch((e) => {
              console.error('[ThreeMapView] elevation tile failed', e)
              return new Float32Array(GRID * GRID).fill(BASE_ELEV)
            }),
            loadTexture(IMAGERY_URL(ZOOM, x, y)).catch((e) => {
              console.error('[ThreeMapView] imagery tile failed', e)
              return null
            }),
          ])
          if (disposed) return
          const geo = new THREE.PlaneGeometry(TILE_METERS, TILE_METERS, GRID - 1, GRID - 1)
          geo.rotateX(-Math.PI / 2)
          const pos = geo.attributes.position
          // After the rotation, vertex row 0 lies at local Z = -TILE_METERS/2 (north) and
          // column 0 at X = -TILE_METERS/2 (west) — the same order as the tile's pixels.
          for (let row = 0; row < GRID; row++) {
            for (let col = 0; col < GRID; col++) {
              pos.setY(row * GRID + col, elevToY(elev[row * GRID + col]))
            }
          }
          pos.needsUpdate = true
          geo.computeVertexNormals()
          const mat = new THREE.MeshStandardMaterial({
            map: tex ?? undefined,
            color: tex ? 0xffffff : 0x3a3a3c,
            roughness: 1,
            side: THREE.DoubleSide,
          })
          const mesh = new THREE.Mesh(geo, mat)
          mesh.position.set(
            (x + 0.5 - anchor.x) * TILE_METERS,
            0,
            (y + 0.5 - anchor.y) * TILE_METERS,
          )
          scene.add(mesh)
        }
      }
    }
    load().catch((e) => console.error('[ThreeMapView] tile load failed', e))

    // Asset bodies: cones sized for a ~12 km scene so they read at this zoom.
    const assetGroup = new THREE.Group()
    scene.add(assetGroup)
    const coneGeo = new THREE.ConeGeometry(90, 320, 20)
    coneGeo.rotateX(Math.PI / 2) // nose along +Z, so yaw alone aims it
    const meshes = new Map<string, THREE.Mesh>()

    const sync = () => {
      const { assets, selectedId } = live.current
      const seen = new Set<string>()
      for (const a of assets) {
        seen.add(a.id)
        let mesh = meshes.get(a.id)
        if (!mesh) {
          mesh = new THREE.Mesh(coneGeo, new THREE.MeshStandardMaterial({ roughness: 0.4 }))
          assetGroup.add(mesh)
          meshes.set(a.id, mesh)
        }
        const { x, z } = project(a.lon, a.lat)
        mesh.position.set(x, elevToY(a.alt), z)
        // Heading is clockwise from north (-Z), so negate it for three.js' CCW yaw.
        mesh.rotation.set(0, Math.PI - THREE.MathUtils.degToRad(a.heading), 0)
        ;(mesh.material as THREE.MeshStandardMaterial).color.setHex(STATUS_COLOR[a.status])
        mesh.scale.setScalar(a.id === selectedId ? 1.8 : 1)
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

    const resize = () => {
      const { clientWidth: w, clientHeight: h } = container
      renderer.setSize(w, h, false)
      camera.aspect = Math.max(w, 1) / Math.max(h, 1)
      camera.updateProjectionMatrix()
    }
    resize()
    const observer = new ResizeObserver(resize)
    observer.observe(container)
    animate()

    const raycaster = new THREE.Raycaster()
    const handleClick = (e: MouseEvent) => {
      const rect = renderer.domElement.getBoundingClientRect()
      const ndc = new THREE.Vector2(
        ((e.clientX - rect.left) / rect.width) * 2 - 1,
        -((e.clientY - rect.top) / rect.height) * 2 + 1,
      )
      raycaster.setFromCamera(ndc, camera)
      const hit = raycaster.intersectObjects([...meshes.values()])[0]
      if (!hit) return live.current.onSelect(null)
      for (const [id, mesh] of meshes) {
        if (mesh === hit.object) return live.current.onSelect(id)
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
