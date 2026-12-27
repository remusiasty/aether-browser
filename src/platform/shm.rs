use crate::platform::PlatformError;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

pub const FRAME_SHM_MAGIC: u32 = 0x4147_4B31; // "AGK1"
pub const FRAME_SHM_VERSION: u32 = 1;
pub const FRAME_HEADER_SIZE: usize = 64;

/// Shared memory header matching the C++ Gecko HeadlessCompositorWidget layout.
#[repr(C)]
pub struct SharedFrameHeader {
    pub magic: u32,
    pub version: u32,
    pub slot_capacity_bytes: u32,
    pub active_slot: AtomicU32,
    pub seq: AtomicU64,
    pub slot_width: [AtomicU32; 2],
    pub slot_height: [AtomicU32; 2],
    pub slot_stride: [AtomicU32; 2],
    pub reserved: [u32; 4],
}

const _: () = assert!(std::mem::size_of::<SharedFrameHeader>() == FRAME_HEADER_SIZE);

/// Snapshot of a single BGRA8 frame read safely from shared memory.
pub struct FrameSnapshot {
    #[allow(dead_code)]
    pub seq: u64,
    pub width: u32,
    pub height: u32,
    pub bgra_pixels: Vec<u8>,
}

/// Cross-platform shared memory reader for Gecko offscreen frames.
pub struct SharedFrameReader {
    mapping: PlatformShmMapping,
    last_seq: u64,
}

impl SharedFrameReader {
    /// Open an existing named shared memory buffer created by the Gecko engine process,
    /// or attach to the region size specified in bytes.
    pub fn open(name: &str, total_bytes: usize) -> Result<Self, PlatformError> {
        let mapping = PlatformShmMapping::open(name, total_bytes)?;
        let header = mapping.header();
        if header.magic != FRAME_SHM_MAGIC || header.version != FRAME_SHM_VERSION {
            return Err(PlatformError::SharedMemory(format!(
                "Invalid frame SHM header magic={:#x} version={}",
                header.magic, header.version
            )));
        }
        Ok(Self {
            mapping,
            last_seq: 0,
        })
    }

    #[allow(dead_code)]
    pub fn current_seq(&self) -> u64 {
        self.mapping.header().seq.load(Ordering::Acquire)
    }

    /// Read the latest frame if `seq` advanced since the previous read.
    pub fn read_if_updated(&mut self) -> Option<FrameSnapshot> {
        let header = self.mapping.header();
        let seq_before = header.seq.load(Ordering::Acquire);
        if seq_before == 0 || seq_before == self.last_seq {
            return None;
        }

        let slot = (header.active_slot.load(Ordering::Acquire) & 1) as usize;
        let width = header.slot_width[slot].load(Ordering::Acquire);
        let height = header.slot_height[slot].load(Ordering::Acquire);
        let stride = header.slot_stride[slot].load(Ordering::Acquire);

        if width == 0 || height == 0 || stride < width * 4 {
            return None;
        }

        let needed = (stride as usize).checked_mul(height as usize)?;
        if needed > header.slot_capacity_bytes as usize {
            return None;
        }

        let src = self.mapping.slot_slice(slot, needed)?;
        let expected_tight = (width as usize)
            .checked_mul(4)?
            .checked_mul(height as usize)?;
        let mut out = Vec::with_capacity(expected_tight);

        if stride == width * 4 {
            out.extend_from_slice(src);
        } else {
            let row_bytes = (width as usize) * 4;
            for y in 0..height as usize {
                let start = y * (stride as usize);
                out.extend_from_slice(&src[start..start + row_bytes]);
            }
        }

        // Verify the writer didn't wrap while we copied the slot.
        let seq_after = header.seq.load(Ordering::Acquire);
        if seq_after != seq_before && (seq_after - seq_before) > 1 {
            return None;
        }

        self.last_seq = seq_before;
        Some(FrameSnapshot {
            seq: seq_before,
            width,
            height,
            bgra_pixels: out,
        })
    }
}

#[cfg(target_os = "windows")]
struct PlatformShmMapping {
    handle: windows_sys::Win32::Foundation::HANDLE,
    ptr: *const u8,
    len: usize,
}

#[cfg(target_os = "windows")]
unsafe impl Send for PlatformShmMapping {}

