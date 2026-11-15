// The route planner's edit loop: rebuild c2-route's replay (dev build: c2-route is optimised there and incremental,
// so a one-line change rebuilds in a few seconds), plan every benchmark dump in dev/meshes again, and say against the
// stored reference which routes changed and how the time moved. No node, no demo restart.
//
//   npm run bench:route                      the benchmark set (dumps with a dev/meshes/bench/<name>.ref)
//   npm run bench:route -- --watch           again on every save under node/c2-route
//   npm run bench:route -- heuristic_inflation=1.2 fine_radius=4000    settings, as the replay takes them
//   npm run bench:route -- --only 1794148    the dumps whose name holds that text
//   npm run bench:route -- --all             every dump, the long ones too (minutes each)
//   npm run bench:route -- --accept          store this run as the reference
//   npm run bench:route -- --release         a release build (slower to build, ~10% quicker to plan)
//   npm run bench:route -- --jobs 2          plans at once (default 4)
//
// Each plan's full report is kept in target/tmp/c2-bench/<name>.txt and its mesh, with --mesh, in dev/meshes/replay/ for
// dev/mesh.html. Builds into CARGO_TARGET_DIR when set, so it can stay off the demo's node/target.
import { spawn, spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, readdirSync, readFileSync, watch, writeFileSync } from 'node:fs'
import { cpus } from 'node:os'
import { join, dirname } from 'node:path'
import { fileURLToPath } from 'node:url'

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..')
const NODE = join(ROOT, 'node')
const MESHES = join(ROOT, 'frontend', 'dev', 'meshes')
const BENCH = join(MESHES, 'bench')
// Beside the code, not the system's temp folder (the user, 2026-11-15: C: fills up).
const OUT = join(ROOT, 'target', 'tmp', 'c2-bench')

const args = process.argv.slice(2)
const flag = (f) => args.includes(f)
const value = (f, d) => (args.includes(f) ? args[args.indexOf(f) + 1] : d)
const release = flag('--release')
const jobs = Math.max(1, Number(value('--jobs', Math.min(4, cpus().length))))
const only = value('--only', '')
const settings = args.filter((a) => a.includes('='))
const target = process.env.CARGO_TARGET_DIR || join(NODE, 'target')
const exe = join(target, release ? 'release' : 'debug', 'examples', process.platform === 'win32' ? 'replay.exe' : 'replay')

function cases() {
  const all = readdirSync(MESHES).filter((f) => /_\d+\.json$/.test(f)).map((f) => f.slice(0, -5))
  return all
    .filter((n) => flag('--all') || existsSync(join(BENCH, `${n}.ref`)))
    .filter((n) => !only || n.includes(only))
    .sort()
}

function build() {
  const began = Date.now()
  const r = spawnSync('cargo', ['build', '-q', '-p', 'c2-route', '--example', 'replay', ...(release ? ['--release'] : [])], {
    cwd: NODE,
    stdio: 'inherit',
  })
  return r.status === 0 ? Date.now() - began : null
}

