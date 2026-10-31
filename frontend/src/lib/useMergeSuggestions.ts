import { useState } from 'react'
import { suggestMerges, type Track } from '../data/tracks'

/**
 * For each track on screen, the track it has probably been the same thing as for a few seconds,
 * by id. Remembers between renders when each pair started looking alike.
 */
export function useMergeSuggestions(tracks: Track[], time: number): Map<string, Track> {
  const [held, setHeld] = useState(() => ({
    tracks: null as Track[] | null,
    time: 0,
    since: new Map<string, number>(),
    byTrack: new Map<string, Track>(),
  }))
  // Worked out again only when the picture or the clock moves, React's adjust-state-during-render pattern.
  if (held.tracks !== tracks || held.time !== time) {
    const { byTrack, since } = suggestMerges(tracks, time, held.since)
    setHeld({ tracks, time, since, byTrack })
    return byTrack
  }
  return held.byTrack
}
