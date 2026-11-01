/**
 * The workspace's layout, kept per browser across reloads (WORKSPACE_PLAN step 6, REWORK_PLAN 3.6): the
 * rail's tab, which inspector sections are folded or opened, and each table's sort and folded groups.
 * Panel widths keep their own keys (`usePanelWidth`). Not the selection, nor anything on the map. One key,
 * read once; storage can be missing or full, so every access is a convenience that may quietly fail.
 */

const KEY = 'layout.v1'

export interface Layout {
  rail?: string
  /** Inspector sections by title: folded, and those that start closed but were opened. */
  folded?: string[]
  unfolded?: string[]
  /** Each table's sort, by the table's id; null for the order its rows came in. */
  sorts?: Record<string, { label: string; desc: boolean } | null>
  /** Each table's folded groups, by the table's id. */
  groups?: Record<string, string[]>
}

let kept: Layout | null = null

/** The layout as last kept: read from storage the first time. */
export function layout(): Layout {
  if (kept) return kept
  try {
    const raw = localStorage.getItem(KEY)
    kept = raw ? (JSON.parse(raw) as Layout) : {}
  } catch {
    kept = {}
  }
  return kept
}

/** Keeps a change to the layout. */
export function keepLayout(change: Partial<Layout>) {
  kept = { ...layout(), ...change }
  try {
    localStorage.setItem(KEY, JSON.stringify(kept))
  } catch {
    // Storage unavailable: the layout lasts as long as the page.
  }
}
