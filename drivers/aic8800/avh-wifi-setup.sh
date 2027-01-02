#!/bin/sh
# Start once after /tmp and sysfs are mounted. No USB role or gadget changes.
PATH=/sbin:/bin:/usr/sbin:/usr/bin
export PATH
bypass=/tmp/avh-bypass
lock=/run/avh-wifi.lock
log=/run/avh-wifi.log
receiver=/usr/sbin/avh-receiver
config=/etc/avh-wireless.json
runtime=/var/run/avh-rcv
wireless_log=/run/avh-wireless.log
status=/run/avh-wireless.status
modules=/lib/modules/3.14.19/extra
flightlog=/usr/sbin/avh-flightlog
[ ! -e "$bypass" ] || exit 0

flight_mark() {
    [ ! -e "$bypass" ] || return 0
    [ -x "$flightlog" ] || return 0
    "$flightlog" --mark "$1" >/dev/null 2>&1 || true
}

# Until the receiver owns the report, expose the three distinct startup
# outcomes: no adapter, USB detected, or driver/service startup failure.
startup_status() {
    [ "$startup" != "$1" ] || return
    if [ -n "$receiver_pid" ] && kill -0 "$receiver_pid" 2>/dev/null; then
        return
    fi
    pidof avh-receiver >/dev/null 2>&1 && return
    printf '{"state":"%s","bus":"usb"}\n' "$1" > "$lock/status" &&
        mv -f "$lock/status" "$status" && startup=$1
}

load_module() {
    [ ! -e "$bypass" ] || return 1
    [ -d "/sys/module/${2:-$1}" ] && return 0
    echo "Inserting $1"
    flight_mark "insmod_start $1"
    # mtdblock keeps the last erase block in RAM and ignores flush requests,
    # so fsync alone loses this mark if the module takes the kernel down.
    # Writing back the remaining metadata pushes that block out to flash.
    sync
    if ! insmod "$modules/$1.ko"; then
        echo "Failed to insert $1. Check dmesg and replug to retry."
        flight_mark "insmod_fail $1"
        return 1
    fi
    flight_mark "insmod_ok $1"
}

start_receiver() {
    [ ! -e "$bypass" ] || return
    if [ -n "$receiver_pid" ]; then
        kill -0 "$receiver_pid" 2>/dev/null && return
        wait "$receiver_pid" 2>/dev/null || :
        receiver_pid=
        startup_status ServiceUnavailable
        echo "Wireless receiver exited. Retrying after a delay."
        flight_mark "receiver_exit"
    fi
    # Bound retries when a helper fails, without requiring a power cycle.
    if [ "$retry" -gt 0 ]; then
        retry=$((retry - 1))
        return
    fi
    retry=5
    [ -x "$receiver" ] && [ -r "$config" ] || {
        echo "Wireless receiver or configuration missing"
        startup_status ServiceUnavailable
        return
    }
    # insmod uses filenames with hyphens, sysfs uses underscores.
    if [ -f "$modules/usbip-core.ko" ]; then
        load_module usbip-core usbip_core || { startup_status ServiceUnavailable; return; }
    fi
    if [ -f "$modules/vhci-hcd.ko" ]; then
        load_module vhci-hcd vhci_hcd || { startup_status ServiceUnavailable; return; }
    fi
    # The watcher owns the launch across unplug/replug. Leave existing
    # sessions and their sockets alone if a watcher is started again.
    pidof avh-receiver >/dev/null 2>&1 && return
    [ ! -L "$runtime" ] && [ ! -L "$wireless_log" ] || return
    [ -d "$runtime" ] || mkdir -m 700 "$runtime" || return
    [ ! -e "$bypass" ] || return
    echo "Starting wireless receiver in Pioneer SPP mode"
    flight_mark "receiver_start"
    wpa=/usr/sbin/wpa_supplicant
    [ -x /usr/sbin/avh-wpa ] && wpa=/usr/sbin/avh-wpa
    AVH_WPA_SUPPLICANT="$wpa" \
    AVH_WPA_CLI=/usr/sbin/wpa_cli \
    AVH_UDHCPD=/usr/sbin/udhcpd \
        "$receiver" pioneer "$config" >> "$wireless_log" 2>&1 &
    receiver_pid=$!
    startup=
}

