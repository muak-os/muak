# btrfs

No std, sans-io, allocation-free Btrfs filesystem-format core with std and Linux runtime features.

## Features

- `default`: `std`, `linux`
- `std`: `std::fs::File` formatting wrapper and block device helpers; the format core stays no-std and allocation-free
- `linux`: Linux runtime management modules (subvolumes, quotas, scrubbing); implies `std`

The `format` module and the crate-root `format_with`, `FormatConfig` and `WriteAt` API are always available. They build a complete Btrfs filesystem on a caller-provided target without heap allocation or `unsafe`. The Linux runtime modules still use `unsafe` for ioctl calls.

With default features disabled, the crate exposes the error types and the no-std format core.

## License

Dual-licensed under MIT OR Apache-2.0. See LICENSE-MIT and LICENSE-APACHE.
