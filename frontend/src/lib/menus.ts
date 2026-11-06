import { createElement } from 'react'
import type { MenuItem } from '../components/ContextMenu'
import FrameIcon from '../components/FrameIcon'
import type { Candidate } from '../gen/c2/v1alpha/api_pb'
import TaskGlyph from '../components/TaskGlyph'
import { isActive as alertActive, type Alert } from '../data/alerts'
import { CONTINGENCIES, CONTINGENCY_LABEL, type Asset, type Contingency } from '../data/assets'
import { CLASSIFY_OPTIONS, DISPOSITION_LABEL, type Disposition } from '../data/disposition'
import { catalogFor, isActive, isScheduled, TASK_DEFS, type Task, type TaskType } from '../data/tasks'
import { teamOf, type Team } from '../data/teams'
import { teamCatalog, type TeamOrder } from '../data/teamOrders'
import { distanceText, FLAG_LABEL, mergeCandidates, TRACK_FLAGS, type Track, type TrackFlag } from '../data/tracks'
import { ZONE_KIND_LABEL, type Zone, type ZoneKind } from '../data/zones'
import { emergencyOf, type FlagDecision, type Flags, type Transponder } from '../data/identity'

/** What a right-click can set going. App owns the state; the menus only name the call. */
export interface MenuActions {
  show: (id: string) => void
  order: (assetId: string, type: TaskType) => void
  stop: (assetId: string) => void
  classify: (trackId: string, disposition: Disposition) => void
  flag: (trackId: string, flag: TrackFlag, on: boolean) => void
  /** Stars, declares an emergency on, or marks as an exercise any asset or track, or takes it back (IDENTITY_PLAN step 4). */
  setFlag: (id: string, flag: FlagDecision, on: boolean) => void
  /** `otherId` is the same thing as `primaryId`. */
  merge: (primaryId: string, otherId: string) => void
  /** Takes `memberId` back out of `primaryId`. */
  split: (primaryId: string, memberId: string) => void
  orderOnTrack: (type: 'investigate' | 'engage', assetId: string, trackId: string) => void
  renameZone: (zoneId: string) => void
  setZoneKind: (zoneId: string, kind: ZoneKind) => void
  deleteZone: (zoneId: string) => void
  acknowledge: (alertId: string) => void
  resume: (assetId: string) => void
  armContingency: (assetId: string, contingency: Contingency) => void
  /** Puts the asset in the team, out of any other; null takes it out of its team. */
  setTeam: (assetId: string, teamId: string | null) => void
  /** A new team, with this asset in it if one is given, named and selected. */
  newTeam: (assetId: string | null) => void
  /** Stops one order by its id, such as an order for later before it starts. */
  cancelTask: (taskId: string) => void
  /** Starts an order for later now, keeping its end. */
  startNow: (task: Task) => void
  /** Opens the When popover on an order for later, where the menu was, to move it. */
  retime: (task: Task) => void
  renameTeam: (teamId: string) => void
  disbandTeam: (teamId: string) => void
  /** Starts drawing a zone corner by corner (or centre and radius). */
  drawZone: (shape: 'polygon' | 'circle') => void
  /** A track placed by hand at the point. */
  trackAt: (lat: number, lon: number) => void
  /** Marks a point there: seen, worth a look, not yet a track. */
  pointAt: (lat: number, lon: number) => void
  /** Marks somewhere an asset can land: the divert table lists it. */
  landingAt: (lat: number, lon: number) => void
  copyPoint: (lat: number, lon: number) => void
}

export type GroundPoint = { lat: number; lon: number }

/** What can be made at a point on the map: appended to what is under the pointer, or alone on bare ground. */
export function groundMenu(at: GroundPoint, a: MenuActions): MenuItem[] {
  return [
    { label: 'New Zone', onSelect: () => a.drawZone('polygon') },
    { label: 'Add Track', onSelect: () => a.trackAt(at.lat, at.lon) },
    { label: 'Mark Point', onSelect: () => a.pointAt(at.lat, at.lon) },
    { label: 'Mark Landing Site', onSelect: () => a.landingAt(at.lat, at.lon) },
    { label: 'Copy Coordinates', meta: `${at.lat.toFixed(5)}, ${at.lon.toFixed(5)}`, onSelect: () => a.copyPoint(at.lat, at.lon) },
  ]
}

/** `assets` is the asset list itself, right-clicked where there is no row. */
export type MenuTarget = { type: 'asset' | 'track' | 'zone' | 'alert' | 'task' | 'team' | 'assets'; id: string }

/** The asset list, away from any row: what can be made there. */
export function assetsMenu(a: MenuActions): MenuItem[] {
  return [{ label: 'New Team', onSelect: () => a.newTeam(null) }]
}

const ZONE_KINDS: ZoneKind[] = ['keepIn', 'keepOut', 'watch', 'loiter']

