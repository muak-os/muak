# btrfs

Create and manage Btrfs filesystems

## Features

- `default`: `std`, `linux`
- `std`: standard library filesystem-formatting core
- `linux`: Linux runtime management modules (subvolumes, quotas, scrubbing); implies `std`

With default features disabled, the crate exposes only the error types.

## License

Dual-licensed under MIT OR Apache-2.0. See LICENSE-MIT and LICENSE-APACHE.
