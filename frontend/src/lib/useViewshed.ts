import { useEffect, useState } from 'react'
import type { Viewshed } from '../gen/c2/v1alpha/api_pb'
import type { Asset } from '../data/assets'
import { metresBetween } from '../data/geo'
import { taskFor, type Task } from '../data/tasks'
import type { Track } from '../data/tracks'
import type { NodeClient } from './nodeClient'

/** How often it is asked again while the threat is selected: the terrain held can grow. */
const EVERY_MS = 30_000

/** The asset a threat's masking is worked out for, and the height it plans to fly at. */
export interface MaskFor {
  asset: Asset
  altM: number
}

/**
 * Whose height a selected threat's viewshed is drawn at: the aircraft last selected, or else the one of ours nearest
 * it; at the highest point of its live order's route still ahead, or where it is.
 */
export function maskFor(track: Track | null, assets: Asset[], tasks: Task[], lastAssetId: string | null): MaskFor | null {
  if (!track?.threat || !track.lineOfSight || !track.threatRangeM) return null
  const air = assets.filter((a) => a.kind === 'air' && !a.source)
  const asset =
    air.find((a) => a.id === lastAssetId) ??
    air.map((a) => ({ a, m: metresBetween(a.lat, a.lon, track.lat, track.lon) })).sort((x, y) => x.m - y.m)[0]?.a
  if (!asset) return null
  return { asset, altM: plannedAltM(asset, tasks) }
}

/** The height an asset plans to fly at: the highest point of its live order's route still ahead, or where it is. */
export function plannedAltM(asset: Asset, tasks: Task[]): number {
  const task = taskFor(tasks, asset.id)
  const ahead = task?.flight?.points.slice(task.flightIndex ?? 0) ?? []
  return ahead.length ? Math.max(...ahead.map((p) => p.altM)) : asset.alt
}

/**
 * A line-of-sight threat's viewshed from the node's terrain (ROUTE_PLANNING_PLAN step 3.2): the inspector's Masked
 * line toward the asset, and the outline of what it sees at the asset's planned height. Null until the node answers.
 */
export function useViewshed(client: NodeClient | null, track: Track | null, mask: MaskFor | null): Viewshed | null {
  const [shed, setShed] = useState<{ key: string; v: Viewshed } | null>(null)
  const [tick, setTick] = useState(0)
  const on = !!track?.threat && !!track.lineOfSight && !!track.threatRangeM
  // Asked again when what it depends on moves enough to matter: 25 m of height, about a kilometre of the asset.
  const altM = mask ? Math.max(1, Math.round(mask.altM / 25) * 25) : 0
  const toward = mask ? { latDeg: Math.round(mask.asset.lat * 100) / 100, lonDeg: Math.round(mask.asset.lon * 100) / 100 } : undefined
  const key = on && track ? [track.id, track.threatRangeM, track.threatCeilingM ?? 0, track.threatCeilingRef ?? '', track.threatAntennaM ?? 0, Math.round(track.lat * 200), Math.round(track.lon * 200), altM, toward?.latDeg, toward?.lonDeg].join(' ') : ''
  useEffect(() => {
    if (!client || !key || !track) return
    let gone = false
    client
      .query({ body: { case: 'viewshed', value: { trackId: track.id, altM, toward } } })
      .then((r) => !gone && setShed(r.viewshed ? { key, v: r.viewshed } : null))
      .catch(() => !gone && setShed(null))
    const again = setTimeout(() => setTick((n) => n + 1), EVERY_MS)
    return () => {
      gone = true
      clearTimeout(again)
    }
    // `key` holds everything the question depends on.
  }, [client, key, tick])
  // The last answer stands while the next is asked for the same threat, so the outline doesn't blink.
  return shed && key && shed.key.split(' ')[0] === track?.id ? shed.v : null
}
