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
    [ -z "$started" ] || return
    pidof avh-receiver >/dev/null 2>&1 && return
    [ ! -L "$runtime" ] && [ ! -L "$wireless_log" ] || return
    [ -d "$runtime" ] || mkdir -m 700 "$runtime" || return
    [ ! -e "$bypass" ] || return
    echo "Starting wireless receiver in Pioneer SPP mode"
    AVH_WPA_SUPPLICANT=/usr/sbin/wpa_supplicant \
    AVH_WPA_CLI=/usr/sbin/wpa_cli \
    AVH_UDHCPD=/usr/sbin/udhcpd \
        "$receiver" pioneer "$config" >> "$wireless_log" 2>&1 &
    started=yes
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
        fi
        if [ "$pid" = 8d81 ] && [ -z "$reported" ]; then
            for net in "$dev":*/net/wlan*; do
                [ -d "$net" ] || continue
                echo "$key WLAN interface ${net##*/} present"
                reported=yes
                start_receiver
                break
            done
        fi
        return
    done
    [ -z "$last" ] || echo "$last disconnected"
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
    started=
    while [ ! -e "$bypass" ]; do
        scan
        sleep 2 || exit 0
    done
    echo "Bypass active. Wi-Fi watcher stopped."
) </dev/null >/dev/null 2>&1 &
exit 0
