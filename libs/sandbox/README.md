# sandbox

Confinement primitives for untrusted workloads

## Features

- `default`: `linux`, `probe`, `spawn`
- `linux`: Linux confinement primitives (`rustix`)
- `probe`: runtime capability probing (`libc`, implies `linux`)
- `namespaces`: namespace helpers (implies `linux`)
- `mounts`: mount helpers (implies `linux`)
- `rootfs`: root filesystem construction (implies `mounts`)
- `cgroupv2`: cgroup v2 helpers (implies `linux`)
- `overlay`: overlayfs helpers (implies `mounts`)
- `caps`: capability helpers (implies `linux`)
- `seccomp`: seccomp filter helpers (implies `linux`)
- `limits`: resource limit helpers (implies `linux`)
- `spawn`: confined process spawning (`libc`, implies `linux`)
- `mock`: mock implementations

## License

Dual-licensed under MIT OR Apache-2.0. See LICENSE-MIT and LICENSE-APACHE.
