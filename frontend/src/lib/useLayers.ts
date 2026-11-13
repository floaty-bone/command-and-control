import { track } from './busy'
import { useEffect, useMemo, useState } from 'react'
import { fromBinary } from '@bufbuild/protobuf'
import { FeatureSetSchema } from '../gen/c2/v1alpha/source_pb'
import { featureSetToItems } from '../proto/convert'
import type { LayerItem, Source } from '../data/sources'
import { objectUrl } from './useNodePicture'

/**
 * Which outside layers are drawn (DATA_SOURCES_PLAN.md): none until the operator ticks one, remembered across
 * reloads like the map's own settings. A ticked reference layer's snapshot is fetched once, part by part, and kept
 * by its object ids, so a new snapshot is fetched only when the gateway makes one.
 */

const KEY = 'map-layers-1'

/** Snapshot parts already read, by object id, for every window this page opens. */
const parts = new Map<string, LayerItem[]>()
/** Parts being fetched, so two ticks don't fetch one twice. */
const fetching = new Map<string, Promise<LayerItem[]>>()

function loadPart(id: string): Promise<LayerItem[]> {
  const held = parts.get(id)
  if (held) return Promise.resolve(held)
  let p = fetching.get(id)
  if (!p) {
    p = track(fetch(objectUrl(id)), 'layer')
      .then((r) => {
        if (!r.ok) throw new Error(`${r.status}`)
        return r.arrayBuffer()
      })
      .then((b) => {
        const items = featureSetToItems(fromBinary(FeatureSetSchema, new Uint8Array(b)))
        parts.set(id, items)
        return items
      })
      .finally(() => fetching.delete(id))
    fetching.set(id, p)
  }
  return p
}

export interface Layers {
  /** Ticked layer keys, "<source id>/<layer id>". */
  ticked: ReadonlySet<string>
  toggle: (key: string) => void
  /** Ticks or unticks several at once: a group's own checkbox. */
  setAll: (keys: string[], on: boolean) => void
  /** Every item of every ticked layer, live and reference. */
  items: LayerItem[]
  /** Ticked reference layers whose snapshot is still on its way, and those whose fetch failed. */
  loading: ReadonlySet<string>
  failed: ReadonlySet<string>
}

export function useLayers(sources: Source[], features: LayerItem[]): Layers {
  const [ticked, setTicked] = useState<ReadonlySet<string>>(() => {
    try {
      const saved = JSON.parse(localStorage.getItem(KEY) ?? '[]') as unknown
      return new Set(Array.isArray(saved) ? saved.filter((k): k is string => typeof k === 'string') : [])
    } catch {
      return new Set()
    }
  })
  useEffect(() => {
    try {
      localStorage.setItem(KEY, JSON.stringify([...ticked]))
    } catch {
      /* storage unavailable */
    }
  }, [ticked])

  // The parts each ticked reference layer needs, as a string so the effect below runs only when they change.
  const wanted = useMemo(() => {
    const out: { key: string; parts: string[] }[] = []
    for (const s of sources) for (const l of s.layers) if (ticked.has(l.key) && l.parts.length) out.push({ key: l.key, parts: l.parts })
    return out
  }, [sources, ticked])
  const wantedKey = wanted.map((w) => `${w.key}:${w.parts.join(',')}`).join('|')

  const [snapshot, setSnapshot] = useState<{ items: LayerItem[]; loading: Set<string>; failed: Set<string> }>({ items: [], loading: new Set(), failed: new Set() })
  useEffect(() => {
    let live = true
    const loading = new Set(wanted.filter((w) => w.parts.some((p) => !parts.has(p))).map((w) => w.key))
    const collect = (failed: Set<string>) => ({
      items: wanted.flatMap((w) => w.parts.flatMap((p) => parts.get(p) ?? [])),
      loading: new Set([...loading].filter((k) => !failed.has(k))),
      failed,
    })
    setSnapshot(collect(new Set()))
    const failed = new Set<string>()
    for (const w of wanted) {
      if (!loading.has(w.key)) continue
      Promise.all(w.parts.map(loadPart))
        .then(() => loading.delete(w.key))
        .catch(() => failed.add(w.key))
        .finally(() => live && setSnapshot(collect(failed)))
    }
    return () => {
      live = false
    }
    // `wanted` is read through its key: the same parts don't fetch or rebuild again.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [wantedKey])

  const items = useMemo(
    () => [...features.filter((f) => ticked.has(f.layer)), ...snapshot.items.filter((i) => ticked.has(i.layer))],
    [features, snapshot.items, ticked],
  )

  return {
    ticked,
    toggle: (key) =>
      setTicked((t) => {
        const next = new Set(t)
        if (!next.delete(key)) next.add(key)
        return next
      }),
    setAll: (keys, on) =>
      setTicked((t) => {
        const next = new Set(t)
        for (const k of keys) {
          if (on) next.add(k)
          else next.delete(k)
        }
        return next
      }),
    items,
    loading: snapshot.loading,
    failed: snapshot.failed,
  }
}
