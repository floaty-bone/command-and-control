// The geoid for the simulator and the checks, which run in Node: the same file the app fetches and the node embeds,
// read from disk. Found by looking up from where the script runs for `geodesy/egm96-15.pgm`.
import { existsSync, readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { geoidLoaded, loadGeoid } from '../src/data/geoid'

export function loadGeoidFromDisk() {
  if (geoidLoaded()) return
  let dir = process.cwd()
  for (;;) {
    const p = join(dir, 'geodesy', 'egm96-15.pgm')
    if (existsSync(p)) return loadGeoid(readFileSync(p))
    const up = dirname(dir)
    if (up === dir) throw new Error('geodesy/egm96-15.pgm not found above ' + process.cwd())
    dir = up
  }
}

loadGeoidFromDisk()
