# Media: thumbnails and live video

Roadmap item 6 from [LATTICE_BENCHMARK.md](../../reference/LATTICE_BENCHMARK.md#9-suggested-roadmap), covering benchmark rows
**O1** (entity thumbnails), **V1** (live video per camera asset) and **V2** (stream status).

**Goal:** an operator sees what the cameras see: a few stills on each track, and live video from any camera asset.
There is no real camera yet, so a placeholder stands in at the very edge, where a camera plugs in. Everything behind
it is the real path, so a real camera is configuration, not code.

It's split into six steps. Each ships something visible and leaves the app working.

---

## How Lattice models it (what we're copying)

| Lattice | Here |
| ------- | ---- |
| Objects API: upload a blob, get a path; `media` on an entity lists `MEDIA_TYPE_IMAGE` items by object path | The node's object store: `PutObject` on the client API, `GET /objects/<id>` over HTTP. An object's id is the SHA-256 of its bytes, so any copy checks itself. `Media` on an entity lists images by id |
| Objects replicated through a tiered CDN lookup | A node that is asked for an object it lacks fetches it from its peers over the mesh (a Zenoh query), checks the hash, and keeps it. Nothing moves until someone wants it |
| Video ingress (RTSP, SRT, …) re-served to the UI; `media` lists the stream | A media server, [MediaMTX](https://github.com/bluenviron/mediamtx), takes the camera's stream and serves it to browsers over WebRTC (WHEP). `VideoStream` on the camera asset gives the address |
| `StreamStatus` live / inactive / archived | Live while the asset's camera is working and its link is up, inactive otherwise. No archive |

## The placeholders, and what replaces them

| Placeholder now | Real later |
| --------------- | ---------- |
| ffmpeg draws a test pattern with the asset's callsign and the time, started by MediaMTX only while someone watches | The camera's RTSP or SRT stream as that path's `source` in `mediamtx.yml`, or the camera pushing to it |
| The sim takes a still from ffmpeg when a track is first held well and every minute after, labelled "SIMULATED" | A frame grabbed from the camera holding the track, uploaded the same way |

Both need ffmpeg (installed here through winget). `npm run dev` fetches MediaMTX v1.21.2 into `node/tools/` once.
Without either, the app runs on: tracks have no stills and the video tile says "No video".

---

## Steps

### Step 1 — Stills on tracks ✅

- Schema: `Media { repeated MediaItem items }` on `Entity`; `MediaItem { object_id, content_type, captured_time,
  caption }`; `PutObject { bytes, content_type }` on the client API, answered with the object's id.
- The node keeps objects in its database and serves `GET /objects/<id>`.
- The sim takes stills with ffmpeg and puts them on its tracks: when a track first reaches quality 10, then once a
  minute while held, keeping the last three.
- The track panel shows them as a strip; clicking one opens it large.

*Done when:* a track held for a minute has stills in its panel on ops-1, and a still opens large.

*As built:* `Media` (entity field 25) and `MediaItem`; `PutObject` (client message 18), answered with the id.
`objects.rs` holds the rules: the id is the SHA-256 in hex, images only (JPEG, PNG, WebP; never SVG, which can carry
script), at most 768 KiB. The node keeps objects in its database's `objects` table, the newest 2,000, and serves
`GET /objects/<id>` with a year's immutable cache. `sim/stills.ts` is the stand-in camera: ffmpeg draws a 480×270
JPEG, a dark frame with a crosshair, the track, who took it and the time, marked SIMULATED. The sim pictures a track
once it reaches quality 10 and every minute after while held, two at a time at most, keeping the last three; a
failed capture waits its minute too. `Track.media`; a merged track shows every member's. `Stills.tsx`: the panel's
strip under the header, newest first, and the viewer over the app (arrow keys step, Escape or a click closes).

*Verified:* node tests for the hash, the checks and the keep limit, and an API test putting a picture over the
WebSocket and reading it back over HTTP (a missing id is a 404, SVG is refused); the schema round trip carries two
stills. In a headless browser on asset-1, TRK-006 had a still from ECHO-5 within a minute, the image loaded at 480
px, and it opened large with "From ECHO-5 · 28 s ago". On ops-1 the same still was listed but its image was a 404:
the object is only on asset-1 until step 2.

### Step 2 — Stills across the mesh ✅

- A node asked for an object it doesn't hold asks its peers, checks the bytes against the id, keeps them, and serves
  them. Objects are capped at 1 MiB.

*Done when:* ops-2, which never received a `PutObject`, shows the same stills.

*As built:* every node answers `c2/<group>/obj/*` from what it holds itself, never by fetching on another's behalf,
so there are no loops. `Node::object` serves its own copy, or asks every reachable node (`Mesh::fetch_object`, a
Zenoh query to all), takes the first answer whose bytes hash to the id, keeps it and serves it. An answer that
doesn't match counts as a rejected peer message. Zenoh's routers carry the query through relays, so ops-2 reaches
asset-1 through ops-1. Nothing moves until someone looks: objects aren't part of anti-entropy. A cut link fetches
nothing. A miss takes the command timeout before the 404.

*Verified:* mesh test `an_object_is_fetched_through_a_relay_and_kept` (asset-1 — ops-1 — ops-2: ops-2 gets it,
keeps it, and a missing id comes back empty). In headless browsers TRK-006's still from ECHO-5 loaded at 480 px on
ops-1 (7070) and on ops-2 (7072), and opened large on both.

### Step 3 — The video path ✅

- `npm run dev` starts MediaMTX with one path per camera asset, each running ffmpeg's test pattern on demand.
- Schema: `VideoStream { url, status }` on the camera asset's sensor; the sim publishes it.

*Done when:* the WHEP address on ALPHA-1 plays the pattern in a plain WebRTC page.

*As built:* `media/mediamtx.yml`: WebRTC on 8889 (ICE on UDP 8189), RTSP on 8554, everything else off. Streams are
named by callsign, and one pattern path (`~^[A-Z]+-[0-9]+$`) is the placeholder for any camera without its own
entry: ffmpeg draws a dark feed matching the stills (noise, crosshair, a marker crossing so motion shows, the
callsign, a UTC clock, SIMULATED) at 960×540, 25 fps, H.264 baseline, pushed over RTSP/TCP. MediaMTX starts it on
the first viewer and stops it 10 s after the last. `frontend/scripts/ensure-media.mjs` (the `media` lane of
`npm run dev`) downloads MediaMTX v1.21.2 into `media/bin` (git-ignored) once, unpacking with Windows' own `tar.exe`
since Git's GNU tar can't read zip, and runs it; it uses one already on 8889, and without it says so and lets the
rest run. Schema: `VideoStream { url, status }` on `Sensor`, `StreamStatus` LIVE / INACTIVE. The sim gives every
camera asset (not a vessel's radar) `C2_MEDIA_URL/<CALLSIGN>/whep` (default `http://localhost:8889`), live while
its sensor isn't off. `Asset.video` in the browser.

*Verified:* the schema round trip with one live and one inactive stream. MediaMTX came up from the launcher; in
headless Chrome MediaMTX's own player at `/BRAVO-2` played 960 px video, its clock advancing 2 s every 2 s; after
the viewer went (its WebRTC session timed out about 40 s later) MediaMTX stopped ffmpeg 10 s on and none was left
running. A client on ops-1 saw all six camera assets with `http://localhost:8889/<CALLSIGN>/whep`, live. The first
launch showed the fallback working: unpacking failed and it said so, and everything else ran.

### Step 4 — The video tile ✅

- The asset panel opens with the camera's picture for an asset that has one: a 16:9 tile, "Live" or "Off" in its
  corner, click to enlarge. WHEP in the browser, no library.

*Done when:* selecting ALPHA-1 shows its pattern moving, and the time in it keeps up.

*As built:* `lib/whep.ts` plays any WHEP endpoint with the browser's own WebRTC: a receive-only video offer, sent
once its ICE candidates are gathered (at most 1.5 s), the answer applied, and the session's URL deleted on close.
`VideoTile.tsx` sits under the asset panel's header for any asset with a camera: 16:9, "Live" with a red dot in the
bottom-left corner (the top is where cameras burn in their own text), "Connecting…", "No signal" or "Camera off" in
the middle otherwise. A dropped picture is asked for again every 5 s. Click enlarges it over the app with the same
stream; Escape or a click puts it back.

*Verified:* in headless Chrome, selecting ALPHA-1 went from "Connecting…" to "Live" within 2 s, playing 960 px video
whose time advanced 2 s every 2 s; enlarged it played too, and Escape closed it; DELTA-4's played the same way.
Screenshots of the tile and the enlarged view looked right after moving the pill off the burned-in callsign.

### Step 5 — When the picture goes ✅

- The stream goes inactive when the camera is off (the asset's link timed out); the tile says so and reconnects on
  its own when it comes back. No ffmpeg or MediaMTX: "No video", and nothing else breaks.

*Done when:* an asset going quiet turns its tile to "Off", and it comes back by itself.

*As built:* the sim stops publishing an asset that goes quiet, so its last word was still "live". The node, which
already marks such an asset offline (`Store::set_connection`), now also marks its cameras' streams inactive; the
asset's next publish says what they are again. The tile follows the stream's status: "Camera off" with the
connection closed, and a fresh connection when it is live again. Any failure to get a picture (no media server, no
ffmpeg, a dropped session) reads "No video" and is retried every 5 s.

*Verified:* the store test now checks the stream goes inactive with the link and live again on the next publish. In
a fresh run, FOXTROT-6's tile read Live from 2 s, "Camera off" at 146 s with the panel saying Offline, and Live again
at 209 s by itself. With MediaMTX stopped, ALPHA-1's tile read "No video" within 2 s, and went Live 15 s after
MediaMTX was started again, without touching the page.

### Step 6 — A real camera, documented ✅

- How to plug one in (RTSP source, or a camera pushing), docs, the scorecard (O1, V1, V2) and PROGRESS.md.

*Done when:* the instructions, followed with ffmpeg playing a video file as the "camera", show it in the tile.

*As built:* [`media/README.md`](../../../media/README.md): the ports, how an asset says where its video is, the
placeholder, and the two ways a real camera plugs in: an RTSP camera as a path's `source` (on demand, over TCP), or
a camera pushing to `rtsp://<host>:8554/<CALLSIGN>`, which takes over from the placeholder with no configuration.
H.264 is what browsers play; an H.265-only camera needs transcoding. Browsers on another machine need
`C2_MEDIA_URL` set to an address they can reach. The benchmark's O1 ✅, V1 ✅ and V2 🟡 (no archive).

*Verified:* pushing an 8 s Mandelbrot clip in a loop to `ALPHA-1`, exactly as the README says, put it in ALPHA-1's
tile at 1280 px in place of the placeholder. Pulling it as a path's `source` from a stand-in RTSP camera played the
same, started on demand; over UDP MediaMTX logged lost packets, so the README's example pulls over TCP, which played
with none. All node tests, clippy (no new findings beyond two size lints from entities growing), `npm run build`,
the schema round trip, lint, `buf lint` and `buf breaking` pass.

---

## Out of scope for this item

- Recording and archive (`STREAM_STATUS_ARCHIVED`), file attachments (O2) and an object explorer (O3).
- Video across the mesh: the browser reaches the media server directly, as video normally rides its own link.
- Transcoding or adapting the bit rate to the link.
