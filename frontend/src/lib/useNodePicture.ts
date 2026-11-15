import { useEffect, useState } from 'react'
import { ClientRole, EventType, LinkClass } from '../gen/c2/v1alpha/api_pb'
import { Template } from '../gen/c2/v1alpha/entity_pb'
import type { Alert } from '../data/alerts'
import type { Asset } from '../data/assets'
import type { Task } from '../data/tasks'
import type { Rule } from '../data/rules'
import type { OrderCheck, SavedPreset } from '../data/route'
import type { Team } from '../data/teams'
import type { Track } from '../data/tracks'
import type { Signal } from '../data/signals'
import type { Point } from '../data/points'
import type { Zone } from '../data/zones'
import type { LayerItem, Source } from '../data/sources'
import { entityToHeld, type HeldData } from '../data/onboard'
import { entityToAsset, entityToChecks, entityToFeature, entityToSource, entityToPoint, entityToPreset, entityToRule, entityToSignal, entityToTeam, entityToTrack, entityToZone, protoToAlert, protoToTask, setEpoch, zoneToEntity } from '../proto/convert'
import { takeLegacyZones } from './legacyZones'
import { NodeClient } from './nodeClient'

/**
 * The picture as the node streams it: what `App` used to get from running the simulation. The same
 * shape, so the map and the panels don't change. Ids are exactly the node's own, the simulation's
 * run prefix on tracks and alerts included, and task specs already refer to tracks by them.
 */

export interface NodePicture {
  /** Seconds, on the node's clock. Every time on screen is shown relative to it. */
  time: number
  assets: Asset[]
  tasks: Task[]
  tracks: Track[]
  /** Emitters the receivers hear, oldest first. */
  signals: Signal[]
  /** Marked points: sensors' glimpses, operators' and TAK users' marks, oldest first. */
  points: Point[]
  zones: Zone[]
  teams: Team[]
  rules: Rule[]
  /** Saved route presets (ROUTE_PLANNING_PLAN step 1.2). */
  presets: SavedPreset[]
  alerts: Alert[]
  /** Outside sources the gateway fetches (DATA_SOURCES_PLAN.md), and their live items. */
  sources: Source[]
  features: LayerItem[]
  /** What each node holds on board (WEATHER_PLAN.md step 3), by node id. */
  held: Map<string, HeldData>
  /** What each order's route meets ahead, as its asset's node checked it (ROUTE_PLANNING_PLAN step 3.4), by order id. */
  checks: Map<string, OrderCheck>
  /** The socket is down or its heartbeats have stopped, and has been for a moment. The last picture stays. */
  nodeOffline: boolean
  /** Other nodes in the mesh, as the node the browser talks to sees them. */
  peers: Peer[]
  /** The mesh link as the node has it set. */
  link: Link
  /** The first snapshot has arrived, so what the node holds is known. */
  ready: boolean
  /** For requests; null until the page has made one. */
  client: NodeClient | null
}

export interface Peer {
  id: string
  /** "asset", "operator" or "gateway", as its certificate gives it. */
  role: string
  up: boolean
  /** The node it is reached through when there is no direct link. */
  via: string
  /** The CA has revoked it: nothing from it is taken, and it is never up again. */
  revoked: boolean
  /** A gateway's count of TAK events it has dropped as malformed, oversized or not taken. */
  bridgeRejected: number
  /** The kind of link it is on now (MESH_DATA_PLAN.md step 3). */
  linkClass: LinkClass
}

/** The mesh link: the harness's setting and how much is waiting to be sent. */
export interface Link {
  impairment: { loss: number; latencyMs: number; rateBytesPerS: number; cut: boolean; linkClass: LinkClass }
  /** The kind of link this node is on now: its best live connection's, or the harness's. */
  linkClass: LinkClass
  queued: number
  /** Records asked of peers by anti-entropy and not yet arrived. */
  syncing: number
  /** The least time between two sends of one position; 0 when every update goes out. */
  positionIntervalMs: number
  /** Positions are kept only within this many km of the node's area of interest; 0 for all. */
  scopeKm: number
  /** Nodes the harness has cut off on their own. */
  cutNodes: string[]
  /** Peer messages this node has dropped as forged, malformed or oversized. */
  rejected: number
}

const NO_LINK: Link = { impairment: { loss: 0, latencyMs: 0, rateBytesPerS: 0, cut: false, linkClass: LinkClass.UNSPECIFIED }, linkClass: LinkClass.UNSPECIFIED, queued: 0, syncing: 0, positionIntervalMs: 0, scopeKm: 0, cutNodes: [], rejected: 0 }

// `?node=7072` picks another node on this host, so a second tab can be a second operator.
const NODE_PORT = new URLSearchParams(location.search).get('node') ?? '7070'
const URL = import.meta.env.VITE_C2_NODE_URL ?? `ws://${location.hostname}:${NODE_PORT}/api`

