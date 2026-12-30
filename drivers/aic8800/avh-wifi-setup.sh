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
modules=/lib/modules/3.14.19/extra
[ ! -e "$bypass" ] || exit 0

load_module() {
    [ ! -e "$bypass" ] || return 1
    [ -d "/sys/module/${2:-$1}" ] && return 0
    echo "Inserting $1"
    if ! insmod "$modules/$1.ko"; then
        echo "Failed to insert $1. Check dmesg and replug to retry."
        return 1
    fi
}

start_receiver() {
    [ ! -e "$bypass" ] || return
    if [ -n "$receiver_pid" ]; then
        kill -0 "$receiver_pid" 2>/dev/null && return
        wait "$receiver_pid" 2>/dev/null || :
        receiver_pid=
        echo "Wireless receiver exited. Retrying after a delay."
    fi
    # Bound retries when a helper fails, without requiring a power cycle.
    if [ "$retry" -gt 0 ]; then
        retry=$((retry - 1))
        return
    fi
    retry=5
    [ -x "$receiver" ] && [ -r "$config" ] || {
        echo "Wireless receiver or configuration missing"
        return
    }
    # insmod uses filenames with hyphens, sysfs uses underscores.
    if [ -f "$modules/usbip-core.ko" ]; then
        load_module usbip-core usbip_core || return
    fi
    if [ -f "$modules/vhci-hcd.ko" ]; then
        load_module vhci-hcd vhci_hcd || return
    fi
    # The watcher owns the launch across unplug/replug. Leave existing
    # sessions and their sockets alone if a watcher is started again.
    pidof avh-receiver >/dev/null 2>&1 && return
    [ ! -L "$runtime" ] && [ ! -L "$wireless_log" ] || return
    [ -d "$runtime" ] || mkdir -m 700 "$runtime" || return
    [ ! -e "$bypass" ] || return
    echo "Starting wireless receiver in Pioneer SPP mode"
    wpa=/usr/sbin/wpa_supplicant
    [ -x /usr/sbin/avh-wpa ] && wpa=/usr/sbin/avh-wpa
    AVH_WPA_SUPPLICANT="$wpa" \
    AVH_WPA_CLI=/usr/sbin/wpa_cli \
    AVH_UDHCPD=/usr/sbin/udhcpd \
        "$receiver" pioneer "$config" >> "$wireless_log" 2>&1 &
    receiver_pid=$!
}

scan() {
    for dev in /sys/bus/usb/devices/*; do
        [ -r "$dev/idVendor" ] || continue
        read -r vid < "$dev/idVendor" || continue
        case "$vid" in 1111|a69c) ;; *) continue ;; esac
        read -r pid < "$dev/idProduct" || continue
        case "$vid:$pid" in
            1111:1111)
                read -r maker < "$dev/manufacturer" || continue
                read -r model < "$dev/product" || continue
                [ "$maker:$model" = AIC:88M80 ] || continue ;;
            a69c:8d80|a69c:8d81) ;;
            *) continue ;;
        esac
        read -r bus < "$dev/busnum" || continue
        read -r num < "$dev/devnum" || continue
        key="$dev:$num:$pid"
        [ ! -e "$bypass" ] || return
        if [ "$key" != "$last" ]; then
            if [ "$vid" = 1111 ]; then
                node=$(printf '/dev/bus/usb/%03d/%03d' "$bus" "$num") || continue
                [ -c "$node" ] || continue
                echo "$key AIC 88M80 storage, switching $node"
                if /usr/sbin/aic-modeswitch "$node"; then
                    echo "Sent f3 then f2. Waiting for a69c:8d80 or 8d81."
                else
                    echo "Mode switch failed ($?). Replug to retry."
                fi
            else
                echo "$key detected $vid:$pid"
                load_module aic_load_fw || { last=$key; return; }
                if [ "$pid" = 8d81 ]; then
                    load_module aic8800_fdrv || { last=$key; return; }
                else
                    echo "Waiting for firmware to enumerate a69c:8d81."
                fi
            fi
            last=$key
            reported=
            retry=0
        fi
        if [ "$pid" = 8d81 ]; then
            for net in "$dev":*/net/wlan*; do
                [ -d "$net" ] || continue
                iface=${net##*/}
                if [ "$reported" != "$iface" ]; then
                    echo "$key WLAN interface $iface present"
                    reported=$iface
                fi
                # USB detection alone must not redirect wired CarPlay.
                # A provisioned wireless session binds its own server.
                start_receiver
                break
            done
        fi
        return
    done
    if [ -n "$last" ]; then
        echo "$last disconnected"
    fi
    last=
}

(
    umask 077
    mkdir "$lock" || exit 0
    trap 'rmdir "$lock"' EXIT
    trap 'exit 0' TERM INT
    [ ! -L "$log" ] || exit 0
    exec >> "$log" 2>&1
    echo "Watching for AIC 88M80 USB"
    last=
    receiver_pid=
    retry=0
    while [ ! -e "$bypass" ]; do
        scan
        sleep 2 || exit 0
    done
    echo "Bypass active. Wi-Fi watcher stopped."
) </dev/null >/dev/null 2>&1 &
exit 0
