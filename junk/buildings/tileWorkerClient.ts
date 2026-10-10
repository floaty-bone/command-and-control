import type { PackedBuildings, WorkerRequest, WorkerResponse } from './tileWorker'

const POOL_SIZE = Math.max(2, Math.min(4, (navigator.hardwareConcurrency ?? 4) - 1))
const MAX_IN_FLIGHT = 8

interface Job {
  request: DistributiveOmit<WorkerRequest, 'id'>
  resolve: (r: WorkerResponse) => void
}
type DistributiveOmit<T, K extends keyof never> = T extends unknown ? Omit<T, K> : never

const workers: Worker[] = []
const pending = new Map<number, (r: WorkerResponse) => void>()
const queue: Job[] = []
let inFlight = 0
let nextId = 1
let nextWorker = 0

function pump() {
  // Newest request first: the tiles for the current view matter more than ones queued earlier.
  while (inFlight < MAX_IN_FLIGHT && queue.length > 0) {
    const job = queue.pop()!
    if (workers.length === 0) {
      for (let i = 0; i < POOL_SIZE; i++) {
        const w = new Worker(new URL('./tileWorker.ts', import.meta.url), { type: 'module' })
        w.onmessage = (e: MessageEvent<WorkerResponse>) => {
          const done = pending.get(e.data.id)
          pending.delete(e.data.id)
          inFlight--
          done?.(e.data)
          pump()
        }
        workers.push(w)
      }
    }
    const id = nextId++
    pending.set(id, job.resolve)
    inFlight++
    workers[nextWorker++ % workers.length].postMessage({ ...job.request, id })
  }
}

function run(request: Job['request']) {
  return new Promise<WorkerResponse>((resolve) => {
    queue.push({ request, resolve })
    pump()
  })
}

export async function loadHeights(url: string, samples: number): Promise<Float32Array> {
  const r = await run({ kind: 'terrain', url, samples })
  if ('heights' in r) return r.heights
  throw new Error('error' in r ? r.error : 'terrain failed')
}

export async function loadBuildings(
  url: string,
  x: number,
  y: number,
  z: number,
  max: number,
): Promise<PackedBuildings | null> {
  const r = await run({ kind: 'buildings', url, x, y, z, max })
  if ('buildings' in r) return r.buildings
  throw new Error('error' in r ? r.error : 'buildings failed')
}
