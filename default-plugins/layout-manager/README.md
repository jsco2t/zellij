# Layout manager

The layout manager is a native Rust component bundled with Tessera. Check its library
with `cargo build -p layout-manager`. To exercise changes, run `cargo build --bin tessera`,
start a fresh session with `target/debug/tessera`, then open its configured alias or
`zellij:layout-manager`. Its crate depends on the component API; the server supplies
host services and schedules callbacks.
