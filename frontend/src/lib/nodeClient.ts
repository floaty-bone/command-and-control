import { create, fromBinary, toBinary, type MessageInitShape } from '@bufbuild/protobuf'
import type { Alert } from '../gen/c2/v1alpha/alert_pb'
import {
  ClientMessageSchema,
  ServerMessageSchema,
  SubscribeSchema,
  type ClientMessage,
  type ServerMessage,
  type ClientRole,
  type LinkStatus,
  type PeerEvent,
  type EventType,
  type Subscribe,
  type Welcome,
} from '../gen/c2/v1alpha/api_pb'
import type { Hlc } from '../gen/c2/v1alpha/common_pb'
import type { Entity } from '../gen/c2/v1alpha/entity_pb'
import type { Task } from '../gen/c2/v1alpha/task_pb'

/**
 * The node's client API (api.proto) over one WebSocket: what the simulator uses now and the browser
 * uses in step 7. No React in here, and only the global `WebSocket`, which Node 24 and browsers share.
 */

/** What a request can carry: the `body` of a ClientMessage without Hello and Subscribe. */
export type Request = NonNullable<MessageInitShape<typeof ClientMessageSchema>['body']>

/** One kept position: when, in ms since the epoch, and where. */
export interface TrailPoint {
  t: number
  lat: number
  lon: number
  alt: number
}

/** The node sends a heartbeat every 5 s; this long without any frame means the link is dead. */
const SILENCE_MS = 12_000
/** A timer this much later than asked means the page itself was stalled. */
const STALL_MS = 2_000
/** How long a request waits for the link to come back before it fails. */
const RECONNECT_WAIT_MS = 8_000
const BACKOFF_MS = [1_000, 2_000, 4_000, 8_000, 10_000]

export class NodeClient {
  onEntity: (type: EventType, entity: Entity) => void = () => {}
  onTask: (type: EventType, task: Task) => void = () => {}
  onAlert: (type: EventType, alert: Alert) => void = () => {}
  onStatus: (up: boolean) => void = () => {}
  /** The node's clock, on Welcome and on each heartbeat (every 5 s). */
  onHeartbeat: (time: Hlc) => void = () => {}
  /** Another node in the mesh came up or went down, as the node this client talks to sees it. */
  onPeer: (peer: PeerEvent) => void = () => {}
  /** The mesh link's setting and queue, on subscribe and when either changes. */
  onLink: (link: LinkStatus) => void = () => {}

  private ws: WebSocket | null = null
  private welcome: Welcome | null = null
  private nextId = 0
  private pending = new Map<string, { resolve: (id: string) => void; reject: (e: Error) => void }>()
  private pendingHistory = new Map<string, { resolve: (points: TrailPoint[]) => void; reject: (e: Error) => void }>()
  private lastSubscription: Subscribe | null = null
  private watchdog: ReturnType<typeof setTimeout> | null = null
  private retry: ReturnType<typeof setTimeout> | null = null
  private attempts = 0
  private closedByUser = false
  /** Settles the first connect() call; later reconnects don't need it. */
  private first: { resolve: (w: Welcome) => void } | null = null

  private url: string
  private hello: { role: ClientRole; name: string }

  constructor(url: string, hello: { role: ClientRole; name: string }) {
    this.url = url
    this.hello = hello
  }

  /** Opens the socket, says hello and resolves on Welcome. Reconnects by itself from then on. */
  connect(): Promise<Welcome> {
    return new Promise((resolve) => {
      this.first = { resolve }
      this.open()
    })
  }

  close() {
    this.closedByUser = true
    if (this.retry) clearTimeout(this.retry)
    this.ws?.close()
  }

  /** Resolves with `Accepted.id`; rejects with `Rejected.reason`, or if the socket closes first. */
  request(body: Request): Promise<string> {
    if (this.connected) return this.requestRaw(body)
    // The link is between connections: give a reconnect a moment rather than lose the action.
    return new Promise((resolve, reject) => {
      const giveUp = Date.now() + RECONNECT_WAIT_MS
      const tryAgain = () => {
        if (this.connected) this.requestRaw(body).then(resolve, reject)
        else if (Date.now() > giveUp || this.closedByUser) reject(new Error('Not connected to the node'))
        else setTimeout(tryAgain, 200)
      }
      tryAgain()
    })
  }

  /**
   * Where an entity has been since `sinceMs`, oldest first, from the group's gateway. Rejects with
   * "History unavailable" when the node can't reach one.
   */
  history(entityId: string, sinceMs: number): Promise<TrailPoint[]> {
    return new Promise((resolve, reject) => {
      const requestId = String(++this.nextId)
      const body: Request = { case: 'queryHistory', value: { entityId, sinceMs: BigInt(Math.round(sinceMs)) } }
      if (!this.send(create(ClientMessageSchema, { requestId, body }))) {
        reject(new Error('Not connected to the node'))
        return
      }
      this.pendingHistory.set(requestId, { resolve, reject })
    })
  }

