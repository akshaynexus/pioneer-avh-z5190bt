#!/bin/sh
# Start the Material preference store before funcmng. Installed as
# /etc/init.d/S71avh-prefs. Honors /tmp/avh-bypass and never fails rcS.

case "$1" in
    start)
        if [ ! -e /tmp/avh-bypass ]; then
            [ -x /usr/sbin/avh-prefsd ] && /usr/sbin/avh-prefsd || true
            [ -x /usr/sbin/avh-flightlog ] && /usr/sbin/avh-flightlog || true
        fi
        ;;
    stop)
        ;;
esac

exit 0
