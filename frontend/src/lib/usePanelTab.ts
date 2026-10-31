import { useEffect, useState } from 'react'
import type { RailTab } from '../components/IconRail'

const KEY = 'panel-left-tab'

const TABS: readonly string[] = ['assets', 'tracks', 'zones', 'alerts', 'tasks'] satisfies RailTab[]

function load(): RailTab {
  try {
    const saved = localStorage.getItem(KEY)
    return saved && TABS.includes(saved) ? (saved as RailTab) : 'assets'
  } catch {
    return 'assets'
  }
}

/** The left panel's open tab, remembered across reloads. */
export function usePanelTab() {
  const [tab, setTab] = useState(load)
  useEffect(() => {
    try {
      localStorage.setItem(KEY, tab)
    } catch {
      /* storage unavailable */
    }
  }, [tab])
  return [tab, setTab] as const
}
