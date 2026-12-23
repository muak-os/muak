# netmodel

No std, safe, sans-io network domain vocabulary with an allocation-free core and configuration types behind the alloc feature

## Features

- `default`: `alloc`
- `alloc`: allocation-backed configuration types
- `ipv4`: expose configured IPv4 families through `InterfaceConfig::families` (implies `alloc`)
- `ipv6`: expose configured IPv6 families through `InterfaceConfig::families` (implies `alloc`)
- `serde`: Serde support for configuration types (implies `alloc`)

## License

Dual-licensed under MIT OR Apache-2.0. See LICENSE-MIT and LICENSE-APACHE.