// "BENCH wall 883 ms · search 217 ms, 9542 expanded · Best 6.3603 9 pts #5ecc… · options: ci 1.0 10.8476 9 pts #5ecc… | …"
function parse(text) {
  const line = text.split('\n').filter((l) => l.startsWith('BENCH')).pop()
  if (!line) return null
  const m = line.match(/wall (\d+) ms · search (\d+) ms, (\d+) expanded · (.*?) · options: (.*)$/)
  if (!m) return null
  const route = (s) => {
    const r = s.trim().match(/^(.*?) ([\d.]+) (\d+) pts #([0-9a-f]+)$/)
    return r ? { name: r[1], cost: Number(r[2]), pts: Number(r[3]), hash: r[4] } : { name: s.trim(), hash: '?' }
  }
  const km = text.match(/Plan over ([\d.,]+) km/)
  return {
    line,
    km: km ? km[1] : '',
    wall: Number(m[1]),
    search: Number(m[2]),
    expanded: Number(m[3]),
    routes: [route(m[4]), ...m[5].split(' | ').map(route)],
  }
}

function run(name) {
  return new Promise((resolve) => {
    const out = flag('--mesh') ? [join(MESHES, 'replay', `${name}.json`)] : []
    const began = Date.now()
    const p = spawn(exe, [join(MESHES, `${name}.json`), ...out, ...settings], { cwd: NODE })
    let text = ''
    p.stdout.on('data', (d) => (text += d))
    p.stderr.on('data', (d) => (text += d))
    p.on('close', (code) => {
      writeFileSync(join(OUT, `${name}.txt`), text)
      resolve({ name, code, text, ms: Date.now() - began, got: parse(text) })
    })
  })
}

const pad = (s, n) => String(s).padEnd(n)
const lpad = (s, n) => String(s).padStart(n)
const pct = (a, b) => (b ? `${a >= b ? '+' : ''}${Math.round(((a - b) / b) * 100)}%` : '')

async function bench() {
  const names = cases()
  if (!names.length) {
    console.log(`No dumps to plan. Benchmark dumps are the ones with a reference in ${BENCH}; --all plans every one.`)
    return
  }
  const built = build()
  if (built === null) return console.log('Build failed.')
  mkdirSync(OUT, { recursive: true })
  if (flag('--mesh')) mkdirSync(join(MESHES, 'replay'), { recursive: true })
  console.log(`built in ${(built / 1000).toFixed(1)} s · planning ${names.length} at ${jobs} at once${settings.length ? ' · ' + settings.join(' ') : ''}`)

  const began = Date.now()
  const results = []
  const queue = [...names]
  await Promise.all(
    Array.from({ length: jobs }, async () => {
      while (queue.length) results.push(await run(queue.shift()))
    }),
  )
  results.sort((a, b) => a.name.localeCompare(b.name))

  console.log(`\n${pad('dump', 22)}${lpad('km', 6)}${lpad('wall', 9)}${lpad('ref', 9)}${lpad('Δ', 6)}${lpad('expanded', 10)}  routes`)
  let changed = 0
  let failed = 0
  let wall = 0
  let refWall = 0
  for (const r of results) {
    const refFile = join(BENCH, `${r.name}.ref`)
    const ref = existsSync(refFile) ? parse(readFileSync(refFile, 'utf8')) : null
    if (!r.got) {
      failed++
      const tail = r.text.trim().split('\n').slice(-3).join('\n      ')
      console.log(`${pad(r.name, 22)}  FAILED (exit ${r.code}): ${tail}`)
      continue
    }
    const g = r.got
    let routes = 'no reference'
    if (ref) {
      const diff = g.routes
        .map((x, i) => (ref.routes[i] && ref.routes[i].hash === x.hash ? null : `${x.name} ${ref.routes[i]?.cost ?? '?'}→${x.cost}`))
        .filter(Boolean)
      if (diff.length) changed++
      routes = diff.length ? `CHANGED ${diff.join(', ')}` : 'same'
      wall += g.wall
      refWall += ref.wall
    }
    console.log(
      `${pad(r.name, 22)}${lpad(g.km, 6)}${lpad(g.wall + ' ms', 9)}${lpad(ref ? ref.wall + ' ms' : '', 9)}${lpad(ref ? pct(g.wall, ref.wall) : '', 6)}${lpad(g.expanded, 10)}  ${routes}`,
    )
    if (flag('--accept')) writeFileSync(refFile, g.line + '\n')
  }
  console.log(
    `\n${results.length - failed} planned in ${((Date.now() - began) / 1000).toFixed(1)} s · routes ${changed ? `${changed} CHANGED` : 'all the same'}` +
      (refWall ? ` · plan time ${pct(wall, refWall)} on the reference` : '') +
      (failed ? ` · ${failed} FAILED` : '') +
      (flag('--accept') ? ' · stored as the reference' : '') +
      `\nreports: ${OUT}`,
  )
  return changed || failed
}

if (flag('--watch')) {
  let running = false
  let again = false
  const go = async () => {
    if (running) return void (again = true)
    running = true
    console.clear()
    await bench()
    running = false
    console.log('\nwatching node/c2-route for saves…')
    if (again) (again = false), go()
  }
  let timer
  watch(join(NODE, 'c2-route'), { recursive: true }, (_, f) => {
    if (!f || !/\.(rs|toml)$/.test(f)) return
    clearTimeout(timer)
    timer = setTimeout(go, 300)
  })
  go()
} else {
  process.exitCode = (await bench()) ? 1 : 0
}
