// Start the media server for live video (docs/items/06-media/MEDIA_PLAN.md): MediaMTX with ../media/mediamtx.yml, serving each
// camera asset's stream to browsers over WebRTC on port 8889, unless something already listens there. The first run
// downloads MediaMTX into media/bin (git-ignored). Every camera's picture is a placeholder drawn by ffmpeg until a real
// camera is configured; without ffmpeg on the PATH the server still runs, and the video tiles say "No video".
// Stays alive either way so `concurrently -k` doesn't tear down the rest.
import { createConnection } from 'node:net'
import { spawn, spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, rmSync, writeFileSync } from 'node:fs'

const VERSION = 'v1.21.2'
const PORT = 8889
const DIR = '../media'
const BIN = `${DIR}/bin/mediamtx${process.platform === 'win32' ? '.exe' : ''}`
const ARCHIVE = {
  win32: `mediamtx_${VERSION}_windows_amd64.zip`,
  linux: `mediamtx_${VERSION}_linux_amd64.tar.gz`,
  darwin: `mediamtx_${VERSION}_darwin_${process.arch === 'arm64' ? 'arm64' : 'amd64'}.tar.gz`,
}[process.platform]

const listening = () =>
  new Promise((resolve) => {
    const s = createConnection({ port: PORT, host: '127.0.0.1' })
    s.once('connect', () => (s.destroy(), resolve(true)))
    s.once('error', () => resolve(false))
  })

/** Downloads and unpacks MediaMTX into media/bin. bsdtar reads zip too; Windows 10 and later ship it. */
async function fetchMediaMtx() {
  const url = `https://github.com/bluenviron/mediamtx/releases/download/${VERSION}/${ARCHIVE}`
  console.log(`media: downloading MediaMTX ${VERSION}`)
  const res = await fetch(url)
  if (!res.ok) throw new Error(`${url}: ${res.status}`)
  mkdirSync(`${DIR}/bin`, { recursive: true })
  const archive = `${DIR}/bin/${ARCHIVE}`
  writeFileSync(archive, Buffer.from(await res.arrayBuffer()))
  // Windows' own tar (bsdtar) by full path: Git's GNU tar, often first on the PATH, can't read zip.
  const tarExe = process.platform === 'win32' ? `${process.env.SystemRoot ?? 'C:/Windows'}/System32/tar.exe` : 'tar'
  const tar = spawnSync(tarExe, ['-xf', ARCHIVE, 'mediamtx' + (process.platform === 'win32' ? '.exe' : ''), 'LICENSE'], {
    cwd: `${DIR}/bin`,
    stdio: 'inherit',
  })
  rmSync(archive)
  if (tar.status !== 0 || !existsSync(BIN)) throw new Error('could not unpack it')
}

if (await listening()) {
  console.log(`a media server is already on port ${PORT}, using it`)
} else if (!ARCHIVE) {
  console.warn(`media: no MediaMTX build for ${process.platform}; video tiles will say "No video"`)
} else {
  try {
    if (!existsSync(BIN)) await fetchMediaMtx()
    if (spawnSync('ffmpeg', ['-version']).status !== 0) {
      console.warn('media: no ffmpeg on the PATH, so the placeholder cameras show nothing')
    }
    const child = spawn(BIN.replace(`${DIR}/`, './'), ['mediamtx.yml'], { cwd: DIR, stdio: 'inherit' })
    child.on('exit', (code) => console.warn(`media: MediaMTX exited (${code})`))
    for (const signal of ['SIGINT', 'SIGTERM']) process.on(signal, () => (child.kill(), process.exit()))
  } catch (e) {
    console.warn(`media: couldn't start MediaMTX (${e instanceof Error ? e.message : e}); video tiles will say "No video"`)
  }
}

setInterval(() => {}, 1 << 30)
