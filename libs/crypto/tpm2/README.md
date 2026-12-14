# tpm2

No std, safe, sans-io, allocation-free TPM2 core for PCR-sealed blobs with an optional /dev/tpmrm0 transport

## Features

- `default`: `linux`
- `linux`: `/dev/tpmrm0` transport (`getrandom`, `rustix`)

The `linux` transport uses `std`.

## License

Dual-licensed under MIT OR Apache-2.0. See LICENSE-MIT and LICENSE-APACHE.
