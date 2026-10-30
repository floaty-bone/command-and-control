// Start BRAVO-2's flight controller firmware on this PC (firmware/build/host/mcu-sitl-quadcopter), unless something is already
// listening on its link, 127.0.0.1:5760. It flies BRAVO-2 for asset-1 (HARDWARE_PLAN.md): asset-1 dials it with
// --mcu. It starts hovering 300 m over its home, as the demo has BRAVO-2 already airborne.
// Building it needs a C++ compiler: Visual Studio's Build Tools on Windows (firmware\build.cmd), else CMake.
// Without one, the demo runs on and BRAVO-2 shows "Autopilot: No contact".
// Stays alive either way so `concurrently -k` doesn't tear down the rest.
import { createConnection } from 'node:net'
import { spawn, spawnSync } from 'node:child_process'
import { existsSync } from 'node:fs'

const PORT = 5760
const FIRMWARE = '../firmware'
// BRAVO-2 is quadcopter (firmware/vehicles/quadcopter).
const EXE = `${FIRMWARE}/build/host/mcu-sitl-quadcopter${process.platform === 'win32' ? '.exe' : ''}`

const listening = () =>
  new Promise((resolve) => {
    const s = createConnection({ port: PORT, host: '127.0.0.1' })
    s.once('connect', () => (s.destroy(), resolve(true)))
    s.once('error', () => resolve(false))
  })

if (await listening()) {
  console.log(`a flight controller is already on 127.0.0.1:${PORT}, using it`)
} else {
  const build =
    process.platform === 'win32'
      ? // `.\` because cmd may be set not to look in the current directory (NoDefaultCurrentDirectoryInExePath).
        spawnSync('cmd', ['/c', '.\\build.cmd'], { cwd: FIRMWARE, stdio: 'inherit' })
      : spawnSync('sh', ['-c', 'cmake -S . -B build/host -G Ninja && cmake --build build/host'], { cwd: FIRMWARE, stdio: 'inherit' })
  if (build.status !== 0 || !existsSync(EXE)) {
    console.warn('mcu: could not build the firmware; BRAVO-2 will show no contact with its autopilot')
  } else {
    const child = spawn(EXE, ['--port', String(PORT), '--battery', '64', '--start-alt', '300'], { stdio: 'inherit' })
    child.on('exit', (code) => console.warn(`mcu: mcu-sitl-quadcopter exited (${code})`))
  }
}

setInterval(() => {}, 1 << 30)
