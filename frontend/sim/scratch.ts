import { mkdirSync } from 'node:fs'
import { resolve } from 'node:path'

/**
 * Where the checks keep their meshes, databases, sources and logs: `target/tmp` beside the code (gitignored; checks run from frontend/), not the
 * system's temp folder (the user, 2026-11-15: C: fills up; a mesh's databases hold terrain). `C2_SCRATCH` overrides.
 * Named as `node:os`'s, so a check imports it in its place.
 */
export function tmpdir(): string {
  const dir = process.env.C2_SCRATCH ?? resolve('../target/tmp')
  mkdirSync(dir, { recursive: true })
  return dir
}
