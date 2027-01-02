# Emulator with a real Wi-Fi adapter and phone

This runs the receiver on a Linux computer. The Material window, the receiver's
Linux side and its Wi-Fi driver are emulated. The USB Wi-Fi adapter and
Bluetooth are the real ones in the computer, so a driver crash happens here
instead of in the car, with the full kernel log.

## Set up the computer once

It needs QEMU (`qemu-system-arm`), SDL2, libusb and Python with dbus and
GObject. Let the signed-in user open the adapter without root:

```sh
sudo tee /etc/udev/rules.d/70-avh.rules <<'RULES'
SUBSYSTEM=="usb", ATTR{idVendor}=="1111", ATTR{idProduct}=="1111", MODE="0660", TAG+="uaccess"
SUBSYSTEM=="usb", ATTR{idVendor}=="a69c", ATTR{idProduct}=="8d80", MODE="0660", TAG+="uaccess"
SUBSYSTEM=="usb", ATTR{idVendor}=="a69c", ATTR{idProduct}=="8d81", MODE="0660", TAG+="uaccess"
RULES
sudo udevadm control --reload
```

Plug the adapter in after this. The three entries are its storage, loader and
Wi-Fi modes.

## Run

```sh
./run.sh
```

1. The Material window opens. The adapter is taken from the computer while the
   emulator runs and given back when the window closes.
2. To pair a phone, open **Phone & Bluetooth**, turn on visibility and choose
   the computer in the phone's Bluetooth settings. Compare the code in the
   window with the phone.
3. Deleting a phone in the window also removes it from the computer.

With Material visible and a Bluetooth track playing, press **Left** or **Right** to simulate the steering buttons. The window sends one Previous or Next command per press. These shortcuts are inactive while the projection screen is visible.

Each run writes `logs/latest/`: `receiver.log` is the Linux side with every
kernel message, `adapter.log` the USB traffic, `bluetooth.log` the phone side
and `window.log` the interface.

| Variable | Effect |
| --- | --- |
| `LINUX=6` | Use Linux 6.18 instead of 3.14, with the same firmware files. |
| `DEBUG=1` | Check kernel memory for corruption. Much slower. |
| `NO_ADAPTER=1` | Do not open the USB adapter. |
| `NO_BLUETOOTH=1` | Leave the computer's Bluetooth alone. |
| `NO_WINDOW=1` | Linux side only. |
| `MEMORY=256` | Guest memory in MiB. |

## Limits

* The USB host controller, memory size and timing differ from the car. A run
  without a crash does not prove the car is safe.
* Pioneer's USB manager does not run here. Its own reaction to an unknown USB
  device is not reproduced.
* The computer's Bluetooth carries the phone connection used to start wireless
  Android Auto. Music and calls are not played.

## Build

```sh
tools/real-adapter/build.sh <unpacked firmware root> <musl headers> <output>
```

`NEW_WINDOW=1` rebuilds the Material window. `LTS=<folder>` adds the Linux 6
kernel and modules from a `drivers/lts/build.sh` output folder. `LINUX=6` needs
this. Pioneer's own Android Auto program runs on both kernels.
