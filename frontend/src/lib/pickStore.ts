import { useSyncExternalStore } from 'react'

/**
 * The rows of the left panel picked together (Ctrl-click to add or drop one, Shift-click for a run), by row key.
 * Outside React state so every table and the panel's bar read the same set. Empty means the plain single selection.
 */
let picked: ReadonlySet<string> = new Set()
let anchor: string | null = null
const listeners = new Set<() => void>()

function set(next: ReadonlySet<string>) {
  picked = next
  listeners.forEach((l) => l())
}

export const getPicked = () => picked
export const getAnchor = () => anchor
export const setAnchor = (k: string | null) => {
  anchor = k
}

/** Adds the key if it isn't picked, drops it if it is. `with` are rows picked along with it (the one already selected). */
export function togglePicked(key: string, include: string[] = []) {
  const next = new Set(picked.size ? picked : include)
  if (!next.delete(key)) next.add(key)
  anchor = key
  set(next)
}

export function setPicked(keys: string[]) {
  set(new Set(keys))
}

export function clearPicked() {
  anchor = null
  if (picked.size) set(new Set())
}

export function usePicked(): ReadonlySet<string> {
  return useSyncExternalStore(
    (cb) => {
      listeners.add(cb)
      return () => listeners.delete(cb)
    },
    () => picked,
  )
}
