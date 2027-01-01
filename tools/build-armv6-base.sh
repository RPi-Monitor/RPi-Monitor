#!/usr/bin/env bash
#
# build-armv6-base.sh - build a minimal linux/arm/v6 base image from an
# official Raspberry Pi OS Lite (32-bit) image.
#
# Raspberry Pi OS armhf is compiled for ARMv6 (ARM1176JZF-S, Pi Zero W), so
# the extracted rootfs runs on every Raspberry Pi, unlike Debian armhf which
# requires ARMv7+ and crashes with SIGILL on the Pi Zero. The imported image
# has /bin/sh, /bin/bash and working apt repositories, and is tagged with
# --platform linux/arm/v6 so buildx resolves it for linux/arm/v6 builds.
#
# Usage:
#   sudo ./tools/build-armv6-base.sh [IMAGE_NAME]
#
# Environment (defaults pinned to the 2026-12-03 trixie lite release):
#   RPI_OS_IMAGE_URL     URL of the .img.xz
#   RPI_OS_IMAGE_SHA256  expected SHA256 of the .img.xz
#   PLATFORM             OCI platform to tag the image with (linux/arm/v6)
#   SKIP_RUN_CHECK=1     skip the docker run sanity check (no qemu binfmt)
#
# NOTE for CI: this imports into the host Docker daemon. When the multi-arch
# build uses a docker-container buildx driver, it cannot see the host's local
# images - push the base to a registry first (CI does this to ghcr.io) and
# reference it via the BASE_ARMV6 build arg of docker/Dockerfile.
#
set -euo pipefail

IMAGE_NAME="${1:-rpi-os-armv6-base:trixie}"
PLATFORM="${PLATFORM:-linux/arm/v6}"
RPI_OS_IMAGE_URL="${RPI_OS_IMAGE_URL:-https://downloads.raspberrypi.com/raspios_lite_armhf/images/raspios_lite_armhf-2026-12-03/2026-12-03-raspios-trixie-armhf-lite.img.xz}"
RPI_OS_IMAGE_SHA256="${RPI_OS_IMAGE_SHA256:-8645c4911d5ca9d05f553187791c698b86f8044cea5105c96fea99c4a8f520cf}"

WORK="$(mktemp -d)"
LOOP=""
MNT="$WORK/mnt"
cleanup() {
    if mountpoint -q "$MNT" 2>/dev/null; then umount "$MNT"; fi
    [ -n "$LOOP" ] && losetup -d "$LOOP" 2>/dev/null || true
    rm -rf "$WORK"
}
trap cleanup EXIT
mkdir -p "$MNT"

echo "==> Downloading $RPI_OS_IMAGE_URL"
curl -fL --retry 3 -o "$WORK/os.img.xz" "$RPI_OS_IMAGE_URL"

echo "==> Verifying SHA256"
echo "$RPI_OS_IMAGE_SHA256  $WORK/os.img.xz" | sha256sum -c -

echo "==> Decompressing"
xz -d -k -T0 "$WORK/os.img.xz"

echo "==> Locating the rootfs partition (type 83 Linux) in the image"
# machine-readable partition table; fields: "<dev> : start= N, size= M, type=83"
read -r START SECTORS <<<"$(sfdisk -d "$WORK/os.img" | awk -F'start=|size=|type=' '/type=83/ { gsub(/[ ,]/, "", $2); gsub(/[ ,]/, "", $3); print $2, $3 }')"
if [ -z "${START:-}" ] || [ -z "${SECTORS:-}" ]; then
    echo "ERROR: no Linux (type 83) partition found in $WORK/os.img" >&2
    sfdisk -d "$WORK/os.img" >&2 || true
    exit 1
fi
OFFSET=$((START * 512))
SIZELIMIT=$((SECTORS * 512))
echo "    rootfs partition: start=$START sectors=$SECTORS (offset=$OFFSET)"

echo "==> Attaching it as a loop device and importing into Docker as $IMAGE_NAME ($PLATFORM)"
LOOP="$(losetup -o "$OFFSET" --sizelimit "$SIZELIMIT" -f --show "$WORK/os.img")"
mount "$LOOP" "$MNT"
# Slim the rootfs before import. Inside the RPi-Monitor container the host
# provides the kernel, boot files, GPU userland (/opt/vc) and WiFi firmware,
# and statistics are read through the /dockerhost mounts - so the image's own
# /boot, /lib/modules and /lib/firmware are dead weight. This matters on
# memory-constrained hosts: the Pi Zero W (512 MB) OOM-reboots when pulling a
# multi-GB image.
rm -rf "$MNT"/boot/* \
       "$MNT"/lib/modules/* \
       "$MNT"/lib/firmware/* \
       "$MNT"/var/lib/apt/lists/* \
       "$MNT"/var/cache/apt/* \
       "$MNT"/usr/share/man/* \
       "$MNT"/usr/share/doc/* \
       "$MNT"/usr/share/locale/* \
       "$MNT"/usr/share/i18n/* \
       "$MNT"/usr/lib/locale/locale-archive \
       "$MNT"/usr/src/* \
       "$MNT"/usr/lib/gcc* \
       "$MNT"/usr/libexec/gcc* \
       "$MNT"/usr/lib/python3* \
       "$MNT"/usr/share/python-babel-localedata \
       "$MNT"/usr/lib/udev \
       "$MNT"/usr/lib/raspi-firmware \
       "$MNT"/etc/ssh/ssh_host_*
# keep /usr/bin/python3*: apt-listchanges (run by apt) is a python3 script
rm -f "$MNT"/usr/bin/*gcc* "$MNT"/usr/bin/*g++* "$MNT"/usr/bin/*lto* 2>/dev/null || true
tar -C "$MNT" --numeric-owner --xattrs -c . | docker import --platform "$PLATFORM" - "$IMAGE_NAME"
umount "$MNT"
losetup -d "$LOOP"
LOOP=""
rm -f "$WORK/os.img"

if [ "${SKIP_RUN_CHECK:-0}" != "1" ]; then
    echo "==> Sanity check (needs qemu-user-static/binfmt for armv6 on x86 hosts)"
    docker run --rm --platform "$PLATFORM" "$IMAGE_NAME" /bin/bash -c '
        echo "    arch: $(uname -m)"
        test -x /bin/sh  && test -x /bin/bash && echo "    /bin/sh and /bin/bash present"
        apt-get --version >/dev/null 2>&1 && echo "    apt works"
        # classic one-line format or deb822 (.sources)
        grep -qE "^(deb |Types:)" /etc/apt/sources.list /etc/apt/sources.list.d/* 2>/dev/null && echo "    apt sources configured"
    '
fi

echo "==> Done: $IMAGE_NAME ($PLATFORM)"