  /**
   * Resolves on the node's Accepted. The node sends the whole snapshot before that, so every
   * PREEXISTING event has been delivered by the time this resolves. Sent again after a reconnect.
   */
  async subscribe(sub: MessageInitShape<typeof SubscribeSchema>): Promise<void> {
    this.lastSubscription = create(SubscribeSchema, sub)
    await this.requestRaw({ case: 'subscribe', value: this.lastSubscription })
  }

  private requestRaw(body: Request): Promise<string> {
    return new Promise((resolve, reject) => {
      const requestId = String(++this.nextId)
      if (!this.send(create(ClientMessageSchema, { requestId, body }))) {
        reject(new Error('not connected'))
        return
      }
      this.pending.set(requestId, { resolve, reject })
    })
  }

  private send(m: ClientMessage): boolean {
    if (!this.ws || this.ws.readyState !== 1) return false
    this.ws.send(toBinary(ClientMessageSchema, m))
    return true
  }

  private open() {
    const ws = new WebSocket(this.url)
    ws.binaryType = 'arraybuffer'
    this.ws = ws
    ws.onopen = () => {
      this.arm()
      this.send(create(ClientMessageSchema, { body: { case: 'hello', value: { role: this.hello.role, name: this.hello.name } } }))
    }
    ws.onmessage = (ev) => {
      this.arm()
      if (!(ev.data instanceof ArrayBuffer)) return
      this.handle(fromBinary(ServerMessageSchema, new Uint8Array(ev.data)))
    }
    ws.onclose = (ev) => {
      console.warn('[node] socket closed', ev.code, ev.reason || '(no reason)')
      this.down(ws)
    }
    ws.onerror = () => {}
  }

  private handle(m: ServerMessage) {
    const b = m.body
    switch (b.case) {
      case 'welcome': {
        this.welcome = b.value
        this.attempts = 0
        if (b.value.time) this.onHeartbeat(b.value.time)
        if (this.first) {
          this.first.resolve(b.value)
          this.first = null
        } else if (this.lastSubscription) {
          // A reconnect: ask for what we had, and tell the app the link is back once it's flowing.
          this.requestRaw({ case: 'subscribe', value: this.lastSubscription })
            .then(() => this.onStatus(true))
            .catch(() => {})
        } else {
          this.onStatus(true)
        }
        break
      }
      case 'entityEvent':
        if (b.value.entity) this.onEntity(b.value.type, b.value.entity)
        break
      case 'taskEvent':
        if (b.value.task) this.onTask(b.value.type, b.value.task)
        break
      case 'alertEvent':
        if (b.value.alert) this.onAlert(b.value.type, b.value.alert)
        break
      case 'accepted': {
        const p = this.pending.get(b.value.requestId)
        this.pending.delete(b.value.requestId)
        p?.resolve(b.value.id)
        break
      }
      case 'rejected': {
        const p = this.pending.get(b.value.requestId) ?? this.pendingHistory.get(b.value.requestId)
        this.pending.delete(b.value.requestId)
        this.pendingHistory.delete(b.value.requestId)
        p?.reject(new Error(b.value.reason))
        break
      }
      case 'historyReply': {
        const p = this.pendingHistory.get(b.value.requestId)
        this.pendingHistory.delete(b.value.requestId)
        p?.resolve(
          b.value.points.map((t) => ({
            t: Number(t.timeMs),
            lat: t.position?.latDeg ?? 0,
            lon: t.position?.lonDeg ?? 0,
            alt: t.position?.altHaeM ?? 0,
          })),
        )
        break
      }
      case 'linkStatus':
        this.onLink(b.value)
        break
      case 'peerEvent':
        this.onPeer(b.value)
        break
      case 'heartbeat':
        if (b.value.time) this.onHeartbeat(b.value.time)
        break
      default:
        break
    }
  }

  /** Restarts the silence timer: any frame is proof the link is alive. */
  private arm() {
    if (this.watchdog) clearTimeout(this.watchdog)
    const armedAt = Date.now()
    this.watchdog = setTimeout(() => {
      // A page whose main thread was blocked (a heavy frame) runs this timer before the frames
      // that queued up meanwhile. A timer that fired much later than asked says it was us that
      // stalled, not the link: look again once the queued frames have been handled.
      if (Date.now() - armedAt > SILENCE_MS + STALL_MS) {
        console.info('[node] page stalled for', Date.now() - armedAt, 'ms; link kept')
        this.arm()
        return
      }
      console.warn('[node] no frame for', SILENCE_MS, 'ms; reconnecting')
      this.ws?.close()
    }, SILENCE_MS)
  }

  private down(ws: WebSocket) {
    if (ws !== this.ws) return
    if (this.watchdog) clearTimeout(this.watchdog)
    for (const p of [...this.pending.values(), ...this.pendingHistory.values()]) p.reject(new Error('connection closed'))
    this.pending.clear()
    this.pendingHistory.clear()
    this.welcome = null
    if (this.closedByUser) return
    this.onStatus(false)
    const wait = BACKOFF_MS[Math.min(this.attempts++, BACKOFF_MS.length - 1)]
    this.retry = setTimeout(() => this.open(), wait)
  }

  get connected(): boolean {
    return this.welcome !== null
  }
}
