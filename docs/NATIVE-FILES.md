# USB and disc browsing in Material

Park, select a playing or paused source, then tap **Files** on USB or **Track list** on Disc. Use **Previous** and **Next** to page through four items at a time. Tap **Open** to enter a folder, **Up a folder** to return to its parent, or a different track to play it. **Refresh** requests a fresh list after a source or media change. The player continues to follow receiver feedback.

This path handles the ordinary USB file list (form 3), data discs (forms 3–6 and 13) and audio CD tracks (forms 2 and 14) on CVJ2791-G 8.11. Database browsing, other USB modes and native seek by time have no verified binding. A busy or unsupported drive can still expose track controls. The local player and the browser demo have separate capabilities.

## Ownership and stale lists

The receiver shares its text banks across sources. Tuner data can remain after a source change. The [controller](../panel/port/avh811/catalog.h) makes a new asynchronous request and checks the drive, front source, folder, row IDs and manager acknowledgement before sending anything selectable to [Material](../panel/src/home/files.rs).

* Action 39 opens the list for the active session and front input. Only a parked, eligible player can request a list. The controller polls at 150 ms while browsing, allows three seconds for the first matching page and stops after exit.
* A separate 216-byte `material_native_catalog` packet holds a 24-byte header and four 48-byte rows. The rows carry bounded UTF-8 labels, type, folder, number and current status. An unready folder has no selectable ID. The regular telemetry packet stays a fixed size.
* Actions 139, 140 and 142 carry the ticket for the exact page the user saw. Scrolling, picking and going up re-read and compare the complete page before dispatch. A changed drive retires a held touch. Action 141 closes by session and front source. No list operation opens the factory browser.
* The receiver clamps its last five-line screen. Material uses the confirmed cursor and first row to keep a final partial page accessible. A request for playback does not change the reported track until feedback arrives.

## 8.11 controller evidence

All addresses are ARM virtual addresses. The [linker script](../panel/port/avh811/controller.ld) and [package checks](../src/package/controller/native.rs) bind these services to the pinned stock image.

| Operation | Trace |
| --- | --- |
| Start | The USB, data disc and CD callers near `2048b524`, `2048b27c` and `2048b318` pass front, type, form and track or folder. `203e5a0c` queues 136 bytes at `a0471d14`, sets the pending byte at `a0471d10` and signals the event. `203ee0f8` dispatches the request. |
| Ownership | At `a0470240`, offsets `31a`, `31d`, `33f`, `35d` and `366` identify the list, source, form, type and folder. Total, top and base at `3bc`, `3c4` and `3d0` must agree with the text bank. Parent at `368` must match the saved sublist at `b16`, with a valid item at `b18`. |
| Rows | `20399f98` returns one of two text banks at `a0458a5c` and `a045d140`. See `203e4b5c` and the callbacks at `203e9dc8`. Offsets `b20..b2f` carry total, base, top and cursor. The 42 slots at `b32` index rows at `b5c + 316 × slot`. Check ID at byte 0 and kind at 4. Folder ID is at 8, file folder at 10 and file number or ready state at 12. Decode up to 66 bytes at 53 with encoding at 119. |
| Navigation | `203e59e8` scrolls the main list, `203e5968` enters a confirmed folder and `203e5990` requests its parent. |
| Selection | `20487ce0` and neighbors encode USB folder and file (class 22, op 1, 10 bytes). The disc paths near `20485b88` and `20485810` send data disc (class 7, op 5, five bytes) or CD (class 7, op 0, one byte). |

The [packaged ARM test](../tools/native_catalog.rs) supplies media data, executes the real list request and dispatch code, taps the Material rows and captures the outbound commands. It covers paging, parent navigation, stale rows and drive removal. Disc hardware, USB device latency and actual playback still need a bench test.