/** The browser's node over plain HTTP: `http://host:port`. */
export const nodeHttp = URL.replace(/^ws/, 'http').replace(/\/api$/, '')

/** Where the browser's node serves an object: it fetches it from a peer if it doesn't hold it. */
export const objectUrl = (id: string) => `${nodeHttp}/objects/${id}`

/** How often what arrived is copied into React state: many events a second would render the map each time. */
const FLUSH_MS = 100

/** How long the link is down before the app says so. */
const OFFLINE_GRACE_MS = 4000

// Times from the node are wall-clock; with the epoch at zero they come out as plain Unix seconds,
// the scale the simulator publishes on.
setEpoch(0)

const EMPTY: NodePicture = {
  time: Date.now() / 1000,
  assets: [],
  tasks: [],
  tracks: [],
  signals: [],
  points: [],
  zones: [],
  teams: [],
  rules: [],
  presets: [],
  alerts: [],
  sources: [],
  features: [],
  held: new Map(),
  checks: new Map(),
  nodeOffline: false,
  peers: [],
  link: NO_LINK,
  ready: false,
  client: null,
}

export function useNodePicture(): NodePicture {
  const [picture, setPicture] = useState<NodePicture>(EMPTY)

  useEffect(() => {
    const client = new NodeClient(URL, { role: ClientRole.OPERATOR, name: 'browser' })
    const assets = new Map<string, Asset>()
    const tracks = new Map<string, Track>()
    const signals = new Map<string, Signal>()
    const points = new Map<string, Point>()
    const zones = new Map<string, Zone>()
    const teams = new Map<string, Team>()
    const rules = new Map<string, Rule>()
    const presets = new Map<string, SavedPreset>()
    const tasks = new Map<string, Task>()
    const alerts = new Map<string, Alert>()
    const sources = new Map<string, Source>()
    const features = new Map<string, LayerItem>()
    const held = new Map<string, HeldData>()
    // Each asset's checks, by its check entity's id.
    const checks = new Map<string, OrderCheck[]>()
    const peers = new Map<string, Peer>()
    let link = NO_LINK
    let dirty = true
    // Which collections changed since the last flush. An array whose contents haven't changed keeps
    // its identity, so the map rebuilds zones only when a zone changed, not on every asset update.
    const changed = { assets: true, tracks: true, signals: true, points: true, zones: true, teams: true, rules: true, presets: true, tasks: true, alerts: true, sources: true, features: true, held: true, checks: true }
    let offsetMs = 0
    let ready = false
    // When the link went down (or the page started), so that a first connection doesn't flash offline.
    let downSince: number | null = Date.now()
    let nodeOffline = false

    const publish = () => {
      const c = { ...changed }
      changed.assets = changed.tracks = changed.signals = changed.points = changed.zones = changed.teams = changed.rules = changed.presets = changed.tasks = changed.alerts = changed.sources = changed.features = changed.held = changed.checks = false
      setPicture((p) => ({
        ...p,
        assets: c.assets ? [...assets.values()] : p.assets,
        tracks: c.tracks ? [...tracks.values()].sort((a, b) => a.firstSeen - b.firstSeen) : p.tracks,
        signals: c.signals ? [...signals.values()].sort((a, b) => a.firstHeard - b.firstHeard) : p.signals,
        points: c.points ? [...points.values()].sort((a, b) => a.at - b.at) : p.points,
        zones: c.zones ? [...zones.values()] : p.zones,
        rules: c.rules ? [...rules.values()] : p.rules,
        presets: c.presets ? [...presets.values()].sort((a, b) => a.name.localeCompare(b.name)) : p.presets,
        teams: c.teams ? [...teams.values()].sort((a, b) => a.name.localeCompare(b.name)) : p.teams,
        tasks: c.tasks ? [...tasks.values()] : p.tasks,
        alerts: c.alerts ? [...alerts.values()] : p.alerts,
        sources: c.sources ? [...sources.values()] : p.sources,
        features: c.features ? [...features.values()] : p.features,
        held: c.held ? new Map(held) : p.held,
        checks: c.checks ? new Map([...checks.values()].flat().map((o) => [o.taskId, o])) : p.checks,
        nodeOffline,
        peers: [...peers.values()],
        link,
        ready,
        client,
      }))
    }

    client.onEntity = (type, e) => {
      const gone = type === EventType.DELETED
      switch (e.ontology?.template) {
        case Template.ASSET:
          if (gone) assets.delete(e.entityId)
          else assets.set(e.entityId, entityToAsset(e))
          changed.assets = true
          break
        case Template.TRACK:
          if (gone) tracks.delete(e.entityId)
          else tracks.set(e.entityId, entityToTrack(e))
          changed.tracks = true
          break
        case Template.SIGNAL:
          if (gone) signals.delete(e.entityId)
          else signals.set(e.entityId, entityToSignal(e))
          changed.signals = true
          break
        case Template.POINT:
          if (gone) points.delete(e.entityId)
          else points.set(e.entityId, entityToPoint(e))
          changed.points = true
          break
        case Template.GEO:
          if (gone) zones.delete(e.entityId)
          else zones.set(e.entityId, entityToZone(e))
          changed.zones = true
          break
        case Template.TEAM:
          if (gone) teams.delete(e.entityId)
          else teams.set(e.entityId, entityToTeam(e))
          changed.teams = true
          break
        case Template.RULE:
          if (gone) rules.delete(e.entityId)
          else rules.set(e.entityId, entityToRule(e))
          changed.rules = true
          break
        case Template.PRESET:
          if (gone) presets.delete(e.entityId)
          else presets.set(e.entityId, entityToPreset(e))
          changed.presets = true
          break
        case Template.SOURCE:
          if (gone) sources.delete(e.entityId)
          else sources.set(e.entityId, entityToSource(e))
          changed.sources = true
          break
        case Template.FEATURE:
          if (gone) features.delete(e.entityId)
          else features.set(e.entityId, entityToFeature(e))
          changed.features = true
          break
        case Template.NODE: {
          const h = gone ? null : entityToHeld(e)
          if (h) held.set(h.node, h)
          else held.delete(e.entityId.replace(/^node-/, ''))
          changed.held = true
          break
        }
        case Template.ROUTE_CHECK:
          if (gone) checks.delete(e.entityId)
          else checks.set(e.entityId, entityToChecks(e))
          changed.checks = true
          break
        default:
          // A deleted entity carries little more than its id, so remove it from wherever it is.
          if (gone) {
            assets.delete(e.entityId)
            tracks.delete(e.entityId)
            signals.delete(e.entityId)
            points.delete(e.entityId)
            zones.delete(e.entityId)
            teams.delete(e.entityId)
            rules.delete(e.entityId)
            if (presets.delete(e.entityId)) changed.presets = true
            if (features.delete(e.entityId)) changed.features = true
            if (sources.delete(e.entityId)) changed.sources = true
            if (held.delete(e.entityId.replace(/^node-/, ''))) changed.held = true
            if (checks.delete(e.entityId)) changed.checks = true
            changed.assets = changed.tracks = changed.signals = changed.points = changed.zones = changed.teams = changed.rules = true
          }
      }
      dirty = true
    }
    client.onTask = (type, t) => {
      if (type === EventType.DELETED) tasks.delete(t.taskId)
      else tasks.set(t.taskId, protoToTask(t))
      changed.tasks = true
      dirty = true
    }
    client.onAlert = (type, a) => {
      if (type === EventType.DELETED) alerts.delete(a.alertId)
      else alerts.set(a.alertId, protoToAlert(a))
      changed.alerts = true
      dirty = true
    }
    client.onLink = (l) => {
      const i = l.impairment
      link = {
        impairment: { loss: i?.loss ?? 0, latencyMs: i?.latencyMs ?? 0, rateBytesPerS: i?.rateBytesPerS ?? 0, cut: i?.cut ?? false, linkClass: i?.linkClass ?? LinkClass.UNSPECIFIED },
        linkClass: l.linkClass,
        queued: l.queued,
        syncing: l.syncing,
        positionIntervalMs: l.positionIntervalMs,
        scopeKm: l.scopeKm,
        cutNodes: l.cutNodes,
        rejected: l.rejected,
      }
      dirty = true
    }
    client.onPeer = (p) => {
      peers.set(p.nodeId, { id: p.nodeId, role: p.role, up: p.up, via: p.via, revoked: p.revoked, bridgeRejected: p.bridgeRejected, linkClass: p.linkClass })
      dirty = true
    }
    client.onStatus = (up) => {
      downSince = up ? null : Date.now()
    }
    client.onHeartbeat = (hlc) => {
      offsetMs = Number(hlc.physicalMs) - Date.now()
    }

    const flush = setInterval(() => {
      const off = downSince !== null && Date.now() - downSince > OFFLINE_GRACE_MS
      if (off !== nodeOffline) {
        nodeOffline = off
        dirty = true
      }
      if (!dirty) return
      dirty = false
      publish()
    }, FLUSH_MS)
    // Time ticks locally between heartbeats, which come only every 5 s.
    const clock = setInterval(() => setPicture((p) => ({ ...p, time: (Date.now() + offsetMs) / 1000 })), 1000)

    client
      .connect()
      .then(async () => {
        downSince = null
        await client.subscribe({ templates: [], tasks: true, alerts: true, rateLimitMs: 250 })
        // The first snapshot is in. A node with no zones gets the ones this browser had, once.
        if (zones.size === 0) {
          for (const z of takeLegacyZones()) {
            await client
              .request({ case: 'publishEntity', value: { entity: zoneToEntity(z) } })
              .catch(() => {})
          }
        }
        ready = true
        dirty = true
      })
      .catch(() => {})

    return () => {
      clearInterval(flush)
      clearInterval(clock)
      client.close()
    }
  }, [])

  return picture
}
