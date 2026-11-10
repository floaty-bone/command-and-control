/**
 * Plays a WHEP endpoint (WebRTC-HTTP Egress Protocol, RFC 9725): offer to receive video, POST the offer, take the
 * answer. No trickle: the offer goes once its ICE candidates are gathered, which on a local or radio network takes a
 * moment and spares a second round trip per candidate. Works with any WHEP server; MediaMTX here.
 */

/** How long to wait for ICE candidates before sending the offer with what has been gathered. */
const GATHER_MS = 1500

export interface WhepSession {
  stream: MediaStream
  pc: RTCPeerConnection
  /** Ends the session, and tells the server so it can stop sending. */
  close: () => void
}

/**
 * Pays WebRTC's start-up now. The page's first RTCPeerConnection blocks the main thread while Chrome brings WebRTC
 * up (1.2 to 1.4 s on Windows; later ones take a few ms), and the first is otherwise made when an asset is selected
 * and its camera connects, so that first selection froze for over a second. Called while the page waits on the
 * network at start-up, where the block costs nothing.
 */
export function warmWebRtc() {
  try {
    new RTCPeerConnection().close()
  } catch {
    // No WebRTC here: the camera tiles say so when they try.
  }
}

export async function playWhep(url: string, signal: AbortSignal): Promise<WhepSession> {
  const pc = new RTCPeerConnection()
  const stream = new MediaStream()
  pc.addTransceiver('video', { direction: 'recvonly' })
  pc.ontrack = (e) => stream.addTrack(e.track)
  let resource: string | null = null
  const close = () => {
    pc.close()
    // The session's own URL, from the answer's Location; best effort, the server times it out anyway.
    if (resource) void fetch(new URL(resource, url), { method: 'DELETE' }).catch(() => {})
  }
  try {
    await pc.setLocalDescription(await pc.createOffer())
    await gathered(pc)
    const res = await fetch(url, {
      method: 'POST',
      headers: { 'Content-Type': 'application/sdp' },
      body: pc.localDescription?.sdp,
      signal,
    })
    if (!res.ok) throw new Error(res.status === 404 ? 'No such stream' : `Media server said ${res.status}`)
    resource = res.headers.get('Location')
    await pc.setRemoteDescription({ type: 'answer', sdp: await res.text() })
    return { stream, pc, close }
  } catch (e) {
    close()
    throw e
  }
}

function gathered(pc: RTCPeerConnection) {
  if (pc.iceGatheringState === 'complete') return Promise.resolve()
  return new Promise<void>((resolve) => {
    const done = () => {
      clearTimeout(timer)
      pc.removeEventListener('icegatheringstatechange', check)
      resolve()
    }
    const check = () => pc.iceGatheringState === 'complete' && done()
    const timer = setTimeout(done, GATHER_MS)
    pc.addEventListener('icegatheringstatechange', check)
  })
}
