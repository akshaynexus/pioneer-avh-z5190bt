# Linux 6 and Material 07 remaining work

AVH-Z5190BT, India CVJ2791-G 8.11 · 1 January 2027

The reference is Linux 3.14.19. Linux 6.18.71 runs in the ARM lab. The
native Material image still boots the factory Linux payload. The controller
draws the actual UI, so guest frame timing alone cannot establish LCD speed.

**Start here.** Stabilize the paired benchmark, exercise the independent ISC
peer and finish the PCM and VPU lifecycle cases. These determine whether
the original services work reliably under load. Record the build, test,
logs and remaining limits when closing a task. Keep a port partial until
its software gaps and applicable receiver checks are closed.

## Reproducible performance

- [ ] Diagnose intermittent Linux 3 dual-CPU VExpress boot and display-owner
  timeouts in concurrent paced runs. The experimental timer change failed
  stress testing. Keep failed trials visible and verify a fix with repeated
  cold boots before comparing timings.
- [ ] Run matched 3.14 and 6.18 trials with the same root, libraries, storage,
  input sequence and CPU allocation. Include one and two guest CPUs. Report
  the 156 MiB Gerda CPU1 case separately. Use all available host threads
  across independent guests and record affinity, contention and failures.
- [ ] Reduce Linux 6 IPC latency, DSP deadline misses, codec time and panel
  memory use. Compare boot to usable Home, working set, CPU time, p50/p95/p99
  latency, underruns and exact PCM output on the same workload.
- [ ] Measure the mapped buffer optimization against full comparisons.
  Check identical pixels and packet reconstruction on retained buffers,
  skipped frames, reconnects and the Linux 3 socket path.
- [ ] Sustain **60 distinct frames/s** within **16.67 ms per frame** on the
  target during EQ drags, page changes and concurrent audio or projection.
  Separate touch dispatch, rendering, write completion, viewer confirmation
  and physical touch-to-light latency. Count dropped and repeated frames.
- [ ] Refresh [benchmark results](docs/KERNEL-BENCHMARKS.md) and the HTML
  charts from the same revision. Include regressions and measured sample
  counts. Confirm that AK Code reports every build and benchmark stage,
  including failed jobs.

## All 14 partial stock entries

The [port report](drivers/lts/README.md) groups these entries into ten areas.
Both Android entries share one Linux 6 module. The numbered items below
track the original entries individually.

- [ ] **01 · ISC messaging (`iscdrv`).** Compare the [transport](drivers/lts/isc/README.md)
  with the stock ARM path using independent peer FIFOs. Cover all five IRQs,
  cursor wrap, invalid metadata and failed bind or teardown. Verify reserved
  memory, cache ordering, locking and delivery to the actual controller.
- [ ] **02 · PCM (`gerda_pcm`).** Check stock `snd_pcm_wait` on short captures,
  device 4 drain, suspend, a full reply queue, close and reopen. Verify
  simultaneous playback and capture, DMA ownership, clocks, routing,
  samples and latency against the [ALSA reference](drivers/lts/pcm/README.md).
- [ ] **03 · Video (`vpu`).** Model 191 complete 16 KiB allocation units and
  DMA offsets in reserved guest RAM. Test deferred IRQ enable, register
  retention, late IRQs, safe quiescence, abort and delayed output on drain.
  Verify hardware-decoded pixels and display timing. Repeat the
  [840 × 480 playback test](drivers/lts/projection/video/README.md) against
  the two-second budget for 120 frames. The stock submission test currently
  verifies its captured bytes with a software decoder.
- [ ] **04 · Panasonic USB controller (`panasonic_udc`).** Resolve the
  [SDMAC aperture](drivers/lts/usb/README.md) discrepancy for channels 8
  and 9 before mapping them. Model queued payloads, completion, cancellation,
  copy-engine arbitration and competing ports. Verify PHY, PIO, IRQ, reset
  and shared USB/video clock behavior on both ports.
- [ ] **05 · CarPlay gadget (`g_carplay`).** Test sustained NCM and USB audio
  together through speed changes, unplug and reconnect. Verify a complete
  authorized wired iPhone session with the receiver's authentication chip.
- [ ] **06 · iAP2 gadget (`g_iap2`).** Check stock application enumeration,
  configuration changes and repeated teardown on both physical ports.
