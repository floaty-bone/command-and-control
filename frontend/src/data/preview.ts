import type { ClientMessage } from '../gen/c2/v1alpha/api_pb'
import { entityToZone, fromTime, specFromProto } from '../proto/convert'
import type { Asset } from './assets'
import { TASK_DEFS, destination, type Task } from './tasks'
import type { Team } from './teams'
import type { Track } from './tracks'
import { shortTime } from './when'
import { zoneCenter, type LatLon, type Zone } from './zones'

/**
 * What one of the agent's proposals would change, as the map draws it until it is decided
 * (REWORK_PLAN 3.1): new or changed zones' outlines, a leg from each asset to where it would go, an
 * orbit's ring, and the things it names but doesn't move, marked so the operator sees which.
 */
export interface Preview {
  id: string
  zones: Zone[]
  legs: { assetId: string; to: LatLon; label: string }[]
  rings: { assetId: string; center: LatLon; radiusM: number; label: string }[]
  /** Assets, tracks and zones it names, by id. */
  marks: string[]
}

export interface PreviewPicture {
  assets: Asset[]
  tracks: Track[]
  zones: Zone[]
  teams: Team[]
  tasks: Task[]
}

/** The preview of a proposal's requests, as far as the picture lets it be drawn. */
export function previewOf(id: string, changes: ClientMessage[], p: PreviewPicture, now: number): Preview {
  const out: Preview = { id, zones: [], legs: [], rings: [], marks: [] }
  const mark = (...ids: string[]) => out.marks.push(...ids.filter(Boolean))
  const assetOfTask = (taskId: string) => p.tasks.filter((t) => t.id === taskId || t.parentId === taskId).map((t) => t.assetId)
  for (const { body } of changes) {
    switch (body.case) {
      case 'publishEntity': {
        const e = body.value.entity
        if (!e) break
        if (e.geoShape) out.zones.push(entityToZone(e))
        else if (e.team) mark(...e.team.memberIds)
        else if (e.rule) mark(e.rule.zoneId)
        break
      }
      case 'createTask': {
        const { assigneeId, teamId, spec, startTime } = body.value
        const s = specFromProto(spec?.spec)
        const team = p.teams.find((t) => t.id === (teamId || assigneeId))
        const assets = team ? team.memberIds : [assigneeId]
        const at = startTime ? ` · ${shortTime(fromTime(startTime), now)}` : ''
        const label = `${TASK_DEFS[s.type].label}${s.type === 'search' ? ` ${s.zoneName}` : ''}${at}`
        for (const assetId of assets) {
          if (s.type === 'orbit') {
            out.rings.push({ assetId, center: s.center, radiusM: s.radiusM, label })
            continue
          }
          const zone = s.type === 'search' ? p.zones.find((z) => z.id === s.zoneId) : undefined
          const to = zone ? zoneCenter(zone) : destination(s, p.tracks)
          if (to) out.legs.push({ assetId, to, label })
          else mark(assetId)
        }
        if (s.type === 'search') mark(s.zoneId)
        break
      }
      case 'deleteEntity':
        mark(body.value.entityId)
        break
      case 'overrideEntity':
        mark(body.value.entityId)
        break
      case 'cancelTask':
      case 'rescheduleTask':
        mark(...assetOfTask(body.value.taskId))
        break
    }
  }
  // A changed zone is drawn as its new outline; the old one stays as it is.
  out.marks = [...new Set(out.marks)].filter((m) => !out.zones.some((z) => z.id === m))
  return out
}
