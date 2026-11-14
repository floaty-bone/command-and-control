# Media: live video

Live video from camera assets goes through [MediaMTX](https://github.com/bluenviron/mediamtx), a media server, which
takes each camera's stream and serves it to browsers over WebRTC. `npm run dev` in `frontend/` downloads it into
`media/bin` the first time and starts it with [`mediamtx.yml`](./mediamtx.yml). The plan behind it is
[MEDIA_PLAN.md](../docs/items/06-media/MEDIA_PLAN.md).

| Port | What |
| ---- | ---- |
| 8889 (TCP) | WebRTC for browsers: `http://<host>:8889/<CALLSIGN>/whep`, and a test page at `/<CALLSIGN>` |
| 8189 (UDP) | WebRTC's media |
| 8554 (TCP) | RTSP, where cameras push or are pulled from |

Each camera asset's stream is named by its callsign. The asset says where to play it (`sensors[].video` on its entity,
which the simulator fills in as `C2_MEDIA_URL/<CALLSIGN>/whep`, `C2_MEDIA_URL` defaulting to `http://localhost:8889`),
and the asset panel plays it.

## The placeholder

Until a camera is configured, every callsign gets the placeholder at the bottom of `mediamtx.yml`: ffmpeg draws a dark
feed with a crosshair, the callsign, the time and SIMULATED. It starts when someone watches and stops 10 s after the
last viewer leaves. It needs `ffmpeg` on the PATH.

## Plugging in a real camera

The stream must be H.264 (or VP8, VP9 or AV1), which every browser plays over WebRTC. Most cameras send H.264; one
that only sends H.265 needs transcoding with ffmpeg first.

**A camera that serves RTSP** (most IP cameras, many drone video links): add its path to `mediamtx.yml`, above the
placeholder, and restart `npm run dev`. An exact name always wins over the placeholder's pattern.

```yaml
paths:
  ALPHA-1:
    source: rtsp://192.168.1.20:554/stream1
    # Pull only while someone watches, as the placeholder does.
    sourceOnDemand: true
    # Over TCP: no packets lost on a busy link, for a little more delay.
    rtspTransport: tcp
```

**A camera or encoder that pushes** over RTSP: point it at `rtsp://<this host>:8554/<CALLSIGN>`. For RTMP or SRT,
turn on `rtmp: true` or `srt: true` in the config first. No configuration: a stream pushed to a callsign takes over from the placeholder.

To try either without a camera, play a video file as one:

```sh
ffmpeg -re -stream_loop -1 -i clip.mp4 -c:v libx264 -preset ultrafast -tune zerolatency -profile:v baseline \
  -pix_fmt yuv420p -g 25 -bf 0 -f rtsp -rtsp_transport tcp rtsp://127.0.0.1:8554/ALPHA-1
```

Select ALPHA-1: its tile plays the file.

**A browser on another machine** must reach the media server, so the address on the asset can't be `localhost`:
start the simulator with `C2_MEDIA_URL=http://<this host's address>:8889`.
