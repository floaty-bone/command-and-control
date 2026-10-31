import { useCallback, useEffect, useRef, useState } from 'react'

const COLLAPSE_BELOW = 120

function load(key: string, fallback: number) {
  try {
    const raw = localStorage.getItem(key)
    const n = raw === null ? NaN : Number(raw)
    return Number.isFinite(n) ? n : fallback
  } catch {
    return fallback
  }
}

/** Width state for a resizable side panel: drag past the minimum to collapse it, toggle to restore. */
export function usePanelWidth(key: string, initial: number, min: number, max: number) {
  // A width saved under an older minimum is brought up to the current one; a folded panel stays folded.
  const [width, setWidthRaw] = useState(() => {
    const w = load(key, initial)
    return w > 0 ? Math.min(max, Math.max(min, w)) : 0
  })
  const lastOpen = useRef(width > 0 ? width : initial)

  useEffect(() => {
    try {
      localStorage.setItem(key, String(width))
    } catch {
      /* storage unavailable */
    }
    if (width > 0) lastOpen.current = width
  }, [key, width])

  const setWidth = useCallback(
    (raw: number) => setWidthRaw(raw < COLLAPSE_BELOW ? 0 : Math.min(max, Math.max(min, raw))),
    [min, max],
  )
  const toggle = useCallback(() => setWidthRaw((w) => (w > 0 ? 0 : lastOpen.current)), [])

  return { width, setWidth, toggle }
}
