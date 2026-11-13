import { useSyncExternalStore } from 'react'

/**
 * Whether the page is waiting on something: a node query, weather tiles, map tiles, a layer's snapshot. Anything
 * that takes time reports here, and the cursor shows a ring while it does. Kept outside React so reporting costs
 * nothing, and it only says so after SHOW_AFTER_MS, so the many instant answers never flash.
 */
const SHOW_AFTER_MS = 120
const HIDE_AFTER_MS = 200
const MAX_WAIT_MS = 8000

let count = 0
let seq = 0
const openLabels = new Map<number, string>()
let shown = false
let timer: ReturnType<typeof setTimeout> | undefined
const listeners = new Set<() => void>()

function settle() {
  clearTimeout(timer)
  if (count > 0 && !shown) timer = setTimeout(() => set(true), SHOW_AFTER_MS)
  else if (count === 0 && shown) timer = setTimeout(() => set(false), HIDE_AFTER_MS)
}
function set(v: boolean) {
  shown = v
  listeners.forEach((l) => l())
}

/** Marks one thing as being waited on; call the function it returns when it is done. */
export function busy(label = '?'): () => void {
  let open = true
  count++
  const id = ++seq
  openLabels.set(id, label)
  ;(globalThis as { __busy?: unknown }).__busy = openLabels
  settle()
  // Nothing is waited on for long: one that never reports back (a lost reply, a request that stays open) lets go.
  const watchdog = setTimeout(() => release(), MAX_WAIT_MS)
  const release = () => {
    if (!open) return
    clearTimeout(watchdog)
    open = false
    count--
    openLabels.delete(id)
    settle()
  }
  return release
}

/** Reports a promise as being waited on until it settles; returns it unchanged. */
export function track<T>(p: Promise<T>, label?: string): Promise<T> {
  const done = busy(label)
  p.then(done, done)
  return p
}

/** Set an absolute count of things pending (a tile queue's length), rather than one at a time. */
export function busyCount(name: string) {
  let held: (() => void)[] = []
  return (n: number) => {
    while (held.length < n) held.push(busy(name))
    while (held.length > Math.max(0, n)) held.pop()!()
    void name
  }
}

export function useBusy() {
  return useSyncExternalStore(
    (cb) => {
      listeners.add(cb)
      return () => listeners.delete(cb)
    },
    () => shown,
  )
}
