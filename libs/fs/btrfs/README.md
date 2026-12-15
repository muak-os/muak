# btrfs

No std, sans-io, allocation-free Btrfs filesystem-format core with optional std and Linux runtime features.

## Usage

```rust
use btrfs::{FormatConfig, WriteAt, format_with};

struct Device;

impl WriteAt for Device {
    fn write_at(&mut self, _offset: u64, _data: &[u8]) -> core::io::Result<()> {
        // Write `data` at `offset` on the backing device.
        Ok(())
    }
}

fn format_device(device: &mut Device, device_size: u64) -> btrfs::error::Result<()> {
    let config = FormatConfig {
        label: "data",
        fsid: [0x01; 16],
        chunk_uuid: [0x02; 16],
        dev_uuid: [0x03; 16],
        fs_uuid: [0x04; 16],
        timestamp: 1_700_000_000,
    };

    format_with(device, device_size, &config)
}
```

With the `std` feature, `std::fs::File` implements `WriteAt`.
