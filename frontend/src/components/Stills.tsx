import { useEffect, useState } from 'react'
import { ago, type Still } from '../data/tracks'
import { objectUrl } from '../lib/useNodePicture'
import './Stills.css'

interface Props {
  stills: Still[]
  /** Simulation clock, for how long ago each was taken. */
  time: number
}

/**
 * The pictures of a track, newest first, as a strip under the panel's header. One opens large over the app; the
 * arrow keys step through them, and Escape or a click anywhere closes it.
 */
export default function Stills({ stills, time }: Props) {
  const newest = [...stills].reverse()
  const [open, setOpen] = useState<number | null>(null)
  const shown = open === null ? null : newest[Math.min(open, newest.length - 1)]

  useEffect(() => {
    if (open === null) return
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setOpen(null)
      if (e.key === 'ArrowRight') setOpen((i) => Math.min((i ?? 0) + 1, newest.length - 1))
      if (e.key === 'ArrowLeft') setOpen((i) => Math.max((i ?? 0) - 1, 0))
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [open, newest.length])

  return (
    <>
      <div className="stills">
        {newest.map((s, i) => (
          <button
            key={s.objectId}
            className="stills__thumb"
            title={`${s.caption} · ${ago(time, s.at)}`}
            onClick={() => setOpen(i)}
          >
            <img src={objectUrl(s.objectId)} alt={`${s.caption}, ${ago(time, s.at)}`} draggable={false} />
          </button>
        ))}
      </div>
      {shown && (
        <div className="still-viewer" role="dialog" aria-label="Picture" onClick={() => setOpen(null)}>
          <figure className="still-viewer__figure">
            <img src={objectUrl(shown.objectId)} alt={shown.caption} />
            <figcaption>
              {shown.caption} · {ago(time, shown.at)}
              {newest.length > 1 && (
                <span className="still-viewer__count mono">
                  {(open ?? 0) + 1} of {newest.length}
                </span>
              )}
            </figcaption>
          </figure>
        </div>
      )}
    </>
  )
}
