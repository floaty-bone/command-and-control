import { spawn, spawnSync } from 'node:child_process'

/**
 * The stand-in camera for stills (MEDIA_PLAN.md): ffmpeg draws a dark frame with a crosshair, what it shows and
 * who took it, marked SIMULATED. A real camera replaces this function and nothing else: what comes back is a JPEG,
 * which goes to the node's object store like any other.
 */

const FFMPEG = process.env.C2_FFMPEG ?? 'ffmpeg'

/** Whether this machine has ffmpeg. Without it there are no stills, and nothing else changes. */
export const canCapture = spawnSync(FFMPEG, ['-version']).status === 0

// Windows' ffmpeg builds have no font configuration to fall back on, so name one.
const FONT = process.platform === 'win32' ? "fontfile='C\\:/Windows/Fonts/segoeui.ttf':" : ''

/** Text as drawtext takes it inside single quotes: its own escapes, and no quote to end it early. */
const quoted = (s: string) => `'${s.replace(/\\/g, '\\\\').replace(/'/g, '’').replace(/:/g, '\\:').replace(/%/g, '\\%')}'`

const text = (s: string, at: string, size: number, color: string) =>
  `drawtext=${FONT}text=${quoted(s)}:${at}:fontsize=${size}:fontcolor=${color}`

/** A 480×270 JPEG titled `title` with `detail` under it, or null if ffmpeg failed. */
export function capture(title: string, detail: string): Promise<Uint8Array | null> {
  const filters = [
    'noise=alls=6:allf=t',
    'drawbox=x=iw/2-24:y=ih/2:w=48:h=1:color=white@0.5:t=fill',
    'drawbox=x=iw/2:y=ih/2-24:w=1:h=48:color=white@0.5:t=fill',
    text(title, 'x=16:y=14', 18, 'white'),
    text(detail, 'x=16:y=38', 14, 'white@0.7'),
    text('SIMULATED', 'x=w-tw-14:y=h-th-12', 12, '0xffd60a'),
  ].join(',')
  const args = ['-hide_banner', '-loglevel', 'error', '-f', 'lavfi', '-i', 'color=c=0x2a2c30:s=480x270']
  args.push('-vf', filters, '-frames:v', '1', '-f', 'mjpeg', '-q:v', '4', 'pipe:1')
  return new Promise((resolve) => {
    const child = spawn(FFMPEG, args, { stdio: ['ignore', 'pipe', 'pipe'] })
    const out: Uint8Array[] = []
    let err = ''
    child.stdout.on('data', (b: Uint8Array) => out.push(b))
    child.stderr.on('data', (b: Uint8Array) => (err += String(b)))
    child.on('error', () => resolve(null))
    child.on('close', (code) => {
      if (code !== 0) console.warn(`sim: ffmpeg couldn't take a still: ${err.trim().split('\n')[0]}`)
      resolve(code === 0 ? Buffer.concat(out) : null)
    })
  })
}
