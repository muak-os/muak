//! Linux `efivarfs` variable storage.

use alloc::borrow::ToOwned as _;
use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};
use core::ffi::c_long;
use std::fs::{self, File, OpenOptions};
use std::io::{Error as IoError, ErrorKind, Read as _, Write as _};
use std::path::{Path, PathBuf};

use rustix::fs::{Mode, OFlags, open};
use rustix::ioctl::opcode::{read, write};
use rustix::ioctl::{Getter, Setter, ioctl};
use rustix::mount::{MountFlags, mount};

use super::Linux;
use crate::error::{FirmwareError, Result};
use crate::variable::{Id, Store, Update};

// Size of the Linux `efivarfs` attribute header written before variable data.
const ATTRIBUTES_SIZE: usize = 4;

// Size of the stack buffer used to stream variable payloads.
const READ_BUFFER_SIZE: usize = 4096;

// Size of the stack buffer used to frame variable payloads for writes.
const WRITE_BUFFER_SIZE: usize = 4096;

// Marker file indicating `efivarfs` is mounted and usable.
const SECURE_BOOT_MARKER: &str = "SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c";

// Linux `efivarfs` filesystem type name.
const EFIVARFS_TYPE: &str = "efivarfs";

// `FS_IOC_GETFLAGS` opcode for Linux inode flags.
const FS_IOC_GETFLAGS: u32 = read::<c_long>(b'f', 1);

// `FS_IOC_SETFLAGS` opcode for Linux inode flags.
const FS_IOC_SETFLAGS: u32 = write::<c_long>(b'f', 2);

// Linux immutable inode flag.
const FS_IMMUTABLE_FL: c_long = 0x0000_0010;

impl Store for Linux {
    type Error = FirmwareError;

    fn exists(&self, id: &Id) -> bool {
        path(self, id).exists()
    }

    fn is_available(&self) -> bool {
        self.efivarfs_path.exists()
    }

    fn is_boot(&self) -> bool {
        self.efi_firmware_path.exists()
    }

    fn prepare(&self) -> Result<bool> {
        mount_efivarfs(self)
    }

    fn read<V: FnMut(&[u8]) -> bool>(&self, id: &Id, visit: &mut V) -> Result<bool> {
        let Some(mut file) = open_payload(self, id)? else {
            return Ok(false);
        };
        let mut buffer = [0_u8; READ_BUFFER_SIZE];
        stream(&mut file, &mut buffer, visit)?;

        Ok(true)
    }

    fn write(&self, update: Update<'_>) -> Result<()> {
        let file_path = path(self, update.id());

        if file_path.exists() {
            unset_immutable(&file_path)?;
        }

        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(file_path)?;

        write_payload(&mut file, &update)?;
        file.flush()?;

        Ok(())
    }
}

fn stream<V: FnMut(&[u8]) -> bool>(
    file: &mut File,
    buffer: &mut [u8],
    visit: &mut V,
) -> Result<()> {
    loop {
        let Some(chunk) = read_chunk(file, buffer)? else {
            return Ok(());
        };
        if !visit(chunk) {
            return Ok(());
        }
    }
}

