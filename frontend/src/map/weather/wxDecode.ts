/// <reference lib="webworker" />
import { decodeWxTile } from '../../lib/wxTile'

/**
 * One of the weather worker's decoders: fetches a tile and decodes the fields asked for, its values sent back
 * transferred, not copied. A few run side by side, so a layer of many tiles (radar's 70 squares of 501 × 501)
 * inflates and decodes on several cores at once.
 */

export interface DecodeAsk {
  seq: number
  url: string
  fields: string[]
}

self.onmessage = async (e: MessageEvent<DecodeAsk>) => {
  const { seq, url, fields } = e.data
  const post = (self as unknown as Worker).postMessage.bind(self)
  try {
    const r = await fetch(url)
    if (!r.ok) throw new Error(`${r.status}`)
    const tile = await decodeWxTile(new Uint8Array(await r.arrayBuffer()), new Set(fields))
    post({ seq, tile }, tile.fields.map((f) => f.values.buffer as ArrayBuffer))
  } catch (err) {
    post({ seq, error: String(err) })
  }
}
