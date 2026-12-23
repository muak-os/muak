# byte-access

No std, safe, sans-io, allocation-free checked byte-slice read and write primitives

## API

- `read`: checked reads of scalars, fixed arrays, and borrowed slices from a `&[u8]`
- `write`: checked writes of scalars, byte slices, and fills into a `&mut [u8]`
- `Reader`: sequential cursor over a `&[u8]` that advances only on success
- `Writer`: sequential cursor over a `&mut [u8]` that advances only on success
- `ByteAccessError`: `Truncated`, `TooSmall`, and `Overflow` failures with exact sizes, with a `Result<T>` alias

## Example

```rust
use byte_access::read;

let value = read::u16_be(&[0x12, 0x34], 0).unwrap();
assert_eq!(value, 0x1234);
```

## License

Dual-licensed under MIT OR Apache-2.0. See LICENSE-MIT and LICENSE-APACHE.
