import * as THREE from 'three'

/** WGS84 ellipsoid. World units are metres, in ECEF: +X at 0°N 0°E, +Z through the north pole. */
export const WGS84_A = 6_378_137
export const WGS84_B = 6_356_752.314245
const E2 = 1 - (WGS84_B * WGS84_B) / (WGS84_A * WGS84_A)

export const TERRAIN_EXAGGERATION = 1.5 // matches the Cesium view

/** Geodetic degrees + height in metres to ECEF. */
export function geodeticToEcef(lonDeg: number, latDeg: number, height: number, out = new THREE.Vector3()) {
  const lon = (lonDeg * Math.PI) / 180
  const lat = (latDeg * Math.PI) / 180
  const sinLat = Math.sin(lat)
  const cosLat = Math.cos(lat)
  const n = WGS84_A / Math.sqrt(1 - E2 * sinLat * sinLat)
  return out.set(
    (n + height) * cosLat * Math.cos(lon),
    (n + height) * cosLat * Math.sin(lon),
    (n * (1 - E2) + height) * sinLat,
  )
}

/** East/north/up unit vectors at a geodetic position. */
export function enuBasis(lonDeg: number, latDeg: number) {
  const lon = (lonDeg * Math.PI) / 180
  const lat = (latDeg * Math.PI) / 180
  const sinLon = Math.sin(lon)
  const cosLon = Math.cos(lon)
  const sinLat = Math.sin(lat)
  const cosLat = Math.cos(lat)
  return {
    east: new THREE.Vector3(-sinLon, cosLon, 0),
    north: new THREE.Vector3(-sinLat * cosLon, -sinLat * sinLon, cosLat),
    up: new THREE.Vector3(cosLat * cosLon, cosLat * sinLon, sinLat),
  }
}

/** Web Mercator XYZ tiling, as used by the app's tile sources. */
export function tileToLon(x: number, z: number) {
  return (x / 2 ** z) * 360 - 180
}

export function tileToLat(y: number, z: number) {
  return (Math.atan(Math.sinh(Math.PI * (1 - (2 * y) / 2 ** z))) * 180) / Math.PI
}

export function lonLatToTile(lonDeg: number, latDeg: number, z: number) {
  const n = 2 ** z
  const lat = (latDeg * Math.PI) / 180
  return {
    x: ((lonDeg + 180) / 360) * n,
    y: ((1 - Math.log(Math.tan(lat) + 1 / Math.cos(lat)) / Math.PI) / 2) * n,
  }
}

/** Ground width of a tile at the equator — the basis for the quadtree's geometric error. */
export function tileWidthMeters(z: number) {
  return (2 * Math.PI * WGS84_A) / 2 ** z
}

export const IMAGERY_URL = (z: number, x: number, y: number) =>
  `https://services.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/${z}/${y}/${x}`

export const TERRAIN_URL = (z: number, x: number, y: number) =>
  `https://s3.amazonaws.com/elevation-tiles-prod/terrarium/${z}/${x}/${y}.png`

/**
 * Imagery as a texture. ImageBitmap sources ignore `flipY`, so it is turned off and
 * the tile geometry's V runs north-to-south to match the image's row order.
 */
export async function loadImagery(url: string, signal: AbortSignal): Promise<THREE.Texture> {
  const res = await fetch(url, { signal })
  if (!res.ok) throw new Error(`${res.status} ${url}`)
  const bitmap = await createImageBitmap(await res.blob())
  const tex = new THREE.Texture(bitmap)
  tex.colorSpace = THREE.SRGBColorSpace
  tex.flipY = false
  tex.generateMipmaps = false
  tex.minFilter = THREE.LinearFilter
  tex.wrapS = THREE.ClampToEdgeWrapping
  tex.wrapT = THREE.ClampToEdgeWrapping
  tex.needsUpdate = true
  return tex
}

/**
 * Terrarium elevation (height = R*256 + G + B/256 - 32768 m) resampled to `size`×`size`,
 * row 0 north. Colour management is disabled so the encoded bytes survive intact.
 */
export async function loadElevation(url: string, size: number, signal: AbortSignal): Promise<Float32Array> {
  const res = await fetch(url, { signal })
  if (!res.ok) throw new Error(`${res.status} ${url}`)
  const bitmap = await createImageBitmap(await res.blob(), {
    premultiplyAlpha: 'none',
    colorSpaceConversion: 'none',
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