fn read_chunk<'b>(file: &mut File, buffer: &'b mut [u8]) -> Result<Option<&'b [u8]>> {
    loop {
        match file.read(buffer) {
            Ok(0) => return Ok(None),
            Ok(read) => return Ok(buffer.get(..read)),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
}

fn open_payload(store: &Linux, id: &Id) -> Result<Option<File>> {
    let mut file = match File::open(path(store, id)) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut attributes = [0_u8; ATTRIBUTES_SIZE];

    match file.read_exact(&mut attributes) {
        Ok(()) => Ok(Some(file)),
        Err(error) if error.kind() == ErrorKind::UnexpectedEof => Ok(None),
        Err(error) => Err(error.into()),
    }
}

// Frames `update` and writes it as the single `efivarfs` write the kernel requires.
fn write_payload(file: &mut File, update: &Update<'_>) -> Result<()> {
    let mut buffer = [0_u8; WRITE_BUFFER_SIZE];

    match buffer.get_mut(..payload_size(update)?) {
        Some(payload) => {
            encode_into(update, payload);
            file.write_all(payload)?;
        }
        None => file.write_all(&encode_update(update)?)?,
    }

    Ok(())
}

fn encode_update(update: &Update<'_>) -> Result<Vec<u8>> {
    let mut payload = vec![0_u8; payload_size(update)?];
    encode_into(update, &mut payload);

    Ok(payload)
}

fn payload_size(update: &Update<'_>) -> Result<usize> {
    ATTRIBUTES_SIZE
        .checked_add(update.data().len())
        .ok_or_else(|| FirmwareError::Variable("efivar payload size overflow".to_owned()))
}

const fn encode_into(update: &Update<'_>, payload: &mut [u8]) {
    let (attributes, data) = payload.split_at_mut(ATTRIBUTES_SIZE);
    attributes.copy_from_slice(&update.attributes().to_le_bytes());
    data.copy_from_slice(update.data());
}

fn path(store: &Linux, id: &Id) -> PathBuf {
    store.efivarfs_path.join(filename(id))
}

fn mount_efivarfs(store: &Linux) -> Result<bool> {
    if !store.efi_firmware_path.exists() {
        return Ok(false);
    }

    if store.efivarfs_path.join(SECURE_BOOT_MARKER).exists() {
        return Ok(true);
    }

    if !store.efivarfs_path.exists() {
        create_efivarfs_dir(&store.efivarfs_path)?;
    }

    mount(
        EFIVARFS_TYPE,
        &store.efivarfs_path,
        EFIVARFS_TYPE,
        MountFlags::NOSUID | MountFlags::NOEXEC | MountFlags::NODEV,
        None,
    )
    .map_err(|e| FirmwareError::Variable(format!("failed to mount efivarfs: {e}")))?;

    Ok(true)
}

fn unset_immutable(path: &Path) -> Result<()> {
    let file = open(path, OFlags::RDONLY, Mode::empty()).map_err(|e| {
        FirmwareError::Variable(format!(
            "failed to open efivarfs file: {}",
            IoError::from(e)
        ))
    })?;

    // SAFETY: The opcode and payload type match Linux `FS_IOC_GETFLAGS`.
    let getter = unsafe { Getter::<FS_IOC_GETFLAGS, c_long>::new() };
    // SAFETY: The descriptor is open and the getter describes the expected ioctl ABI.
    let flags = unsafe { ioctl(&file, getter) }.map_err(|e| {
        FirmwareError::Variable(format!("ioctl GETFLAGS failed: {}", IoError::from(e)))
    })?;

    if flags & FS_IMMUTABLE_FL == 0 {
        return Ok(());
    }

    // SAFETY: The opcode and payload type match Linux `FS_IOC_SETFLAGS`.
    let setter = unsafe { Setter::<FS_IOC_SETFLAGS, c_long>::new(flags & !FS_IMMUTABLE_FL) };
    // SAFETY: The descriptor is open and the setter describes the expected ioctl ABI.
    unsafe { ioctl(&file, setter) }.map_err(|e| {
        FirmwareError::Variable(format!("ioctl SETFLAGS failed: {}", IoError::from(e)))
    })?;

    Ok(())
}

fn create_efivarfs_dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path)
        .map_err(|e| FirmwareError::Variable(format!("failed to create efivarfs mount point: {e}")))
}