scan() {
    present=
    for dev in /sys/bus/usb/devices/*; do
        [ -r "$dev/idVendor" ] || continue
        read -r vid < "$dev/idVendor" || continue
        read -r pid < "$dev/idProduct" || continue
        if [ "$vid" != 1d6b ]; then
            present="$present $vid:$pid"
            case " $seen_usb " in
                *" $vid:$pid "*) ;;
                *)
                    echo "USB seen $vid:$pid"
                    flight_mark "usb_seen $vid:$pid"
                    seen_usb="$seen_usb $vid:$pid"
                    ;;
            esac
        fi
        case "$vid" in 1111|a69c|368b) ;; *) continue ;; esac
        case "$vid:$pid" in
            1111:1111)
                maker=
                model=
                [ -r "$dev/manufacturer" ] && read -r maker < "$dev/manufacturer" || :
                [ -r "$dev/product" ] && read -r model < "$dev/product" || :
                if [ "$maker:$model" != AIC:88M80 ]; then
                    case " $noted " in
                        *" 1111:1111-id "*) ;;
                        *)
                            echo "Unrecognized USB 1111:1111"
                            flight_mark "usb_1111_mismatch"
                            noted="$noted 1111:1111-id"
                            ;;
                    esac
                    continue
                fi ;;
            a69c:8d80|a69c:8d81) ;;
            *)
                case " $noted " in
                    *" $vid:$pid "*) ;;
                    *)
                        echo "Unrecognized USB $vid:$pid"
                        flight_mark "usb_unrecognized $vid:$pid"
                        noted="$noted $vid:$pid"
                        ;;
                esac
                continue ;;
        esac
        read -r bus < "$dev/busnum" || continue
        read -r num < "$dev/devnum" || continue
        key="$dev:$num:$pid"
        [ ! -e "$bypass" ] || return
        if [ "$key" != "$last" ]; then
            startup_status RadioDetected
            pending=0
            if [ "$vid" = 1111 ]; then
                node=$(printf '/dev/bus/usb/%03d/%03d' "$bus" "$num") || continue
                [ -c "$node" ] || continue
                echo "$key AIC 88M80 storage, switching $node"
                flight_mark "modeswitch_start $vid:$pid"
                if /usr/sbin/aic-modeswitch "$node"; then
                    echo "Sent f3 then f2. Waiting for a69c:8d80 or 8d81."
                    flight_mark "modeswitch_ok"
                else
                    rc=$?
                    echo "Mode switch failed ($rc)."
                    flight_mark "modeswitch_fail rc=$rc"
                    startup_status DriverUnavailable
                    # A busy or slow adapter gets three attempts per plug-in.
                    tries=$((tries + 1))
                    [ "$tries" -ge 3 ] || return
                fi
            else
                echo "$key detected $vid:$pid"
                flight_mark "usb_detected $vid:$pid"
                load_module aic_load_fw || { startup_status DriverUnavailable; last=$key; return; }
                if [ "$pid" = 8d81 ]; then
                    # Built in on 3.14. The 6.18 lab ships cfg80211 as a
                    # module and BusyBox insmod does not resolve dependencies.
                    if [ -f "$modules/cfg80211.ko" ]; then
                        load_module cfg80211 || { startup_status DriverUnavailable; last=$key; return; }
                    fi
                    load_module aic8800_fdrv || { startup_status DriverUnavailable; last=$key; return; }
                else
                    echo "Waiting for firmware to enumerate a69c:8d81."
                fi
            fi
            last=$key
            reported=
            retry=0
        fi
        if [ "$pid" = 8d81 ]; then
            # This driver parents wlan0 to the USB device, not its interface.
            for net in "$dev"/net/wlan* "$dev":*/net/wlan*; do
                [ -d "$net" ] || continue
                iface=${net##*/}
                if [ "$reported" != "$iface" ]; then
                    echo "$key WLAN interface $iface present"
                    flight_mark "wlan_ready"
                    reported=$iface
                fi
                # USB detection alone must not redirect wired CarPlay.
                # A provisioned wireless session binds its own server.
                start_receiver
                return
            done
        fi
        # A USB device alone cannot host the phone's Wi-Fi network. Allow
        # ten seconds for firmware re-enumeration and delayed netdev creation.
        pending=$((pending + 1))
        if [ "$pending" -eq 6 ]; then
            echo "No WLAN interface from $vid:$pid"
            flight_mark "wlan_timeout $vid:$pid"
            startup_status DriverUnavailable
        fi
        return
    done
    if [ -n "$last" ]; then
        echo "$last disconnected"
        flight_mark "usb_disconnected"
    fi
    tries=0
    last=
    # Forget only unplugged devices. Clearing the list logged and wrote a
    # flash mark for every attached USB stick on each scan.
    seen_usb=$present
    startup_status NoWifiDetected
}

(
    umask 077
    mkdir "$lock" || exit 0
    trap 'rm -f "$lock/status"; rmdir "$lock"' EXIT
    trap 'exit 0' TERM INT
    [ ! -L "$log" ] || exit 0
    exec >> "$log" 2>&1
    echo "Watching for AIC 88M80 USB"
    last=
    startup=
    receiver_pid=
    retry=0
    tries=0
    noted=
    seen_usb=
    while [ ! -e "$bypass" ]; do
        scan
        sleep 2 || exit 0
    done
    echo "Bypass active. Wi-Fi watcher stopped."
) </dev/null >/dev/null 2>&1 &
exit 0
