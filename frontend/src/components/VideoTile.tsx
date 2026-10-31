import { useEffect, useRef, useState } from 'react'
import type { Video } from '../data/assets'
import { playWhep, type WhepSession } from '../lib/whep'
import './VideoTile.css'

interface Props {
  video: Video
  /** Whose camera, for the enlarged view's caption. */
  name: string
}

/** What the tile is showing, while the camera is meant to be live. */
type View = 'connecting' | 'playing' | 'lost'

/** How soon a lost picture is asked for again. */
const RETRY_MS = 5000

/**
 * An asset's camera, live, at the top of its panel: a 16:9 picture with its state in the corner. Click to enlarge;
 * Escape or a click puts it back. A picture that drops is asked for again every few seconds, on its own.
 */
export default function VideoTile({ video, name }: Props) {
  const [view, setView] = useState<View>('connecting')
  const [stream, setStream] = useState<MediaStream | null>(null)
  const [large, setLarge] = useState(false)
  const small = useRef<HTMLVideoElement>(null)
  const big = useRef<HTMLVideoElement>(null)

  useEffect(() => {
    if (!video.live) return
    let session: WhepSession | null = null
    let retry: ReturnType<typeof setTimeout> | undefined
    let gone = false
    const abort = new AbortController()
    const lost = () => {
      session?.close()
      session = null
      if (gone) return
      setStream(null)
      setView('lost')
      retry = setTimeout(connect, RETRY_MS)
    }
    async function connect() {
      try {
        session = await playWhep(video.url, abort.signal)
        if (gone) return session.close()
        const pc = session.pc
        pc.onconnectionstatechange = () => ['failed', 'disconnected', 'closed'].includes(pc.connectionState) && lost()
        setStream(session.stream)
      } catch {
        lost()
      }
    }
    void connect()
    return () => {
      gone = true
      abort.abort()
      clearTimeout(retry)
      session?.close()
    }
  }, [video.url, video.live])

  // The same stream in both pictures; the enlarged one only while it is open.
  useEffect(() => {
    if (small.current) small.current.srcObject = stream
    if (big.current) big.current.srcObject = stream
  }, [stream, large])

  useEffect(() => {
    if (!large) return
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && setLarge(false)
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [large])

  // Off is the asset's word, so it wins over whatever the last connection did.
  const shown = !video.live ? 'off' : stream ? view : view === 'lost' ? 'lost' : 'connecting'
  const label = { connecting: 'Connecting…', playing: 'Live', lost: 'No signal', off: 'Camera off' }[shown]

  return (
    <>
      <button
        className={`video-tile video-tile--${shown}`}
        aria-label={`${name} camera: ${label}. Enlarge`}
        onClick={() => stream && setLarge(true)}
      >
        <video ref={small} autoPlay muted playsInline onPlaying={() => setView('playing')} />
        <span className="video-tile__state">{label}</span>
      </button>
      {large && (
        <div className="video-viewer" role="dialog" aria-label={`${name} camera`} onClick={() => setLarge(false)}>
          <figure className="video-viewer__figure">
            <video ref={big} autoPlay muted playsInline />
            <figcaption>
              {name} · {label}
            </figcaption>
          </figure>
        </div>
      )}
    </>
  )
}
