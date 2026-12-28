# Native panel interface

This guide covers the Linux workbench built with `./build.sh release`. For Material 06 use the [freestanding application guide](RECEIVER.md). The workbench has no physical update or recovery function.

Build 05 starts one persistent service via rcS. The display owner can attach to that service using the [GStreamer or direct surface route](STARTUP.md). The standalone viewer and bench tools below use an independent process.

A parent that already owns the display can launch `avh-panel surface SETTINGS.json`. Use private inherited stdin and stdout pipes. The program begins suspended. It accepts no network messages, paths, file descriptors or shell commands through this protocol. Diagnostics go to stderr. The desktop reference is in `viewer/src/`.

Send exactly five bytes per request. The first byte is the operation. The next two are unsigned little-endian X, then two bytes of Y. Coordinates range from 0 to 839 and 0 to 479. Use zero for both fields except for Down, Move and Up. Wait for each response before sending the next request.

| Code | Operation | Behavior |
| --- | --- | --- |
| 0 | Poll | Refresh receiver status and scheduled brightness |
| 1 | Down | Start a single contact |
| 2 | Move | Preview slider motion without writing settings |
| 3 | Up | Commit a valid contact and save changed settings atomically |
| 4 | Cancel | Abandon the gesture |
| 5 | Suspend | Drop the contact and ignore panel input |
| 6 | Resume | Return a complete frame and accept a new contact |
| 7 | Close | Acknowledge and exit |

Each reply begins with a little-endian 32-bit byte count. Zero means no redraw. The only other size is 1,612,800 bytes of 840 × 480 premultiplied RGBA8, row-major from the top left. Unexpected events, lengths or out-of-range coordinates cause an error. EOF ends the session. Schedule a Poll periodically, for example every 500 ms.

The parent decides when to show frames. On a priority change, switch immediately to the existing vehicle interface, cancel pending input, suspend the session and route audio through the authorized priority owner. Do not wait for a child process to display a safety-critical view. Discard stale frames and request Resume only after the parent has granted the surface again. Stop using the panel if the pipe closes. This interface alone cannot transfer vehicle ownership.

The optional PCM process is `avh-audio stream SETTINGS.json 48000 stereo`. Its input and output are interleaved signed 16-bit little-endian PCM. The same settings file drives the live mixer. See [Engineering](ENGINEERING.md) for other channel layouts. The desktop audio path is a local listening test. The original Pioneer startup and hardware services remain unchanged.
