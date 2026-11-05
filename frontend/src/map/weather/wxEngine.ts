import type { WxAsk } from './wxWorker'

/**
 * The page's side of the weather's worker (`wxWorker.ts`): one worker for the page, asked by message and answered
 * by sequence number. Started the first time weather is drawn.
 */

type Ask = WxAsk extends infer A ? (A extends { seq: number } ? Omit<A, 'seq'> : never) : never
type Tell = Exclude<WxAsk, { seq: number }>

let worker: Worker | null = null
let seq = 0
const waiting = new Map<number, (answer: Record<string, unknown>) => void>()

function started(): Worker {
  if (!worker) {
    worker = new Worker(new URL('./wxWorker.ts', import.meta.url), { type: 'module' })
    worker.onmessage = (e: MessageEvent<{ seq: number } & Record<string, unknown>>) => {
      const answer = waiting.get(e.data.seq)
      waiting.delete(e.data.seq)
      answer?.(e.data)
    }
  }
  return worker
}

/** Asks the worker and waits for its answer. The `seq` it was asked under comes back with the answer. */
export function ask<T>(msg: Ask, transfer: Transferable[] = []): { seq: number; answer: Promise<T & { seq: number; error?: string }> } {
  const w = started()
  const s = ++seq
  const answer = new Promise<T & { seq: number; error?: string }>((resolve) => waiting.set(s, resolve as (a: Record<string, unknown>) => void))
  w.postMessage({ ...msg, seq: s }, transfer)
  return { seq: s, answer }
}

/** Tells the worker something it doesn't answer. */
export function tell(msg: Tell) {
  started().postMessage(msg)
}