#[cfg(target_os = "windows")]
impl PlatformShmMapping {
    fn open(name: &str, total_bytes: usize) -> Result<Self, PlatformError> {
        if total_bytes < FRAME_HEADER_SIZE {
            return Err(PlatformError::SharedMemory(format!(
                "SHM mapping '{name}' too small ({total_bytes} < {FRAME_HEADER_SIZE})"
            )));
        }
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Memory::{FILE_MAP_READ, MapViewOfFile, OpenFileMappingW};

        let wide: Vec<u16> = OsStr::new(name).encode_wide().chain(Some(0)).collect();
        // SAFETY: `wide` is null-terminated; handle validity is checked immediately below.
        let handle = unsafe { OpenFileMappingW(FILE_MAP_READ, 0, wide.as_ptr()) };
        if handle.is_null() {
            return Err(PlatformError::SharedMemory(format!(
                "OpenFileMappingW failed for '{name}': {}",
                std::io::Error::last_os_error()
            )));
        }

        // SAFETY: `handle` is valid and mapped read-only for `total_bytes`.
        let view = unsafe { MapViewOfFile(handle, FILE_MAP_READ, 0, 0, total_bytes) };
        if view.Value.is_null() {
            let err = std::io::Error::last_os_error();
            // SAFETY: closing valid handle on failure path.
            unsafe { CloseHandle(handle) };
            return Err(PlatformError::SharedMemory(format!(
                "MapViewOfFile failed for '{name}': {err}"
            )));
        }

        Ok(Self {
            handle,
            ptr: view.Value.cast::<u8>(),
            len: total_bytes,
        })
    }

    fn header(&self) -> &SharedFrameHeader {
        // SAFETY: Mapping is >= FRAME_HEADER_SIZE bytes and starts with repr(C) SharedFrameHeader.
        unsafe { &*self.ptr.cast::<SharedFrameHeader>() }
    }

    fn slot_slice(&self, slot: usize, needed: usize) -> Option<&[u8]> {
        let header = self.header();
        let cap = header.slot_capacity_bytes as usize;
        let offset = FRAME_HEADER_SIZE.checked_add(slot.checked_mul(cap)?)?;
        let end = offset.checked_add(needed)?;
        if end > self.len {
            return None;
        }
        // SAFETY: `[offset..end]` is within `self.len` of the live mapping.
        Some(unsafe { std::slice::from_raw_parts(self.ptr.add(offset), needed) })
    }
}

#[cfg(target_os = "windows")]
impl Drop for PlatformShmMapping {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Memory::{MEMORY_MAPPED_VIEW_ADDRESS, UnmapViewOfFile};

        // SAFETY: `self.ptr` and `self.handle` were created by MapViewOfFile/OpenFileMappingW.
        unsafe {
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.ptr as *mut _,
            });
            CloseHandle(self.handle);
        }
    }
}

#[cfg(not(target_os = "windows"))]
struct PlatformShmMapping {
    file: std::fs::File,
    bytes_len: usize,
    ptr: *const u8,
}

#[cfg(not(target_os = "windows"))]
unsafe impl Send for PlatformShmMapping {}

#[cfg(not(target_os = "windows"))]
impl PlatformShmMapping {
    fn open(name: &str, total_bytes: usize) -> Result<Self, PlatformError> {
        if total_bytes < FRAME_HEADER_SIZE {
            return Err(PlatformError::SharedMemory(format!(
                "SHM mapping '{name}' too small ({total_bytes} < {FRAME_HEADER_SIZE})"
            )));
        }
        let path = std::path::Path::new(name);
        let file = std::fs::File::open(path)?;
        // Cross-platform non-Windows compile fallback; POSIX mmap added on Unix builds.
        let _ = total_bytes;
        Err(PlatformError::SharedMemory(
            "Unix mmap shared memory reader requires libc::mmap feature on Unix targets".to_owned(),
        ))
    }

    fn header(&self) -> &SharedFrameHeader {
        // SAFETY: Unreachable unless mapping succeeded.
        unsafe { &*self.ptr.cast::<SharedFrameHeader>() }
    }

