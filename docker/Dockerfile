# syntax=docker/dockerfile:1
#
# Multi-arch RPi-Monitor image: linux/amd64, linux/arm64, linux/arm/v7 and
# linux/arm/v6 (Raspberry Pi Zero W), emitted as a single unified manifest
# list by one `docker buildx build --platform ...` invocation.
#
# Base image routing (per TARGETARCH/TARGETVARIANT, see the stage selection
# below):
#   - linux/amd64, linux/arm64, linux/arm/v7 -> official debian slim
#   - linux/arm/v6 -> Raspberry Pi OS Lite armhf base (ARMv6-compiled, runs on
#     every Pi incl. the Zero W; Debian armhf requires ARMv7+ and SIGILLs on
#     ARMv6). Built by tools/build-armv6-base.sh and published to ghcr.io.
#
# For local single-arch builds the defaults below are fine:
#   docker build -f docker/Dockerfile -t rpi-monitor:dev .
#
ARG BASE_DEBIAN=debian:bookworm-slim
ARG BASE_ARMV6=ghcr.io/rpi-monitor/rpi-os-armv6-base:trixie

FROM ${BASE_DEBIAN} AS base-amd64
FROM ${BASE_DEBIAN} AS base-arm64
FROM ${BASE_DEBIAN} AS base-armv7
FROM ${BASE_ARMV6} AS base-armv6
FROM base-${TARGETARCH}${TARGETVARIANT} AS base

# RPi-Monitor release to package (matches the tags on github.com/RPi-Monitor/RPi-Monitor).
# Empty = latest stable release. CI passes the git tag version on v* tags.
ARG RPIMONITOR_VERSION=

ENV DEBIAN_FRONTEND=noninteractive

# Every variant must provide /bin/sh and /bin/bash (entrypoint uses bash).
RUN test -x /bin/sh && test -x /bin/bash

# curl/jq/unzip are needed by the installer (the Perl runtime dependencies -
# perl, librrds-perl, libsnmp-extension-passpersist-perl, libjson-perl,
# libhttp-daemon-perl, libipc-sharelite-perl, libfile-which-perl - are
# installed by the installer itself via apt, which exists on all variants);
# nginx/openssl/apache2-utils provide the HTTPS reverse proxy on 443
# (see tools/reverseproxy and docs/user_manual/34_autentication.md).
RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates curl jq unzip \
        nginx openssl apache2-utils \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /tmp/rpimonitor-build
COPY install.sh ./RPi-Monitor-install_or_update.sh
# -y: non-interactive, --no-service: no systemd in a container.
# The installer downloads the release ZIP from GitHub and verifies its SHA256.
RUN if [ -n "${RPIMONITOR_VERSION}" ]; then VERSION_ARG="--version ${RPIMONITOR_VERSION}"; else VERSION_ARG=""; fi \
    && ./RPi-Monitor-install_or_update.sh -y --no-service ${VERSION_ARG} \
    && rm -rf /tmp/rpimonitor-build

# In a container the host's /proc, /sys, /etc and /usr/lib are bind-mounted
# under /dockerhost (see docker-compose.yml); point the statistic templates at
# them so they report host data instead of container data.
RUN sed -i 's|/sys/|/dockerhost/sys/|g; s|/proc/|/dockerhost/proc/|g' /etc/rpimonitor/template/* \
    && sed -i 's|/etc/os-release|/dockerhost/usr/lib/os-release|g' /etc/rpimonitor/template/version.conf

# HTTPS reverse proxy: self-signed certificate + vhost from tools/reverseproxy
# (proxies /rpimonitor/ to rpimonitord on localhost:8888, basic auth).
COPY tools/reverseproxy /etc/nginx/sites-available/reverseproxy
RUN mkdir -p /etc/ssl/localcerts \
    && openssl req -new -x509 -days 3650 -nodes -subj "/CN=rpi-monitor" \
         -out /etc/ssl/localcerts/RPi-Experiences-cert.pem \
         -keyout /etc/ssl/localcerts/RPi-Experiences-key.pem \
    && chmod 600 /etc/ssl/localcerts/* \
    && rm -f /etc/nginx/sites-enabled/default \
    && ln -s /etc/nginx/sites-available/reverseproxy /etc/nginx/sites-enabled/reverseproxy \
    # modernize the vhost for newer nginx (e.g. Raspberry Pi OS trixie's 1.26+):
    # "ssl on;" was removed (listen ... ssl already enables it), and newer
    # nginx.conf already sets server_tokens in the http block
    && sed -i '/^[[:space:]]*ssl on;/d' /etc/nginx/sites-available/reverseproxy \
    && if grep -q 'server_tokens' /etc/nginx/nginx.conf; then sed -i '/server_tokens/d' /etc/nginx/sites-available/reverseproxy; fi \
    && nginx -t
# NOTE: no default credentials are baked in - docker/entrypoint.sh writes
# /etc/nginx/.htpasswd at container start from RPI_MONITOR_USER /
# RPI_MONITOR_PASSWORD (usually provided via a .env file, see
# docker/docker-compose.yml and docker/.env.example), or generates a random
# password if they are not set.

COPY docker/entrypoint.sh /usr/local/bin/entrypoint.sh
RUN chmod +x /usr/local/bin/entrypoint.sh

# 80 redirects to HTTPS, 443 serves the UI behind basic auth; rpimonitord
# itself listens on 8888 (localhost only, behind the proxy).
EXPOSE 80 443
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD curl -fsS http://localhost:8888/ >/dev/null || exit 1

ENTRYPOINT ["/usr/local/bin/entrypoint.sh"]
