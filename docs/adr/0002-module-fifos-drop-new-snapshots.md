# Full module FIFOs reject the newly arriving snapshot

Each module receives cycle snapshots through its own bounded FIFO. When a FIFO
is full, the publisher rejects the new snapshot for that module and preserves
already queued snapshots in order. This keeps collection non-blocking and
avoids silently replacing queued work with newer state; missed snapshots are
not reconstructed. Drops are logged with repeated identical messages
summarized.

The Core → `postprocess` Raw-value FIFO follows the same rule: when it is full,
the newly arriving Raw input is rejected, no final snapshot is published for
that cycle, and the drop is logged.
