# iron-compositor

A wayland compositor for Iron OS written with [smithay](https://github.com/Smithay/smithay),
it replaces our weston fork.

It shows one fullscreen window (the newest toplevel, normally chromium) on the first connected
display and implements:
- `weston_kiosk_shell` (display on/off with state events, brightness, mouse click), the same
  protocol the service uses with weston
- `weston_capture_v1`, so `weston-screenshooter <path>` keeps working (screenshots also work
  while the display is off)
- xdg-shell incl. popups, linux-dmabuf, viewporter, wl_seat with touch, keyboard and (only while
  a mouse is connected or for a click) pointer

A touch on a display that is off only wakes the display, the touch is not passed to the app.
A touch that goes down within 10px of a screen border is ignored and doesn't wake the display:
the eGalax controllers of the lvgd frames make up touches at the very edge (mostly the bottom
corners) and hold them for minutes, chromium then takes real taps as a second finger. Once such a
touch moves more than 40px in it is a real one (a swipe from the edge) and the app gets a down
there; the phantoms jitter a few px, so leaving the edge needs more than going down there.
Touches still down are cancelled when the display turns off or the touchscreen disappears. A
touch without any motion for 30s is stuck (eGalax controllers lose releases, a real finger always
jitters): the app gets it cancelled (or an up if another finger is down) and the rest of it is
ignored until the next down on its slot.

Not implemented, on purpose for a kiosk:
- popup grabs: a tap outside a popup (e.g. an open `<select>`) is passed to the window below and
  the popup gets no keyboard focus, chromium closes its popups itself
- no cursor plane: the cursor (shown once a mouse moves, hidden by a touch) is composited, so
  while it is visible chromium's buffer is not scanned out directly
- no cursor theme: named cursors are drawn as a built in arrow

## Logs
The journal (40M on Iron OS) gets:
- `stats:` once a minute while frames are drawn: fps, render and flip times, failed frames
- `touch:` once a minute with touches or while a finger is still down: touches, how many only woke
  the display, how long fingers were down, touches again without a release, fingers still down and
  a 4x3 grid of where the touches were, touches that went down at the edge, stuck touches cancelled
  (edge touches only count as woke the display once they move in, but are listed as still down); a
  finger held for more than 30s (edge touches too) and a stuck touch cancelled are a warning right
  away
- errors and warnings, repeating ones at most once a minute, panics as `panic: ...`

## Debugging
A debug socket next to the wayland socket (`$XDG_RUNTIME_DIR/wayland-0-debug.sock`):

```
iron-compositor debug stats        # fps, commits/s, render times of the last 120 frames
iron-compositor debug events       # live stream of all events as json lines
iron-compositor debug dump         # the last 2000 rare events
iron-compositor debug damage on    # flash every area a client repaints
iron-compositor debug hud on       # graph: frame interval (line = 60fps), render time, commits
iron-compositor debug display off  # turn the display off/on like the service
```

Rare events (kept for `dump`): `display`, `kiosk_*` requests, `touch_down`/`touch_up` (position, if
a window got it, if it was swallowed: only woke the display or at the edge), `touch_stuck`,
`touch_cancel`, `pointer_button`, `key`, `input_device_*`, `window_*`, `output`, `capture`.
Frequent events (only live): `commit` (client, surface, damage rects), `frame` (render time,
interval), `flip` (time until the frame was on the display), `touch_motion`. The overlays also
show up in screenshots.

## Tests
`cargo test --features test-input` also runs `tests/touch.rs` (needs `/dev/dri/renderD128`): it starts
the compositor headless with a wayland client, injects touches over the debug socket (`inject ...`,
only with the test-input feature) and checks what the client gets for a tap, a lost release, a
finger down when the display turns off, a touch on the dark display, a touchscreen cancel and
touches at the edge.

## Run
`iron-compositor -S wayland-0` from iron-compositor.service (logind session on tty1, `Type=notify`: ready
once the wayland socket exists). The service-bootloader starts the unit and chromium.service
depends on it.

For testing without a display: `iron-compositor --headless --headless-size 1280x800` renders
offscreen on `/dev/dri/renderD128`. `cargo run --example kiosk-ctl -- on|off|brightness <n>|click <x> <y>`
sends kiosk protocol requests like the service.