/** Which team it is in, as a flyout: each team, checked where it is now, and a new one. */
function teamItems(asset: Asset, teams: Team[], a: MenuActions): MenuItem[] {
  const current = teamOf(teams, asset.id)
  return [
    { separator: true },
    {
      label: 'Team',
      meta: current?.name ?? 'None',
      submenu: [
        ...teams.map((t) => ({
          label: t.name,
          checked: t.id === current?.id,
          onSelect: () => a.setTeam(asset.id, t.id === current?.id ? null : t.id),
        })),
        ...(current ? [{ label: `Take out of ${current.name}`, onSelect: () => a.setTeam(asset.id, null) }] : []),
        { label: 'New Team…', onSelect: () => a.newTeam(asset.id) },
      ],
    },
  ]
}

/**
 * Who it is, as an operator marks it (IDENTITY_PLAN step 4): a star, an emergency called in by voice, an exercise.
 * Each says what it does, and takes itself back once set.
 */
function identityItems(x: { id: string; flags?: Flags; transponder?: Transponder; decisions?: { emergency?: unknown } }, a: MenuActions): MenuItem[] {
  const emergency = !!emergencyOf(x)
  return [
    { label: x.flags?.starred ? 'Unstar' : 'Star', meta: 'S', onSelect: () => a.setFlag(x.id, 'starred', !x.flags?.starred) },
    { label: emergency ? 'End Emergency' : 'Declare Emergency', onSelect: () => a.setFlag(x.id, 'emergency', !emergency) },
    { label: x.flags?.exercise ? 'Not an Exercise' : 'Mark as Exercise', onSelect: () => a.setFlag(x.id, 'exercise', !x.flags?.exercise) },
  ]
}

export function assetMenu(asset: Asset, task: Task | null, teams: Team[], a: MenuActions): MenuItem[] {
  // Nothing to order: only who it is.
  if (!catalogFor(asset).length) return identityItems(asset, a)
  const ap = asset.autopilot
  // What its flight controller does if the link is lost, for one that is hearing its node.
  const ifLost: MenuItem[] =
    ap?.connected && ap.armed
      ? [
          { separator: true },
          {
            label: 'If link lost',
            meta: CONTINGENCY_LABEL[ap.armed],
            submenu: CONTINGENCIES.map((c) => ({
              label: CONTINGENCY_LABEL[c],
              checked: ap.armed === c,
              onSelect: () => a.armContingency(asset.id, c),
            })),
          },
        ]
      : []
  // Flying its contingency, it takes no orders until resumed: that is the one thing to offer.
  if (ap?.contingency) {
    const resume: MenuItem[] = ap.connected ? [{ label: 'Resume', onSelect: () => a.resume(asset.id) }] : []
    return [{ heading: 'Link was lost' }, ...resume, ...ifLost, ...teamItems(asset, teams, a), { separator: true }, ...identityItems(asset, a)]
  }
  const items: MenuItem[] = [
    { heading: task ? 'Retask' : 'New Task' },
    ...catalogFor(asset).map<MenuItem>((type) => ({
      label: TASK_DEFS[type].label,
      icon: createElement(TaskGlyph, { type }),
      destructive: type === 'engage',
      onSelect: () => a.order(asset.id, type),
    })),
  ]
  if (task && !task.cancelRequested) {
    items.push({ separator: true }, { label: `Stop ${TASK_DEFS[task.spec.type].label}`, onSelect: () => a.stop(asset.id) })
  }
  return [...items, ...ifLost, ...teamItems(asset, teams, a), { separator: true }, ...identityItems(asset, a)]
}

/** A team's orders, split between its members, then its own settings. */
export function teamMenu(team: Team, members: Asset[], live: TeamOrder | null, a: MenuActions): MenuItem[] {
  const catalog = teamCatalog(members)
  const orders: MenuItem[] = catalog.length
    ? [
        { heading: live ? 'Retask' : 'New Task' },
        ...catalog.map<MenuItem>((type) => ({
          label: TASK_DEFS[type].label,
          icon: createElement(TaskGlyph, { type }),
          onSelect: () => a.order(team.id, type),
        })),
        ...(live ? [{ separator: true } as MenuItem, { label: `Stop ${TASK_DEFS[live.type].label}`, onSelect: () => a.stop(team.id) }] : []),
        { separator: true },
      ]
    : []
  return [
    ...orders,
    { label: 'Rename…', onSelect: () => a.renameTeam(team.id) },
    { separator: true },
    { label: 'Disband Team…', destructive: true, onSelect: () => a.disbandTeam(team.id) },
  ]
}

/** The assets the node says could investigate a track, and engage it, nearest first. */
export interface TrackCapable {
  investigate: Candidate[]
  engage: Candidate[]
  /** Why no one may engage it, when that is the track's doing rather than each asset's: "IFF: friend". */
  engageRefused?: string
}

/** Refusals that come from the track itself, so they hold for every asset alike. */
const TRACK_REFUSALS = ['IFF: friend']

