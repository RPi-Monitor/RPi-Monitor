# Compiled-in modules share one daemon process

RPi-Monitor ships its modules compiled into one daemon and runs them in one
process. This avoids a runtime extension ABI and keeps deployment dependencies
small; the accepted trade-off is that modules share the daemon's privilege and
failure boundaries. In v1, the web module therefore does not drop to the legacy
`daemon.user` / `daemon.group` identity and must strictly constrain file paths.