fn filename(id: &Id) -> String {
    format!("{}-{}", id.name(), id.vendor_guid())
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;
    use crate::variable::EFI_GLOBAL_GUID;

    struct Context {
        root: tempfile::TempDir,
        store: Linux,
    }

    impl Context {
        fn new(name: &str, efi_boot: bool) -> Result<Self> {
            let root = tempfile::Builder::new()
                .prefix(&format!("firmware-{name}-"))
                .tempdir()?;
            let store = Linux::rooted(root.path());

            efi_boot
                .then(|| fs::create_dir_all(&store.efi_firmware_path))
                .transpose()?;

            Ok(Self { root, store })
        }

        fn path(&self, id: &Id) -> PathBuf {
            path(&self.store, id)
        }
    }

    fn sample() -> Id {
        Id::new("PK", EFI_GLOBAL_GUID)
    }

    fn write_var(efivarfs_path: &Path, id: &Id, payload: &[u8]) -> Result<()> {
        let path = efivarfs_path.join(filename(id));
        let capacity = ATTRIBUTES_SIZE
            .checked_add(payload.len())
            .expect("test variable size overflow");
        let mut data = Vec::with_capacity(capacity);
        data.extend_from_slice(&[7_u8, 0, 0, 0]);
        data.extend_from_slice(payload);
        fs::write(path, data)?;

        Ok(())
    }

    fn read_all(store: &Linux, id: &Id) -> (bool, Vec<u8>) {
        let mut payload = Vec::new();
        let present = store
            .read(id, &mut |chunk| {
                payload.extend_from_slice(chunk);
                true
            })
            .expect("read variable");

        (present, payload)
    }

    #[test]
    fn prepare_returns_false_when_not_efi_boot() {
        // ARRANGE
        let context = Context::new("not-efi", false).expect("test context");

        // ACT
        let prepared = context.store.prepare().expect("prepare");

        // ASSERT
        assert!(!prepared, "non-EFI systems must not mount efivarfs");
    }

    #[test]
    fn availability_and_existence_follow_test_paths() {
        // ARRANGE
        let context = Context::new("exists", true).expect("test context");

        // ACT
        let unavailable = context.store.is_available();
        fs::create_dir_all(&context.store.efivarfs_path).expect("create efivarfs dir");
        let available = context.store.is_available();
        let missing = context.store.exists(&sample());
        write_var(&context.store.efivarfs_path, &sample(), &[1]).expect("write variable");
        let present = context.store.exists(&sample());

        // ASSERT
        assert!(!unavailable, "efivarfs must not exist before creation");
        assert!(available, "efivarfs must exist after creation");
        assert!(!missing, "variable must be absent before writing");
        assert!(present, "variable must be present after writing");
    }

    #[test]
    fn read_reports_a_missing_file() {
        // ARRANGE
        let context = Context::new("missing-read", true).expect("test context");
        fs::create_dir_all(&context.store.efivarfs_path).expect("create efivarfs dir");

        // ACT
        let (present, payload) = read_all(&context.store, &sample());

        // ASSERT
        assert!(!present, "missing variables must read as absent");
        assert!(payload.is_empty(), "missing variables must yield no chunks");
    }

    #[test]
    fn filename_formats_name_and_vendor_guid() {
        // ARRANGE
        let id = sample();

        // ACT
        let name = filename(&id);

        // ASSERT
        assert_eq!(name, format!("PK-{EFI_GLOBAL_GUID}"));
    }

    #[test]
    fn prepare_returns_true_when_marker_exists() {
        // ARRANGE
        let context = Context::new("prepare-existing", true).expect("test context");
        fs::create_dir_all(&context.store.efivarfs_path).expect("create efivarfs dir");
        fs::write(
            context.store.efivarfs_path.join(SECURE_BOOT_MARKER),
            [0_u8; ATTRIBUTES_SIZE],
        )
        .expect("write marker");

        // ACT
        let prepared = context.store.prepare().expect("prepare");

        // ASSERT
        assert!(prepared, "an existing marker means efivarfs is ready");
    }

    #[test]
    fn create_dir_creates_the_mount_point() {
        // ARRANGE
        let context = Context::new("mount-create", true).expect("test context");

        // ACT
        let result = create_efivarfs_dir(&context.store.efivarfs_path);

        // ASSERT
        assert!(
            context.store.efivarfs_path.exists(),
            "mount point must exist"
        );
        result.expect("create efivarfs dir should succeed");
    }

    #[test]
    fn create_dir_surfaces_errors() {
        // ARRANGE
        let context = Context::new("mount-create-error", true).expect("test context");
        let blocker = context.root.path().join("blocker");
        fs::write(&blocker, b"not-a-directory").expect("write blocker");

        // ACT
        let result = create_efivarfs_dir(&blocker.join("efivars"));

        // ASSERT
        result.expect_err("directory creation should fail");
    }

    #[test]
    fn read_strips_attributes_header() {
        // ARRANGE
        let context = Context::new("read", true).expect("test context");
        fs::create_dir_all(&context.store.efivarfs_path).expect("create efivarfs dir");
        write_var(&context.store.efivarfs_path, &sample(), &[1]).expect("write variable");

        // ACT
        let (present, payload) = read_all(&context.store, &sample());

        // ASSERT
        assert!(present, "the variable exists");
        assert_eq!(payload, vec![1], "the attributes header is stripped");
    }

    #[test]
    fn read_reports_a_short_payload_as_absent() {
        // ARRANGE
        let context = Context::new("short", true).expect("test context");
        fs::create_dir_all(&context.store.efivarfs_path).expect("create efivarfs dir");
        fs::write(context.path(&sample()), [1_u8, 2, 3]).expect("write variable");

        // ACT
        let (present, payload) = read_all(&context.store, &sample());

        // ASSERT
        assert!(!present, "short payloads must read as absent");
        assert!(payload.is_empty(), "short payloads must yield no chunks");
    }

    #[test]
    fn read_stops_streaming_when_the_visitor_returns_false() {
        // ARRANGE
        let context = Context::new("stop-early", true).expect("test context");
        fs::create_dir_all(&context.store.efivarfs_path).expect("create efivarfs dir");
        let payload = vec![7_u8; READ_BUFFER_SIZE * 2];
        write_var(&context.store.efivarfs_path, &sample(), &payload).expect("write variable");
        let mut chunks = 0_usize;

        // ACT
        let present = context
            .store
            .read(&sample(), &mut |_chunk| {
                chunks += 1;
                false
            })
            .expect("read variable");

        // ASSERT
        assert!(present, "an existing variable must read as present");
        assert_eq!(
            chunks, 1,
            "the visitor must stop the stream after one chunk"
        );
    }

    #[test]
    fn read_streams_a_large_payload_in_order() {
        // ARRANGE
        let context = Context::new("large", true).expect("test context");
        fs::create_dir_all(&context.store.efivarfs_path).expect("create efivarfs dir");
        let payload: Vec<u8> = (0_u8..=255)
            .cycle()
            .take(READ_BUFFER_SIZE * 2 + 3)
            .collect();
        write_var(&context.store.efivarfs_path, &sample(), &payload).expect("write variable");

        // ACT
        let (present, streamed) = read_all(&context.store, &sample());

        // ASSERT
        assert!(present, "the variable exists");
        assert_eq!(streamed, payload, "chunks must arrive in order");
    }

    #[test]
    fn encode_update_prefixes_the_attribute_header() {
        // ARRANGE
        let attributes = 7_u32;
        let data = b"signed-payload";
        let update = Update::new(sample(), attributes, data);
        let mut expected = attributes.to_le_bytes().to_vec();
        expected.extend_from_slice(data);

        // ACT
        let encoded = encode_update(&update).expect("encode update");

        // ASSERT
        assert_eq!(encoded, expected, "attributes must precede the payload");
    }

    #[test]
    fn write_stores_attributes_and_data_at_expected_path() {
        // ARRANGE
        let context = Context::new("write", true).expect("test context");
        fs::create_dir_all(&context.store.efivarfs_path).expect("create efivarfs dir");
        let attributes = 7_u32;
        let data = b"signed-payload";
        let mut expected = attributes.to_le_bytes().to_vec();
        expected.extend_from_slice(data);

        // ACT
        context
            .store
            .write(Update::new(sample(), attributes, data))
            .expect("write variable");
        let stored = fs::read(context.path(&sample())).expect("read variable");

        // ASSERT
        assert_eq!(stored, expected, "efivarfs header must precede data");
    }

    #[test]
    fn write_stores_a_payload_that_fills_the_stack_buffer() {
        // ARRANGE
        let context = Context::new("write-fits", true).expect("test context");
        fs::create_dir_all(&context.store.efivarfs_path).expect("create efivarfs dir");
        let attributes = 7_u32;
        let data: Vec<u8> = (0_u8..=255)
            .cycle()
            .take(WRITE_BUFFER_SIZE - ATTRIBUTES_SIZE)
            .collect();
        let mut expected = attributes.to_le_bytes().to_vec();
        expected.extend_from_slice(&data);

        // ACT
        context
            .store
            .write(Update::new(sample(), attributes, &data))
            .expect("write variable");
        let stored = fs::read(context.path(&sample())).expect("read variable");

        // ASSERT
        assert_eq!(
            stored, expected,
            "a payload filling the stack buffer must be written unchanged"
        );
    }

    #[test]
    fn write_stores_an_oversized_payload() {
        // ARRANGE
        let context = Context::new("write-large", true).expect("test context");
        fs::create_dir_all(&context.store.efivarfs_path).expect("create efivarfs dir");
        let attributes = 7_u32;
        let data: Vec<u8> = (0_u8..=255).cycle().take(WRITE_BUFFER_SIZE).collect();
        let mut expected = attributes.to_le_bytes().to_vec();
        expected.extend_from_slice(&data);

        // ACT
        context
            .store
            .write(Update::new(sample(), attributes, &data))
            .expect("write variable");
        let stored = fs::read(context.path(&sample())).expect("read variable");

        // ASSERT
        assert_eq!(
            stored, expected,
            "payloads beyond the stack buffer must be written unchanged"
        );
    }

    #[test]
    fn read_string_reads_and_decodes() {
        // ARRANGE
        let context = Context::new("string", true).expect("test context");
        fs::create_dir_all(&context.store.efivarfs_path).expect("create efivarfs dir");
        let mut payload: Vec<u8> = "Test".encode_utf16().flat_map(u16::to_le_bytes).collect();
        payload.extend_from_slice(&[0, 0]);
        write_var(&context.store.efivarfs_path, &sample(), &payload).expect("write variable");

        // ACT
        let decoded = crate::identity::read_string(&context.store, &sample())
            .expect("read string")
            .expect("missing variable");

        // ASSERT
        assert_eq!(decoded, "Test");
    }
}