/** The track's own reason no one may engage it, from the node's full answer, when there is one. */
export const engageRefusal = (all: Candidate[]) =>
  all.some((c) => !c.why) ? undefined : all.map((c) => c.why).find((w) => TRACK_REFUSALS.includes(w))

export function trackMenu(track: Track, capable: TrackCapable, tracks: Track[], a: MenuActions): MenuItem[] {
  // A few rows however big the fleet: what it is and what it means, then who could go and look, then who could engage.
  const items: MenuItem[] = [
    {
      label: 'Classify',
      meta: DISPOSITION_LABEL[track.disposition],
      submenu: CLASSIFY_OPTIONS.map((d) => ({
        label: DISPOSITION_LABEL[d],
        icon: createElement(FrameIcon, { disposition: d }),
        checked: track.disposition === d,
        onSelect: () => a.classify(track.id, d),
      })),
    },
    ...TRACK_FLAGS.map<MenuItem>((f) => ({
      label: FLAG_LABEL[f],
      checked: track[f],
      onSelect: () => a.flag(track.id, f, !track[f]),
    })),
    ...identityItems(track, a),
  ]
  const nearby = mergeCandidates(track, tracks)
  if (nearby.length)
    items.push({
      label: 'Merge with',
      submenu: nearby.map(({ track: o, m }) => ({ label: o.name, meta: distanceText(m), onSelect: () => a.merge(track.id, o.id) })),
    })
  const members = track.members ?? []
  // One member: the row is the split. Several: choose which.
  if (members.length === 1) items.push({ label: `Split ${members[0].name}`, onSelect: () => a.split(track.id, members[0].id) })
  if (members.length > 1)
    items.push({ label: 'Split', submenu: members.map((x) => ({ label: x.name, onSelect: () => a.split(track.id, x.id) })) })
  // The assets that could go, nearest first, as the node judges it. Nothing is offered against a track believed ours.
  const sections = [
    { type: 'investigate' as const, label: 'Investigate' },
    { type: 'engage' as const, label: 'Engage' },
  ]
  for (const s of sections) {
    // Refused for the track's own reason: the row stays, greyed, saying why.
    if (s.type === 'engage' && !capable.engage.length && capable.engageRefused) {
      items.push({ label: s.label, meta: capable.engageRefused, disabled: true, onSelect: () => {} })
      continue
    }
    if (!capable[s.type].length) continue
    const choices = capable[s.type].map((c) => ({
      label: c.callsign,
      meta: [c.munition, `${(c.distanceM / 1000).toFixed(1)} km`].filter(Boolean).join(' · '),
      onSelect: () => a.orderOnTrack(s.type, c.assetId, track.id),
    }))
    // Only one could go: no list to choose from, so the row is the order.
    const destructive = s.type === 'engage'
    if (choices.length === 1) items.push({ ...choices[0], label: `${s.label} · ${choices[0].label}`, destructive })
    else items.push({ label: s.label, meta: `${choices.length} assets`, destructive, submenu: choices })
  }
  return items
}

export function zoneMenu(zone: Zone, a: MenuActions): MenuItem[] {
  return [
    { label: 'Rename…', onSelect: () => a.renameZone(zone.id) },
    { separator: true },
    { heading: 'Kind' },
    ...ZONE_KINDS.map<MenuItem>((k) => ({
      label: ZONE_KIND_LABEL[k],
      checked: zone.kind === k,
      onSelect: () => a.setZoneKind(zone.id, k),
    })),
    { separator: true },
    { label: 'Delete Zone…', destructive: true, onSelect: () => a.deleteZone(zone.id) },
  ]
}

export function alertMenu(alert: Alert, a: MenuActions): MenuItem[] {
  const items: MenuItem[] = []
  if (alertActive(alert) && !alert.acknowledged) items.push({ label: 'Acknowledge', onSelect: () => a.acknowledge(alert.id) })
  items.push({ label: `Show ${alert.subject}`, onSelect: () => a.show(alert.subjectId) })
  if (alert.zoneId) items.push({ label: 'Show Zone', onSelect: () => a.show(alert.zoneId!) })
  return items
}

export function taskMenu(task: Task, assets: Asset[], a: MenuActions): MenuItem[] {
  const assignee = assets.find((x) => x.id === task.assetId)
  const items: MenuItem[] = []
  // An order for later can be started now, moved to another time, or stopped before it starts.
  if (isScheduled(task)) {
    items.push(
      { label: 'Start Now', onSelect: () => a.startNow(task) },
      { label: 'Change Time…', onSelect: () => a.retime(task) },
      { label: 'Stop', onSelect: () => a.cancelTask(task.id) },
    )
  }
  if (isActive(task) && !isScheduled(task) && !task.cancelRequested) items.push({ label: 'Stop', onSelect: () => a.stop(task.assetId) })
  if (assignee) items.push({ label: `Show ${assignee.callsign}`, onSelect: () => a.show(assignee.id) })
  return items
}