- [ ] **07 · iAP2 function (`usb_f_iap2`).** Validate bulk queue timing,
  short packets, cancellation, polling, stalled endpoints and stale handles
  against the complete vendor client under load.
- [ ] **08 · Android bulk (`aoa-acs`).** Confirm [accessory negotiation](drivers/lts/aoa/README.md),
  sustained traffic, stalls, suspend and re-enumeration on the physical host
  with supported Android phones and the original client.
- [ ] **09 · Android HID (`aoa-hid`).** Check descriptor registration,
  ordered touch reports, stale IDs, cancellation and recovery during an
  active Android Auto session, including rapid reconnects.
- [ ] **10 · Ethernet (`smsc911x`).** Verify bridge and PHY timing, link
  negotiation, IRQ polarity and burst delivery across reload and link loss.
- [ ] **11 · GPIO (`gpio-gerdac`).** Confirm pin routing and initial states,
  interrupt delivery, backup-off timing and the GPIO 150 power latch on a
  controlled fixture.
- [ ] **12 · I²C (`i2c-mn`).** Confirm the [channel 3](drivers/lts/i2c/README.md)
  clock source and effective 25 MHz input, pins and SPI 112. Validate
  real peripheral transfers, timeout recovery and resume before activation.
- [ ] **13 · NOR (`nor-mn`).** Confirm chip identification, read timing,
  mapping coherence and header policy. Keep receiver NOR read-only. Reserve
  program, erase, interruption and recovery tests for a recoverable fixture.
- [ ] **14 · Serial (`8250_mn`).** Check both UARTs, pin routing, SIOEXT
  flow control, console policy, sustained baud rates and interrupt recovery
  against the stock PIO configuration.

See the [stock comparisons](drivers/lts/GAPS.md) and
[Gerda board notes](drivers/lts/board/README.md) for register evidence.

## Integration and receiver checks

- [ ] Audit startup and run-time dependencies of the original ARM programs
  and libraries. Record device nodes, permissions, ioctls, mappings and
  behavior on failed calls. Check dynamic requests for the renamed
  `crc32c`, library-only `arc4` and six retired interfaces (`crypto_wq`,
  `chainiv`, `eseqiv`, `pcompress`, `krng`, `inet_lro`). Keep the
  [inventory](drivers/lts/inventory.sh) and evidence for all 163 entries
  synchronized. Modern facilities alone do not prove compatibility.
- [ ] Validate board startup, CPU1 handoff, interrupt routing, timers, L2
  cache, DMA coherence, power transitions and exclusive ownership of shared
  resources. Keep unverified physical nodes disabled. Check bootloader
  compatibility and the 3,522,048-byte kernel limit separately from the
  modules, firmware and root filesystem.
- [ ] Verify radio identification, calibration, firmware and Bluetooth
  pairing. Run [Android Auto and CarPlay](drivers/lts/projection/README.md)
  over cable and wireless, including microphone, navigation prompts,
  authentication, reconnection and wired fallback.
- [ ] Finish [Material parity checks](docs/MATERIAL-PARITY.md) for source
  feedback, audio settings, touch calibration, display crop and preferences.
  Verify retention across power cycles with the intended Linux service.
  Test camera and call priority, factory UI handoff and return to Home.
- [ ] Repeat native memory, stack and alignment checks, controller startup
  and abnormal restart tests. Rehearse [recovery](docs/RECOVERY.md) and
  follow the [bench checklist](docs/UNIT-TEST.md) before any receiver trial.
  Preserve stock firmware, settings, speaker protections and authentication.

## Recheck after changes

Run builds sequentially, with parallel jobs inside each build. Use the
[build guide](docs/BUILD.md), [lab guide](drivers/lts/README.md) and
[controller checks](AGENTS.md) for prerequisites and limits.

- [ ] Run the locked workspace tests, formatting, Clippy, ARM reference
  comparisons and both Linux 6 guest tests. Review `out/lts/ports.json`
  against the actual logs, including reload and recovery markers.
- [ ] Run `./build.sh all-compare`, `./build.sh vm-gerda-6-bench`,
  `./build.sh vm-wireless-compare` and the sustained video test. Preserve
  raw samples, hashes and failure logs alongside the summaries.
- [ ] Rebuild `receiver-native`, verify its checksums and stock reconstruction,
  then repeat `vm-native-test`, `vm-render-bench` and `vm-native-bench`.
  Keep guest images and native candidate files off receiver update media.
