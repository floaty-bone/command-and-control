import { useEffect, useRef } from 'react'
import * as THREE from 'three'
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js'
import type { Asset } from '../data/assets'
import { COLORS } from '../lib/tokens'
import { Globe } from '../three/Globe'
import { TERRAIN_EXAGGERATION, WGS84_A, WGS84_B, enuBasis, geodeticToEcef } from '../three/geo'
import './MapView.css'

interface Props {
  assets: Asset[]
  selectedId: string | null
  onSelect: (id: string | null) => void
}

const STATUS_COLOR = { active: COLORS.green, idle: COLORS.secondary, alert: COLORS.red }

const HOME_LAT = 31.0509
const HOME_LON = -7.9123
const HOME_ALTITUDE = 60_000

/**
 * Pure three.js alternative to the Cesium MapView: a streaming WGS84 globe (see
 * three/Globe.ts) with the fleet drawn as 3D bodies in ECEF coordinates.
 *
 * Orbit is around the planet's centre, so there is no free camera tilt the way
 * Cesium offers — zoom moves you radially in and out.
 */
export default function ThreeMapView({ assets, selectedId, onSelect }: Props) {
  const containerRef = useRef<HTMLDivElement>(null)
  const live = useRef({ assets, selectedId, onSelect })
  const flyTo = useRef<((asset: Asset) => void) | null>(null)
  useEffect(() => {
    live.current = { assets, selectedId, onSelect }
  })

  useEffect(() => {
    const container = containerRef.current!

    const scene = new THREE.Scene()
    scene.background = new THREE.Color(0x1c1c1e)
    const camera = new THREE.PerspectiveCamera(55, 1, 1, 1e9)
    camera.up.set(0, 0, 1) // ECEF: the pole is +Z, so orbiting follows the polar axis
    const renderer = new THREE.WebGLRenderer({
      antialias: true,
      powerPreference: 'high-performance',
      // Spanning metres to planetary radii in one scene needs more than a 24-bit buffer.
      logarithmicDepthBuffer: true,
    })
    renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2))
    renderer.domElement.style.width = '100%'
    renderer.domElement.style.height = '100%'
    renderer.domElement.style.display = 'block'
    container.appendChild(renderer.domElement)

    const globe = new Globe()
    scene.add(globe.group)

    // Sunlight from over the camera's shoulder, so relief is always shaded.
    const sun = new THREE.DirectionalLight(0xffffff, 2.6)
    scene.add(sun, new THREE.AmbientLight(0xffffff, 0.45))

    const controls = new OrbitControls(camera, renderer.domElement)
    controls.enableDamping = true
    controls.dampingFactor = 0.08
    // Orbit distance is from the planet's centre, so the floor uses the polar radius:
    // the equatorial one would sit kilometres above the surface at these latitudes.
    controls.minDistance = WGS84_B + 300
    controls.maxDistance = WGS84_A * 12
    controls.zoomSpeed = 1.2
    controls.target.set(0, 0, 0)

    const place = (lon: number, lat: number, altitude: number) => {
      const surface = geodeticToEcef(lon, lat, 0, new THREE.Vector3())
      const radius = surface.length()
      camera.position.copy(surface.normalize().multiplyScalar(radius + altitude))
      controls.update()
    }
    place(HOME_LON, HOME_LAT, HOME_ALTITUDE)
    flyTo.current = (asset) => place(asset.lon, asset.lat, Math.max(asset.alt * 3, 12_000))

    // --- Fleet -------------------------------------------------------------
    const fleet = new THREE.Group()
    scene.add(fleet)
    const coneGeo = new THREE.ConeGeometry(80, 300, 20)
    coneGeo.rotateX(Math.PI / 2) // nose along local +Z, which the ENU basis aims
    const meshes = new Map<string, THREE.Mesh>()
    const basis = new THREE.Matrix4()
    const nose = new THREE.Vector3()
    const side = new THREE.Vector3()

    const syncFleet = () => {
      const { assets, selectedId } = live.current
      const seen = new Set<string>()
      for (const a of assets) {
        seen.add(a.id)
        let mesh = meshes.get(a.id)
        if (!mesh) {
          mesh = new THREE.Mesh(coneGeo, new THREE.MeshStandardMaterial({ roughness: 0.35 }))
          fleet.add(mesh)
          meshes.set(a.id, mesh)
        }
        geodeticToEcef(a.lon, a.lat, a.alt * TERRAIN_EXAGGERATION, mesh.position)
        // Point the nose along the heading within the local horizontal plane.
        const { east, north, up } = enuBasis(a.lon, a.lat)
        const heading = (a.heading * Math.PI) / 180
        nose.copy(north).multiplyScalar(Math.cos(heading)).addScaledVector(east, Math.sin(heading)).normalize()
        side.crossVectors(up, nose)
        basis.makeBasis(side, up, nose)
        mesh.quaternion.setFromRotationMatrix(basis)
        ;(mesh.material as THREE.MeshStandardMaterial).color.setHex(STATUS_COLOR[a.status])
        mesh.scale.setScalar(a.id === selectedId ? 1.8 : 1)
      }
      for (const [id, mesh] of meshes) {
        if (seen.has(id)) continue
        fleet.remove(mesh)
        meshes.delete(id)
      }
    }

    let raf = 0
    const render = () => {
      raf = requestAnimationFrame(render)
      controls.update()
      // Keep the depth range tight to the altitude so close-in terrain stays stable.
      const altitude = Math.max(camera.position.length() - WGS84_A, 100)
      camera.near = Math.max(1, altitude * 0.05)
      camera.far = camera.position.length() + WGS84_A * 1.5
      camera.updateProjectionMatrix()
      sun.position.copy(camera.position).addScaledVector(camera.up, camera.position.length() * 0.4)
      syncFleet()
      // The renderer refreshes these after this point, so tile selection would otherwise
      // run on a frame-old frustum (and an identity one on the very first frame).
      camera.updateMatrixWorld()
      camera.matrixWorldInverse.copy(camera.matrixWorld).invert()
      globe.update(camera, container.clientHeight || 1)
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
    render()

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
      cancelAnimationFrame(raf)
      observer.disconnect()
      renderer.domElement.removeEventListener('click', handleClick)
      flyTo.current = null
      controls.dispose()
      globe.dispose()
      coneGeo.dispose()
      for (const mesh of meshes.values()) (mesh.material as THREE.Material).dispose()
      renderer.dispose()
      container.removeChild(renderer.domElement)
    }
  }, [])

  // Selecting an asset elsewhere in the app brings the camera to it.
  useEffect(() => {
    const asset = live.current.assets.find((a) => a.id === selectedId)
    if (asset) flyTo.current?.(asset)
  }, [selectedId])

  return (
    <div className="map">
      <div ref={containerRef} className="map__cesium" />
    </div>
  )
}
