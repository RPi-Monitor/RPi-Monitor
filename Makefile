TARGETDIR?=/
STARTUPSYS?=sysVinit

all:
	@echo "Makefile usage"
	@echo ""
	@echo " Configuration is done using environment variable"
	@echo ""
	@echo " TARGETDIR defines where to install RPi-Monitor"
	@echo " STARTUPSYS defines the startup system to install. Possible values are:"
	@echo "  - sysVinit"
	@echo "  - upstart"
	@echo "  - systemd"
	@echo ""
	@echo " The current values are:"
	@echo "  TARGETDIR=${TARGETDIR}"
	@echo "  STARTUPSYS=${STARTUPSYS}"
	@echo ""
	@echo " Once environment variable are set, execute: make install"
	@echo ""

DOCS_DIR = docs
.PHONY: man
man:
	@make -C $(DOCS_DIR) man

install: man
	@echo "Installing RPi-Monitor in ${TARGETDIR}"
	@mkdir -p ${TARGETDIR}var/lib/rpimonitor
	@cp -r src/var/lib/rpimonitor/* ${TARGETDIR}var/lib/rpimonitor/
	@mkdir -p ${TARGETDIR}etc/rpimonitor
	@cp -r src/etc/rpimonitor/* ${TARGETDIR}etc/rpimonitor/
	@mkdir -p ${TARGETDIR}etc/cron.d
	@cp -r src/etc/cron.d/* ${TARGETDIR}etc/cron.d/
	@mkdir -p ${TARGETDIR}etc/snmp
	@cp -r src/etc/snmp/* ${TARGETDIR}etc/snmp/
	@mkdir -p ${TARGETDIR}usr/bin
	@cp -r src/usr/bin/* ${TARGETDIR}usr/bin/
	@mkdir -p ${TARGETDIR}usr/share/rpimonitor
	@cp -r src/usr/share/rpimonitor/* ${TARGETDIR}usr/share/rpimonitor/
	@echo "Startup system is ${STARTUPSYS}"
	@mkdir -p ${TARGETDIR}usr/share/man/man1
	@cp -r docs/build/man/rpimonitor.1 ${TARGETDIR}usr/share/man/man1/
	@mkdir -p ${TARGETDIR}usr/share/man/man5
	@cp -r docs/build/man/rpimonitor-*.conf.5 ${TARGETDIR}usr/share/man/man5/
	
ifeq (${STARTUPSYS},sysVinit)
	@mkdir -p ${TARGETDIR}etc/init.d
	@cp -r src/etc/init.d/* ${TARGETDIR}etc/init.d/
endif
ifeq (${STARTUPSYS},upstart)
	@mkdir -p ${TARGETDIR}etc/init
	@cp -r src/etc/init/* ${TARGETDIR}etc/init/
endif
ifeq (${STARTUPSYS},systemd)
	@mkdir -p ${TARGETDIR}usr/lib/systemd/system
	@cp -r src/usr/lib/systemd/system/* ${TARGETDIR}usr/lib/systemd/system/
endif
	@echo "Installation completed"

clean:
	@echo

.PHONY: test test-coverage
test:
	@./tests/run.sh

test-coverage:
	@./tests/run.sh --coverage

################################################################################
# Docker (multi-arch image in docker/Dockerfile)
################################################################################
# Image repository is derived from the origin remote's GitHub owner when
# possible, e.g. ghcr.io/<owner>/rpi-monitor
GITHUB_OWNER := $(shell git remote get-url origin 2>/dev/null | sed -n 's|.*github\.com[:/]\([^/]*\)/.*|\1|p' | tr 'A-Z' 'a-z')
IMAGE        ?= ghcr.io/$(if $(GITHUB_OWNER),$(GITHUB_OWNER),rpi-monitor)/rpi-monitor
ARMV6_BASE   ?= ghcr.io/$(if $(GITHUB_OWNER),$(GITHUB_OWNER),rpi-monitor)/rpi-os-armv6-base:trixie
PLATFORMS    ?= linux/amd64,linux/arm64,linux/arm/v7,linux/arm/v6
TAG          ?= latest

.PHONY: docker-armv6-base docker-build docker-push docker-test
docker-armv6-base:
	sudo ./tools/build-armv6-base.sh $(ARMV6_BASE)

docker-build:
	docker buildx build -f docker/Dockerfile --platform $(PLATFORMS) \
		--build-arg BASE_ARMV6=$(ARMV6_BASE) \
		-t $(IMAGE):$(TAG) --load .

docker-push:
	docker buildx build -f docker/Dockerfile --platform $(PLATFORMS) \
		--build-arg BASE_ARMV6=$(ARMV6_BASE) \
		-t $(IMAGE):$(TAG) --push .
	docker buildx imagetools inspect $(IMAGE):$(TAG)

docker-test:
	docker buildx build -f docker/Dockerfile --platform linux/amd64 -t rpi-monitor:dev --load .
	docker run -d --name rpi-monitor-test -p 8443:443 \
		-e RPI_MONITOR_USER=admin -e RPI_MONITOR_PASSWORD=test rpi-monitor:dev
	@for i in $$(seq 1 30); do \
		curl -kfsS -u admin:test https://localhost:8443/rpimonitor/ >/dev/null 2>&1 && \
			echo "web UI up" && break; \
		sleep 2; \
	done
	docker rm -f rpi-monitor-test