    fn slot_slice(&self, _slot: usize, _needed: usize) -> Option<&[u8]> {
        let _ = (&self.file, self.bytes_len);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "windows")]
    #[test]
    fn shared_frame_reader_roundtrips_double_buffered_padded_stride() -> Result<(), PlatformError> {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
            PAGE_READWRITE, UnmapViewOfFile,
        };

        let slot_capacity = 64usize;
        let total_bytes = FRAME_HEADER_SIZE + slot_capacity * 2;
        let name = format!("Local\\aether-gecko-shm-test-{}", std::process::id());
        let wide: Vec<u16> = OsStr::new(&name).encode_wide().chain(Some(0)).collect();

        // SAFETY: Test owns this local named mapping until dropped at the end of the function.
        let handle = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                std::ptr::null(),
                PAGE_READWRITE,
                0,
                total_bytes as u32,
                wide.as_ptr(),
            )
        };
        assert!(!handle.is_null(), "CreateFileMappingW failed");

        // SAFETY: Mapping size matches `total_bytes`.
        let view = unsafe { MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, total_bytes) };
        assert!(!view.Value.is_null(), "MapViewOfFile failed");

        let base = view.Value.cast::<u8>();
        // SAFETY: Buffer is zero-initialized by CreateFileMappingW and `FRAME_HEADER_SIZE` fits.
        let header = unsafe { &mut *base.cast::<SharedFrameHeader>() };
        header.magic = FRAME_SHM_MAGIC;
        header.version = FRAME_SHM_VERSION;
        header.slot_capacity_bytes = slot_capacity as u32;

        // Write 2x2 frame into slot 0 with padded stride = 12 (row bytes = 8, padding = 4).
        let slot0_offset = FRAME_HEADER_SIZE;
        let row0: [u8; 8] = [1, 2, 3, 255, 4, 5, 6, 255];
        let row1: [u8; 8] = [7, 8, 9, 255, 10, 11, 12, 255];
        // SAFETY: Offsets fit inside slot 0 (`12 * 2 = 24 <= 64`).
        unsafe {
            std::ptr::copy_nonoverlapping(row0.as_ptr(), base.add(slot0_offset), 8);
            std::ptr::copy_nonoverlapping(row1.as_ptr(), base.add(slot0_offset + 12), 8);
        }
        header.slot_width[0].store(2, Ordering::Release);
        header.slot_height[0].store(2, Ordering::Release);
        header.slot_stride[0].store(12, Ordering::Release);
        header.active_slot.store(0, Ordering::Release);
        header.seq.store(1, Ordering::Release);

        let mut reader = SharedFrameReader::open(&name, total_bytes)?;
        let snap1 = reader
            .read_if_updated()
            .ok_or_else(|| PlatformError::SharedMemory("expected first frame".to_owned()))?;
        assert_eq!(snap1.seq, 1);
        assert_eq!(snap1.width, 2);
        assert_eq!(snap1.height, 2);
        assert_eq!(
            snap1.bgra_pixels,
            [1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255]
        );
        assert!(reader.read_if_updated().is_none());

        // Write slot 1 with tight stride = 8 and flip active_slot -> 1, seq -> 2.
        let slot1_offset = FRAME_HEADER_SIZE + slot_capacity;
        let tight: [u8; 16] = [
            21, 22, 23, 255, 24, 25, 26, 255, 27, 28, 29, 255, 30, 31, 32, 255,
        ];
        // SAFETY: Fits inside slot 1 (`16 <= 64`).
        unsafe {
            std::ptr::copy_nonoverlapping(tight.as_ptr(), base.add(slot1_offset), 16);
        }
        header.slot_width[1].store(2, Ordering::Release);
        header.slot_height[1].store(2, Ordering::Release);
        header.slot_stride[1].store(8, Ordering::Release);
        header.active_slot.store(1, Ordering::Release);
        header.seq.store(2, Ordering::Release);

        let snap2 = reader
            .read_if_updated()
            .ok_or_else(|| PlatformError::SharedMemory("expected second frame".to_owned()))?;
        assert_eq!(snap2.seq, 2);
        assert_eq!(snap2.bgra_pixels, tight);

        // SAFETY: Test cleanup of local mapping handle and view.
        unsafe {
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: view.Value });
            CloseHandle(handle);
        }
        Ok(())
    }
}
