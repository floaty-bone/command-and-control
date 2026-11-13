import type { FeatureTile, MapFeatures } from './features'
import type { WorkerRequest, WorkerResponse } from './tileWorker'

const POOL_SIZE = Math.max(2, Math.min(4, (navigator.hardwareConcurrency ?? 4) - 1))
const MAX_IN_FLIGHT = 8

const workers: Worker[] = []
const pending = new Map<number, (r: WorkerResponse) => void>()
let nextId = 1
let nextWorker = 0

/**
 * True when every slot is taken. Callers should then decline the request and let Cesium
 * retry next frame, so slots always go to the tiles the current view needs most instead
 * of a backlog of tiles the camera has already left.
 */
export function isBusy() {
  return pending.size >= MAX_IN_FLIGHT
}

type DistributiveOmit<T, K extends keyof never> = T extends unknown ? Omit<T, K> : never

function run(request: DistributiveOmit<WorkerRequest, 'id'>) {
  if (workers.length === 0) {
    for (let i = 0; i < POOL_SIZE; i++) {
      const w = new Worker(new URL('./tileWorker.ts', import.meta.url), { type: 'module' })
      w.onmessage = (e: MessageEvent<WorkerResponse>) => {
        pending.get(e.data.id)?.(e.data)
        pending.delete(e.data.id)
      }
      workers.push(w)
    }
  }
  return new Promise<WorkerResponse>((resolve) => {
    const id = nextId++
    pending.set(id, resolve)
    workers[nextWorker++ % workers.length].postMessage({ ...request, id })
  })
}

/** A Terrarium tile's heights, and whether the node says part of it is drawn flat for want of data. */
export async function loadHeights(
  url: string,
  samples: number,
  tile: { edgeToEdge?: boolean },
): Promise<{ heights: Float32Array; partial: boolean }> {
  const r = await run({ kind: 'terrain', url, samples, ...tile })
  if ('heights' in r) return { heights: r.heights, partial: r.partial }
  throw new Error('error' in r ? r.error : 'terrain failed')
}

export async function loadFeatures(tiles: FeatureTile[]): Promise<MapFeatures> {
  const r = await run({ kind: 'features', tiles })
  if ('features' in r) return r.features
  throw new Error('error' in r ? r.error : 'features failed')
}
