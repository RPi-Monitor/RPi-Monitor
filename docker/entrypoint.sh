#!/bin/bash
#
# RPi-Monitor container entrypoint: starts rpimonitord and the nginx HTTPS
# reverse proxy (port 443, /rpimonitor/) in the foreground.
#
# Expects the host directories to be bind-mounted under /dockerhost and the
# VideoCore userland under /opt/vc (see docker-compose.yml); every step below
# is skipped gracefully when the corresponding mount is absent, so the daemon
# still starts on non-Pi hosts (e.g. CI smoke tests) with reduced statistics.
#
set -euo pipefail

# Raspberry Pi VideoCore libraries and binaries (read-only bind mount)
if [ -d /opt/vc/lib ]; then
    echo /opt/vc/lib > /etc/ld.so.conf.d/00-vmcs.conf
    ldconfig
    for bin in /opt/vc/bin/*; do
        [ -e "$bin" ] || continue
        ln -sf "$bin" "/usr/bin/$(basename "$bin")"
    done
fi

# Display the Docker host's hostname in the web UI instead of the container's
if [ -r /dockerhost/etc/hostname ]; then
    DOCKERHOST="$(cat /dockerhost/etc/hostname)"
    sed -i "s/'+data.hostname+'/'$DOCKERHOST'/g" /etc/rpimonitor/template/* 2>/dev/null || true
fi

# Basic-auth credentials for the nginx proxy. Preferably provided through a
# .env file (see docker/.env.example) - never hardcode them in the compose file.
# If not set, a random password is generated and printed once to the logs.
if [ -n "${RPI_MONITOR_USER:-}" ] || [ -n "${RPI_MONITOR_PASSWORD:-}" ]; then
    : "${RPI_MONITOR_PASSWORD:?RPI_MONITOR_PASSWORD must be set when RPI_MONITOR_USER is set}"
    htpasswd -bc /etc/nginx/.htpasswd "${RPI_MONITOR_USER:-admin}" "$RPI_MONITOR_PASSWORD"
    echo "RPi-Monitor: basic-auth user set to '${RPI_MONITOR_USER:-admin}' (see .env)" >&2
else
    RPI_MONITOR_PASSWORD="$(openssl rand -hex 16)"
    htpasswd -bc /etc/nginx/.htpasswd admin "$RPI_MONITOR_PASSWORD"
    echo "RPi-Monitor: RPI_MONITOR_USER/PASSWORD not set - generated basic-auth" >&2
    echo "RPi-Monitor: user 'admin', password '$RPI_MONITOR_PASSWORD' (set them in .env to fix)" >&2
fi

/usr/bin/rpimonitord -v &

exec nginx -g 'daemon off;'
