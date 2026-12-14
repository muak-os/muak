# fatfs

No std, safe, sans-io, allocation-free FAT32 filesystem image builder

## Features

- `default`: `alloc`
- `alloc`: reader-based streaming build with `alloc::io::Read`

The crate is allocation-free with default features disabled, exposing `format`, `image_size_for`, `Scratch`, `types` and metadata precomputation. Reader-based streaming through `builder::build` requires `alloc`.

## License

Dual-licensed under MIT OR Apache-2.0. See LICENSE-MIT and LICENSE-APACHE.
