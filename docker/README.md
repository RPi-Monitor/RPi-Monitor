# Running RPi-Monitor in Docker

This directory contains a multi-arch Docker image for RPi-Monitor - a single
unified manifest list covering `linux/amd64`, `linux/arm64`, `linux/arm/v7`
(armhf: Raspberry Pi 2/3/4/5 in 32-bit mode) and **`linux/arm/v6` (Raspberry Pi
Zero W)** - so `docker pull <image>:<tag>` automatically resolves the right
variant on any host, plus an example `docker-compose.yml`.

Base images are routed per platform inside the Dockerfile
(`FROM base-${TARGETARCH}${TARGETVARIANT}`):

- `amd64` / `arm64` / `arm/v7`: official `debian:bookworm-slim`;
- `arm/v6`: a Raspberry Pi OS Lite **armhf** base (ARMv6-compiled, so it runs
  on the Pi Zero W where Debian armhf would SIGILL), built reproducibly by
  [`tools/build-armv6-base.sh`](../tools/build-armv6-base.sh) from the pinned,
  SHA256-verified official Raspberry Pi OS image and published to
  `ghcr.io/<owner>/rpi-os-armv6-base` (a `docker-container` buildx driver
  cannot use the host daemon's local images, so CI pushes the base first).

Pre-built images are published to `ghcr.io/rpi-monitor/rpi-monitor` (see
`.github/workflows/docker.yml`):

```sh
docker pull ghcr.io/rpi-monitor/rpi-monitor:latest
```

## Usage on a Raspberry Pi

RPi-Monitor reports **host** statistics, so the host's `/proc`, `/sys`, `/etc`
and `/usr/lib` must be bind-mounted read-only under `/dockerhost` (the image's
statistic templates are patched at build time to read from there), and the
VideoCore userland (`/opt/vc`), `/boot` and the GPU device(s) must be exposed:

```sh
cp docker/.env.example docker/.env && $EDITOR docker/.env
docker compose -f docker/docker-compose.yml up -d
# web UI: https://<pi-ip>:8443/rpimonitor/  (basic auth, credentials from docker/.env)
```

The image runs nginx on container port **443** (HTTP 80 redirects to HTTPS)
proxying `/rpimonitor/` to `rpimonitord` on localhost:8888, with a self-signed
certificate - the same setup as `tools/reverseproxy` and
`docs/user_manual/34_autentication.md`.

Without the Pi mounts the daemon still starts (useful on non-Pi hosts or in
CI), but most hardware statistics will be empty.

### Raspberry Pi Zero W

The `linux/arm/v6` variant is selected automatically by the manifest list:

```sh
docker pull ghcr.io/rpi-monitor/rpi-monitor:latest   # resolves to arm/v6 on a Pi Zero W
docker compose -f docker/docker-compose.yml up -d
# web UI: https://<pi-zero-ip>:8443/rpimonitor/
```

Same required mounts as above (`/proc`, `/sys`, `/etc`, `/usr/lib` under
`/dockerhost`, `/opt/vc`, `/boot`, `/dev/vchiq`), plus the persistent
`rpimonitor-data` volume for `/var/lib/rpimonitor` (RRD databases).

## Authentication

RPi-Monitor itself has no authentication, so the image fronts it with nginx.
In increasing order of strength, prefer:

1. **SSO / OIDC forward-auth** - put an [oauth2-proxy](https://oauth2-proxy.github.io/oauth2-proxy/)
   (or your own auth proxy) in front of this container instead of exposing it
   directly;
2. **mTLS** - nginx `ssl_client_certificate` with client certificates issued
   by your own CA;
3. **LAN/VPN only** - don't publish the port at all;
4. **Basic auth** (what the image configures by default) - credentials come
   from a `.env` file, never hardcoded in the compose file:

   ```sh
   cp docker/.env.example docker/.env   # then edit docker/.env (.env is gitignored)
   docker compose -f docker/docker-compose.yml up -d
   ```

   The entrypoint writes `/etc/nginx/.htpasswd` from `RPI_MONITOR_USER` /
   `RPI_MONITOR_PASSWORD` at container start; if they are not set, a random
   password is generated and printed once to the container logs. No default
   credentials are baked into the image.

## Building locally

```sh
# single-arch (host platform; armv6 needs the custom base, see below)
docker build -f docker/Dockerfile -t rpi-monitor:dev .

# full multi-arch manifest, as done by CI (needs the armv6 base available to
# buildx - build it locally first or point BASE_ARMV6 at the published one):
sudo ./tools/build-armv6-base.sh rpi-os-armv6-base:trixie   # local armv6 base
docker buildx build -f docker/Dockerfile \
  --platform linux/amd64,linux/arm64,linux/arm/v7,linux/arm/v6 \
  --build-arg BASE_ARMV6=rpi-os-armv6-base:trixie \
  -t rpi-monitor:dev --push   # or --load for a single platform
```

Or simply use the Makefile targets: `make docker-armv6-base`,
`make docker-build`, `make docker-push` (see the `Makefile`).

Build args:

| Arg                  | Default                                        | Description                                                        |
|----------------------|------------------------------------------------|--------------------------------------------------------------------|
| `BASE_DEBIAN`        | `debian:bookworm-slim`                         | Base for amd64 / arm64 / arm/v7                                     |
| `BASE_ARMV6`         | `ghcr.io/rpi-monitor/rpi-os-armv6-base:trixie` | Base for arm/v6 (Raspberry Pi OS armhf, from `tools/build-armv6-base.sh`) |
| `RPIMONITOR_VERSION` | *(empty = latest)*                             | RPi-Monitor release to package (CI pins the tag version on `v*` tags) |

## CI/CD lifecycle

`.github/workflows/docker.yml` (two jobs):

- **`armv6-base`**: builds the `linux/arm/v6` base from the pinned Raspberry
  Pi OS Lite image (`tools/build-armv6-base.sh`) and pushes it to
  `ghcr.io/<owner>/rpi-os-armv6-base` - required because a `docker-container`
  buildx driver resolves bases from registries, not the host's local images;
- **`docker`**: sets up QEMU/binfmt for arm/v6, arm/v7 and arm64, then builds
  **all four platforms in one `buildx` invocation** into a single manifest
  list pushed to `ghcr.io/<owner>/rpi-monitor`, and verifies it with
  `docker buildx imagetools inspect` (asserts amd64, arm64, arm/v7, arm/v6).

Triggers:

- **pull requests** touching the Docker files: build the host platform only,
  load it locally and smoke-test that `https://localhost:8443/rpimonitor/`
  answers (basic auth) - never pushed;
- **push to `main`** touching the Docker files: build + push `:latest` and
  `:sha-<sha>`;
- **tags `v*`**: build + push the semver tags (`2.13.2`, `2.13`, `2`) +
  `:latest`, packaging exactly that release (`RPIMONITOR_VERSION` build arg).

Publishing uses the built-in `GITHUB_TOKEN` (`packages: write`), so no extra
secrets are needed in this repository.
