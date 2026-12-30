# Receiver radio selection and diagnostics

Run `radio-check` for a read-only inventory or `radio-check --json` for the local
report, including MAC addresses. A positional path selects a saved sysfs tree.
Use `--root /path/to/snapshot` for a filesystem tree containing `sys`, `proc`,
`dev` and `etc`. Missing optional files are allowed. A USB chip ID is a hint.
The running driver and regulatory domain decide which channels support AP mode.
A Bluetooth patch file proves only that the file is present.

`radio-check --export-dir /path/to/new-directory` creates a private
`radio-check.json` with MACs, interface names, USB product and manufacturer
strings and Bluetooth settings omitted or masked. An existing file causes an
error. The command never collects, modifies or deletes factory logs. The console
still shows the local report, so share only the exported file.

## Board settings

Omitting `transport` prefers a usable internal Broadcom SDIO radio, then USB
cfg80211 interfaces in name order. Set `transport` to `onboard_sdio` or
`usb_wifi` to restrict selection. An optional `interface` pins a specific name.
Use `existing_interface` with a required name for a driver already initialized
by the OS. Every mode requires a dedicated, down interface, AP support on the
configured non-DFS 5 GHz channel and IPv4 forwarding disabled.

```json
{
  "ssid": "AVH Audio",
  "channel": 36,
  "android_virtual_port": 1,
  "transport": "usb_wifi",
  "interface": "wlan1"
}
```

An initialized Broadcom interface still needs the matched SDIO pair, correct
parent, supported driver and PHY. Supplying `board_nvram_sha256` also requires
the expected platform, stock radio firmware and matching qualified calibration.
Only an authorized session may request loading the installed SDIO module.
USB needs an OS-provided driver and firmware. The receiver never installs a
module or changes RF limits.

### AIC8800D80 (`AIC 88M80`) USB adapter notes

`radio-check` and `avh-receiver` recognize the `AIC 88M80` Wi-Fi 6 (2.4/5 GHz)
USB adapter across its three enumeration states:

1. Initial virtual CD-ROM / mass-storage state: `1111:1111` (manufacturer `AIC`,
   product `88M80`; other AIC8800 revisions use `a69c:5721`/`5723`/`5724`).
   Mode-switch requires the dual vendor SCSI CBW sequence (`0xf3` then `0xf2`):
   `usb_modeswitch -v 1111 -p 1111 -M "555342438765432100000000000010fd0000000000000000000000000000f3" -2 "555342438765432100000000000010fd0000000000000000000000000000f2"`.
2. Firmware-loader state: `a69c:8d80` (`aicsemi AIC Wlan`, 500 mA, bulk `0x01`/`0x82`).
3. Operational WLAN state: `a69c:8d81` / `a69c:88dc` after `aic_load_fw.ko` and
   `aic8800_fdrv.ko` upload firmware and register a `cfg80211` PHY.

Until `aic_load_fw.ko` + `aic8800_fdrv.ko` are compiled against the receiver's
Linux `3.14.19` kernel ABI and packaged into Part 1 Linux alongside a
modeswitcher and `hostapd`, `avh-receiver` reports `DriverUnavailable` on `"usb"`
when `1111:1111` (AIC `88M80`) or `a69c:8d80` is detected without a bound
`cfg80211` interface.

## Supervision

The daemon publishes owner-only JSON to `/run/avh-wireless.status`. Set
`AVH_WIRELESS_STATUS` to override the file in an existing runtime directory.
Fields include `state`, `interface`, `bus`, `mac`, `channel`, `ssid`, and
`last_error`. SSID and channel are configured values. Interface details on a
disconnect identify the last session. A connected transport alone cannot
confirm media playback, so `ProjectionActive` is reserved for a media-engine
confirmation. AP credentials stay out of status and diagnostic exports.

Before the service starts, the AIC watcher reports missing hardware, USB
detection, a delayed or failed driver, or service startup failure. Once
the service runs, its snapshots include the local `owner_pid` and four
values used by the [display report](../state/src/wireless.rs).

* `state` tracks detection, pairing, network setup, transport and disconnect.
* `configured` is a mask with bit 0 for Apple and bit 1 for Android.
* `platform` scopes the session or failure to Apple (1) or Android (2).
  Zero is a radio-wide report.
* `error` identifies the failed step. Only this code goes to the VM.
  The private error message and device identifiers stay on Linux.

The AIC profile configures Android Auto and [experimental wireless CarPlay](../docs/WIRELESS.md).
CarPlay uses the wired receiver's identity and MFi hardware. The ARM guest
checks the failure cases and network setup separately from a real session.

`AVH_WPA_SUPPLICANT`, `AVH_WPA_CLI` and `AVH_UDHCPD` accept absolute paths to
trusted, platform-compatible helpers. For systems where funcmng kills services
by name, use dedicated executable names supported by the installed binaries.
BusyBox applet selection may depend on the invoked name. An unexpected exit
or adapter replacement ends that session and records a diagnostic. Pioneer
and BlueZ listeners remain available and rediscover the radio on the next
authorized connection. A new session provisions a fresh AP key.
