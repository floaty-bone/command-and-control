/**
 * Dark street map drawn from OpenMapTiles-schema vector tiles (OpenStreetMap data):
 * water, land cover, buildings, a road hierarchy and borders, in the spirit of a
 * navigation app's night mode. Runs in a worker on an OffscreenCanvas.
 */
import type { VectorTile, VectorTileFeature } from '@mapbox/vector-tile'
import { TILE } from './relief'

type Props = VectorTileFeature['properties']
type Width = (z: number) => number

interface Rule {
  layer: string
  filter?: (p: Props) => boolean
  minZoom?: number
  fill?: string
  stroke?: string
  width?: Width
  dash?: number[]
}

// Flat and uniform on purpose: scene legibility is the goal here, not a realistic terrain
// palette. Depth and topography come entirely from the hillshade below (relief.ts) — bands of
// light and dark grey crossing the same flat base color, not color-by-elevation. Darker than a
// true mid grey so the hillshade's highlights have more room to read as crisp/bright.
export const LAND = '#3b3b3f'

export const is = (key: string, ...values: string[]) => (p: Props) => values.includes(String(p[key]))

/** Road width in pixels: `base` at z14, growing with zoom like a navigation map, never thinner than `min`. */
export const road =(base: number, min = 0.5): Width => (z) => Math.max(min, base * 2 ** ((z - 14) * 0.7))

// Bottom to top. Roads go from minor to major so the hierarchy reads at junctions. With LAND
// darker now, roads climb toward light grey as they grow more major (plenty of headroom that
// way) rather than toward black (little headroom left there) — the opposite direction from
// when LAND was closer to mid grey.
const RULES: Rule[] = [
  { layer: 'landcover', filter: is('class', 'wood', 'forest', 'grass', 'wetland'), fill: '#3c4639' },
  { layer: 'landcover', filter: is('class', 'sand', 'rock'), fill: '#565459' },
  { layer: 'landuse', filter: is('class', 'residential', 'suburb', 'neighbourhood'), fill: '#555459' },
  { layer: 'landuse', filter: is('class', 'commercial', 'retail', 'industrial', 'railway', 'school', 'hospital'), fill: '#4d4d52' },
  { layer: 'park', fill: '#435042' },
  { layer: 'water', fill: '#142635' },
  { layer: 'waterway', filter: is('class', 'river', 'canal'), stroke: '#1f3c52', width: road(1.6) },
  { layer: 'waterway', filter: is('class', 'stream'), minZoom: 13, stroke: '#1f3c52', width: road(0.8) },
  { layer: 'aeroway', fill: '#5c5c62' },
  { layer: 'aeroway', filter: is('class', 'runway', 'taxiway'), stroke: '#5c5c62', width: road(4) },
  { layer: 'building', minZoom: 14, fill: '#5a5a60', stroke: '#38383d', width: () => 0.6 },
  { layer: 'transportation', filter: is('class', 'path', 'track'), minZoom: 15, stroke: '#5c5c62', width: road(0.6), dash: [2, 2] },
  { layer: 'transportation', filter: is('class', 'service'), minZoom: 14, stroke: '#64646a', width: road(0.8) },
  { layer: 'transportation', filter: is('class', 'minor'), stroke: '#75757b', width: road(1.2) },
  { layer: 'transportation', filter: is('class', 'tertiary'), stroke: '#88888e', width: road(1.6) },
  { layer: 'transportation', filter: is('class', 'secondary'), stroke: '#9d9da3', width: road(2) },
  { layer: 'transportation', filter: is('class', 'primary'), stroke: '#b5b5bb', width: road(2.4, 0.6) },
  { layer: 'transportation', filter: is('class', 'rail', 'transit'), stroke: '#6a6a70', width: road(1), dash: [3, 3] },
  { layer: 'transportation', filter: is('class', 'trunk'), stroke: '#8a6a3c', width: road(2.8, 0.7) },
  { layer: 'transportation', filter: is('class', 'motorway'), stroke: '#b9853f', width: road(3.2, 0.8) },
  { layer: 'boundary', filter: (p) => Number(p.admin_level) === 4 && !p.maritime, minZoom: 6, stroke: '#d8d8dc', width: () => 0.8, dash: [3, 2] },
  { layer: 'boundary', filter: (p) => Number(p.admin_level) === 2 && !p.maritime, stroke: '#f5f5f7', width: () => 1.1, dash: [5, 3] },
]

/**
 * Draws tile x/y/z. `tile` is the vector tile `depth` levels above it (the source stops
 * at z14, deeper tiles magnify a part of it, so lines stay crisp at any zoom); null means
 * no data, which leaves bare land.
 */
export function drawStreets(ctx: OffscreenCanvasRenderingContext2D, tile: VectorTile | null, x: number, y: number, z: number, depth: number) {
  ctx.fillStyle = LAND
  ctx.fillRect(0, 0, TILE, TILE)
  if (!tile) return

  ctx.lineCap = 'round'
  ctx.lineJoin = 'round'

  for (const rule of RULES) {
    if (z < (rule.minZoom ?? 0)) continue
    // Fills take polygons only; strokes take lines (and polygon outlines when the rule also fills).
    const path = tracePath(tile, rule.layer, x, y, depth, rule.fill ? 'polygon' : 'line', rule.filter)
    if (!path) continue
    if (rule.fill) {
      ctx.fillStyle = rule.fill
      ctx.fill(path)
    }
    if (rule.stroke && rule.width) {
      ctx.strokeStyle = rule.stroke
      ctx.lineWidth = rule.width(z)
      ctx.setLineDash(rule.dash ?? [])
      ctx.stroke(path)
    }
  }
  ctx.setLineDash([])
}

/**
 * One path, in output-tile pixels, of every `geometry` feature in `layerName` that passes
 * `filter` (null if there are none). The vector tile is `depth` levels above tile x/y.
 */
export function tracePath(
  tile: VectorTile,
  layerName: string,
  x: number,
  y: number,
  depth: number,
  geometry: 'line' | 'polygon',
  filter?: (p: Props) => boolean,
): Path2D | null {
  const layer = tile.layers[layerName]
  if (!layer) return null
  const scale = 2 ** depth
  const k = (TILE / layer.extent) * scale
  const ox = (x % scale) * TILE
  const oy = (y % scale) * TILE
  const type = geometry === 'line' ? 2 : 3
  const path = new Path2D()
  let empty = true
  for (let i = 0; i < layer.length; i++) {
    const f = layer.feature(i)
    if (f.type !== type || (filter && !filter(f.properties))) continue
    for (const ring of f.loadGeometry()) {
      path.moveTo(ring[0].x * k - ox, ring[0].y * k - oy)
      for (let j = 1; j < ring.length; j++) path.lineTo(ring[j].x * k - ox, ring[j].y * k - oy)
      if (type === 3) path.closePath()
    }
    empty = false
  }
  return empty ? null : path
}
