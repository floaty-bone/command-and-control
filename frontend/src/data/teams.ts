import type { Asset } from './assets'
import { HEALTH_LABEL, HEALTH_RANK, healthOf, type Health } from './health'

/**
 * Assets that work together, under one name: an operator makes one, names it and changes who is in
 * it, and every operator sees the same team (the node merges edits as it does a zone's). A team is
 * given orders as one in a later step; here it is a row, a panel and its members' problems together.
 */
export interface Team {
  id: string
  name: string
  /** By asset id. One that has left the picture is simply not found. */
  memberIds: string[]
}

export const TEAM_NAME_MAX = 24

/** Its members the picture holds, in the order they are listed in. */
export const membersOf = (team: Team, assets: Asset[]): Asset[] =>
  team.memberIds.map((id) => assets.find((a) => a.id === id)).filter((a): a is Asset => !!a)

/** The team an asset is in, if any. An asset is in one team at a time. */
export const teamOf = (teams: Team[], assetId: string): Team | null => teams.find((t) => t.memberIds.includes(assetId)) ?? null

/**
 * A team's health, worst first: Offline only when no member is heard, since the team still works
 * while one is; a member out of contact otherwise counts as Failed, as the team can't count on it.
 */
export function teamHealth(members: Asset[]): Health {
  const hs = members.map(healthOf)
  if (hs.length && hs.every((h) => h === 'offline')) return 'offline'
  return hs
    .map((h): Health => (h === 'offline' ? 'fail' : h))
    .reduce<Health>((w, h) => (HEALTH_RANK[h] > HEALTH_RANK[w] ? h : w), 'healthy')
}

/** How its members stand, in a few words: "Healthy", or what is wrong and with how many: "1 offline · 1 warning". */
export function teamHealthText(members: Asset[]): string {
  const hs = members.map(healthOf)
  const parts = (['offline', 'fail', 'warn'] as Health[])
    .map((h) => [h, hs.filter((x) => x === h).length] as const)
    .filter(([, n]) => n > 0)
    .map(([h, n]) => `${n} ${HEALTH_LABEL[h].toLowerCase()}`)
  return parts.length ? parts.join(' · ') : HEALTH_LABEL.healthy
}

/** A name for a new team that no team has yet: TEAM 1, TEAM 2… */
export function nextTeamName(teams: Team[]): string {
  const taken = new Set(teams.map((t) => t.name))
  let n = 1
  while (taken.has(`TEAM ${n}`)) n++
  return `TEAM ${n}`
}
