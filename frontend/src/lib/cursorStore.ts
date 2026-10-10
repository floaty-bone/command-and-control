import { useSyncExternalStore } from 'react'

export interface CursorPos {
  lat: number
  lon: number
}

// Kept outside React state so mouse moves update only the status bar, not the whole app.
let current: CursorPos | null = null
const listeners = new Set<() => void>()

export function setCursor(pos: CursorPos | null) {
  current = pos
  listeners.forEach((l) => l())
}

export function useCursor() {
  return useSyncExternalStore(
    (cb) => {
      listeners.add(cb)
      return () => listeners.delete(cb)
    },
    () => current,
  )
}
