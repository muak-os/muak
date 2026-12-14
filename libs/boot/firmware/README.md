# firmware

No std platform firmware identity, ESRT components, and UEFI variable storage

## Features

- `default`: `linux`
- `alloc`: allocation-backed modules (ESRT, identity, inventory, platform)
- `linux`: Linux platform implementation over sysfs and efivarfs (implies `alloc`)

The `linux` platform uses `alloc` and `std`.

## License

Dual-licensed under MIT OR Apache-2.0. See LICENSE-MIT and LICENSE-APACHE.
