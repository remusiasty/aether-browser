use crate::platform::PlatformError;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

pub const FRAME_SHM_MAGIC: u32 = 0x4147_4B31; // "AGK1"
pub const FRAME_SHM_VERSION: u32 = 2;
pub const FRAME_HEADER_SIZE: usize = 128;
#[allow(dead_code)]
pub const FRAME_MODE_SHM: u32 = 0;
pub const FRAME_MODE_DXGI: u32 = 1;

/// Shared memory header matching the C++ Gecko AetherFrameBridge v2 layout.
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
    pub mode: AtomicU32,
    pub gecko_pid: u32,
    pub slot_dirty_rect: [AtomicU64; 2],
    pub dxgi_generation: AtomicU32,
    pub reserved0: u32,
    pub dxgi_tex_handles: [AtomicU64; 2],
    pub dxgi_fence_handle: AtomicU64,
    pub dxgi_fence_value: AtomicU64,
    pub reserved1: [u64; 2],
}

const _: () = assert!(std::mem::size_of::<SharedFrameHeader>() == FRAME_HEADER_SIZE);

/// Dirty sub-rectangle inside a software-rendered BGRA8 frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirtyRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// Metadata for zero-copy DXGI GPU texture sharing across processes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DxgiFrameMetadata {
    pub seq: u64,
    pub active_slot: usize,
    pub width: u32,
    pub height: u32,
    pub gecko_pid: u32,
    pub generation: u32,
    pub tex_handles: [u64; 2],
    pub fence_handle: u64,
    pub fence_value: u64,
}

/// Frame update produced by `SharedFrameReader::read_update_into`.
#[derive(Debug, Clone)]
pub enum FrameUpdate {
    ShmFull {
        seq: u64,
        width: u32,
        height: u32,
        bgra_pixels: Vec<u8>,
    },
    ShmDirty {
        seq: u64,
        width: u32,
        height: u32,
        dirty: DirtyRect,
        bgra_subrect: Vec<u8>,
    },
    Dxgi(DxgiFrameMetadata),
}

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
    event_name: Option<String>,
    last_seq: u64,
    last_size: (u32, u32),
    cpu_mirror: Vec<u8>,
}

fn derive_event_name(shm_name: &str) -> Option<String> {
    shm_name
        .strip_prefix("Local\\aether-gecko-frame-")
        .map(|rest| format!("Local\\aether-gecko-event-{rest}"))
}

fn unpack_dirty_rect(packed: u64, max_w: u32, max_h: u32) -> Option<DirtyRect> {
    if packed == 0 {
        return None;
    }
    let x = (packed & 0xFFFF) as u32;
    let y = ((packed >> 16) & 0xFFFF) as u32;
    let w = ((packed >> 32) & 0xFFFF) as u32;
    let h = ((packed >> 48) & 0xFFFF) as u32;
    if w == 0 || h == 0 || x.saturating_add(w) > max_w || y.saturating_add(h) > max_h {
        return None;
    }
    Some(DirtyRect { x, y, w, h })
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
            event_name: derive_event_name(name),
            last_seq: 0,
            last_size: (0, 0),
            cpu_mirror: Vec::new(),
        })
    }

    pub fn event_name(&self) -> Option<&str> {
        self.event_name.as_deref()
    }

    #[allow(dead_code)]
    pub fn current_seq(&self) -> u64 {
        self.mapping.header().seq.load(Ordering::Acquire)
    }

    /// Reads either DXGI metadata, a dirty SHM sub-rectangle, or a full SHM frame into `scratch`.
    pub fn read_update_into(&mut self, scratch: &mut Vec<u8>) -> Option<FrameUpdate> {
        let header = self.mapping.header();
        let seq_before = header.seq.load(Ordering::Acquire);
        if seq_before == 0 || seq_before == self.last_seq {
            return None;
        }

        let slot = (header.active_slot.load(Ordering::Acquire) & 1) as usize;
        let mode = header.mode.load(Ordering::Acquire);
        let width = header.slot_width[slot].load(Ordering::Acquire);
        let height = header.slot_height[slot].load(Ordering::Acquire);
        if width == 0 || height == 0 {
            return None;
        }

        if mode == FRAME_MODE_DXGI {
            let gecko_pid = header.gecko_pid;
            let generation = header.dxgi_generation.load(Ordering::Acquire);
            let tex_handles = [
                header.dxgi_tex_handles[0].load(Ordering::Acquire),
                header.dxgi_tex_handles[1].load(Ordering::Acquire),
            ];
            let fence_handle = header.dxgi_fence_handle.load(Ordering::Acquire);
            let fence_value = header.dxgi_fence_value.load(Ordering::Acquire);
            let seq_after = header.seq.load(Ordering::Acquire);
            if seq_after != seq_before && (seq_after - seq_before) > 1 {
                return None;
            }
            self.last_seq = seq_before;
            self.last_size = (width, height);
            return Some(FrameUpdate::Dxgi(DxgiFrameMetadata {
                seq: seq_before,
                active_slot: slot,
                width,
                height,
                gecko_pid,
                generation,
                tex_handles,
                fence_handle,
                fence_value,
            }));
        }

        let stride = header.slot_stride[slot].load(Ordering::Acquire);
        if stride < width * 4 {
            return None;
        }
        let needed = (stride as usize).checked_mul(height as usize)?;
        if needed > header.slot_capacity_bytes as usize {
            return None;
        }
        let packed_dirty = header.slot_dirty_rect[slot].load(Ordering::Acquire);
        let src = self.mapping.slot_slice(slot, needed)?;

        let contiguous_seq = self.last_seq != 0
            && seq_before == self.last_seq + 1
            && self.last_size == (width, height);
        let dirty_opt = if contiguous_seq {
            unpack_dirty_rect(packed_dirty, width, height)
                .filter(|d| (d.w as u64) * (d.h as u64) * 4 < (width as u64) * (height as u64) * 3)
        } else {
            None
        };

        scratch.clear();
        let is_dirty = if let Some(d) = dirty_opt {
            let sub_bytes = (d.w as usize).checked_mul(4)?.checked_mul(d.h as usize)?;
            scratch.reserve(sub_bytes);
            if d.x == 0 && d.w == width && stride == width * 4 {
                let start = (d.y as usize) * (stride as usize);
                scratch.extend_from_slice(&src[start..start + sub_bytes]);
            } else {
                let row_bytes = (d.w as usize) * 4;
                let x_off = (d.x as usize) * 4;
                for y in d.y..(d.y + d.h) {
                    let row_start = (y as usize) * (stride as usize) + x_off;
                    scratch.extend_from_slice(&src[row_start..row_start + row_bytes]);
                }
            }
            Some(d)
        } else {
            let expected_tight = (width as usize)
                .checked_mul(4)?
                .checked_mul(height as usize)?;
            scratch.reserve(expected_tight);
            if stride == width * 4 {
                scratch.extend_from_slice(&src[..expected_tight]);
            } else {
                let row_bytes = (width as usize) * 4;
                for y in 0..height as usize {
                    let start = y * (stride as usize);
                    scratch.extend_from_slice(&src[start..start + row_bytes]);
                }
            }
            None
        };

        // Verify the writer didn't wrap while we copied the slot.
        let seq_after = header.seq.load(Ordering::Acquire);
        if seq_after != seq_before && (seq_after - seq_before) > 1 {
            return None;
        }

        self.last_seq = seq_before;
        self.last_size = (width, height);
        if let Some(dirty) = is_dirty {
            Some(FrameUpdate::ShmDirty {
                seq: seq_before,
                width,
                height,
                dirty,
                bgra_subrect: std::mem::take(scratch),
            })
        } else {
            Some(FrameUpdate::ShmFull {
                seq: seq_before,
                width,
                height,
                bgra_pixels: std::mem::take(scratch),
            })
        }
    }

    /// Read the latest full BGRA8 frame if `seq` advanced since the previous read.
    pub fn read_if_updated(&mut self) -> Option<FrameSnapshot> {
        let mut scratch = Vec::new();
        match self.read_update_into(&mut scratch)? {
            FrameUpdate::ShmFull {
                seq,
                width,
                height,
                bgra_pixels,
            } => {
                self.cpu_mirror = bgra_pixels.clone();
                Some(FrameSnapshot {
                    seq,
                    width,
                    height,
                    bgra_pixels,
                })
            }
            FrameUpdate::ShmDirty {
                seq,
                width,
                height,
                dirty,
                bgra_subrect,
            } => {
                let tight = (width as usize) * (height as usize) * 4;
                if self.cpu_mirror.len() != tight {
                    return None;
                }
                let full_stride = (width as usize) * 4;
                let row_bytes = (dirty.w as usize) * 4;
                let x_off = (dirty.x as usize) * 4;
                for row in 0..dirty.h as usize {
                    let dst_off = ((dirty.y as usize) + row) * full_stride + x_off;
                    let src_off = row * row_bytes;
                    self.cpu_mirror[dst_off..dst_off + row_bytes]
                        .copy_from_slice(&bgra_subrect[src_off..src_off + row_bytes]);
                }
                Some(FrameSnapshot {
                    seq,
                    width,
                    height,
                    bgra_pixels: self.cpu_mirror.clone(),
                })
            }
            FrameUpdate::Dxgi(_) => None,
        }
    }
}

/// Cross-platform waitable handle for Gecko's frame notification event.
pub struct FrameEventWaiter {
    #[cfg(target_os = "windows")]
    handle: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(target_os = "windows")]
unsafe impl Send for FrameEventWaiter {}

impl FrameEventWaiter {
    #[cfg(target_os = "windows")]
    pub fn open(name: &str) -> Option<Self> {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::System::Threading::{OpenEventW, SYNCHRONIZATION_SYNCHRONIZE};

        let wide: Vec<u16> = OsStr::new(name).encode_wide().chain(Some(0)).collect();
        // SAFETY: `wide` is null-terminated; returned handle is checked below.
        let handle = unsafe { OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, 0, wide.as_ptr()) };
        if handle.is_null() {
            None
        } else {
            Some(Self { handle })
        }
    }

    #[cfg(not(target_os = "windows"))]
    pub fn open(_name: &str) -> Option<Self> {
        None
    }

    /// Waits up to `timeout_ms` for Gecko to signal a newly published frame.
    #[cfg(target_os = "windows")]
    pub fn wait(&self, timeout_ms: u32) -> bool {
        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::WaitForSingleObject;

        // SAFETY: `self.handle` is a valid synchronization event handle.
        unsafe { WaitForSingleObject(self.handle, timeout_ms) == WAIT_OBJECT_0 }
    }

    #[cfg(not(target_os = "windows"))]
    pub fn wait(&self, timeout_ms: u32) -> bool {
        std::thread::sleep(std::time::Duration::from_millis(u64::from(timeout_ms)));
        false
    }
}

#[cfg(target_os = "windows")]
impl Drop for FrameEventWaiter {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        if !self.handle.is_null() {
            // SAFETY: Valid handle opened by `OpenEventW`.
            unsafe {
                CloseHandle(self.handle);
            }
        }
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

#[cfg(unix)]
struct PlatformShmMapping {
    _file: std::fs::File,
    bytes_len: usize,
    ptr: *const u8,
}

#[cfg(unix)]
unsafe impl Send for PlatformShmMapping {}

#[cfg(unix)]
impl PlatformShmMapping {
    fn open(name: &str, total_bytes: usize) -> Result<Self, PlatformError> {
        use std::os::fd::AsRawFd;

        if total_bytes < FRAME_HEADER_SIZE {
            return Err(PlatformError::SharedMemory(format!(
                "SHM mapping '{name}' too small ({total_bytes} < {FRAME_HEADER_SIZE})"
            )));
        }
        let path = std::path::Path::new(name);
        let file = std::fs::File::open(path).map_err(|e| {
            PlatformError::SharedMemory(format!("Failed opening POSIX SHM '{name}': {e}"))
        })?;
        let file_len = file
            .metadata()
            .map_err(|e| {
                PlatformError::SharedMemory(format!("Failed stating POSIX SHM '{name}': {e}"))
            })?
            .len();
        if file_len < total_bytes as u64 {
            return Err(PlatformError::SharedMemory(format!(
                "POSIX SHM '{name}' smaller than expected ({file_len} < {total_bytes})"
            )));
        }
        // SAFETY: `file` is an open file descriptor with length >= `total_bytes`; read-only shared
        // mapping is unmapped cleanly in `Drop`.
        let mapped = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                total_bytes,
                libc::PROT_READ,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        if mapped == libc::MAP_FAILED || mapped.is_null() {
            return Err(PlatformError::SharedMemory(format!(
                "mmap failed for '{name}': {}",
                std::io::Error::last_os_error()
            )));
        }
        Ok(Self {
            _file: file,
            bytes_len: total_bytes,
            ptr: mapped.cast::<u8>(),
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
        if end > self.bytes_len {
            return None;
        }
        // SAFETY: `[offset..end]` is bounds-checked against `self.bytes_len`.
        Some(unsafe { std::slice::from_raw_parts(self.ptr.add(offset), needed) })
    }
}

#[cfg(unix)]
impl Drop for PlatformShmMapping {
    fn drop(&mut self) {
        if !self.ptr.is_null() && self.bytes_len > 0 {
            // SAFETY: `self.ptr` and `self.bytes_len` came from a valid `libc::mmap` call.
            unsafe {
                libc::munmap(self.ptr.cast_mut().cast(), self.bytes_len);
            }
        }
    }
}

#[cfg(not(any(target_os = "windows", unix)))]
struct PlatformShmMapping {
    ptr: *const u8,
}

#[cfg(not(any(target_os = "windows", unix)))]
unsafe impl Send for PlatformShmMapping {}

#[cfg(not(any(target_os = "windows", unix)))]
impl PlatformShmMapping {
    fn open(name: &str, _total_bytes: usize) -> Result<Self, PlatformError> {
        Err(PlatformError::SharedMemory(format!(
            "Shared memory mapping is not supported on this platform ('{name}')"
        )))
    }

    fn header(&self) -> &SharedFrameHeader {
        // SAFETY: Unreachable unless `open` succeeds.
        unsafe { &*self.ptr.cast::<SharedFrameHeader>() }
    }

    fn slot_slice(&self, _slot: usize, _needed: usize) -> Option<&[u8]> {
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

    #[cfg(target_os = "windows")]
    #[test]
    fn shared_frame_reader_reads_dirty_subrect_and_dxgi_metadata() -> Result<(), PlatformError> {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
            PAGE_READWRITE, UnmapViewOfFile,
        };

        let slot_capacity = 256usize;
        let total_bytes = FRAME_HEADER_SIZE + slot_capacity * 2;
        let name = format!("Local\\aether-gecko-shm-dirty-test-{}", std::process::id());
        let wide: Vec<u16> = OsStr::new(&name).encode_wide().chain(Some(0)).collect();

        // SAFETY: Local test mapping.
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
        assert!(!handle.is_null());
        // SAFETY: Valid handle.
        let view = unsafe { MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, total_bytes) };
        assert!(!view.Value.is_null());

        let base = view.Value.cast::<u8>();
        // SAFETY: Header fits in mapping.
        let header = unsafe { &mut *base.cast::<SharedFrameHeader>() };
        header.magic = FRAME_SHM_MAGIC;
        header.version = FRAME_SHM_VERSION;
        header.slot_capacity_bytes = slot_capacity as u32;
        header.gecko_pid = 4242;

        // Frame 1: 4x4 full frame in slot 0.
        header.slot_width[0].store(4, Ordering::Release);
        header.slot_height[0].store(4, Ordering::Release);
        header.slot_stride[0].store(16, Ordering::Release);
        header.active_slot.store(0, Ordering::Release);
        header.seq.store(1, Ordering::Release);

        let mut reader = SharedFrameReader::open(&name, total_bytes)?;
        let mut scratch = Vec::new();
        assert!(matches!(
            reader.read_update_into(&mut scratch),
            Some(FrameUpdate::ShmFull {
                seq: 1,
                width: 4,
                height: 4,
                ..
            })
        ));

        // Frame 2: dirty 2x1 subrect at (1, 2) in slot 1.
        let slot1 = FRAME_HEADER_SIZE + slot_capacity;
        let dirty_bytes: [u8; 8] = [11, 22, 33, 255, 44, 55, 66, 255];
        // SAFETY: (x=1, y=2) inside 4x4x4 = 64 bytes <= 256.
        unsafe {
            std::ptr::copy_nonoverlapping(dirty_bytes.as_ptr(), base.add(slot1 + 2 * 16 + 4), 8);
        }
        let packed_dirty = 1u64 | (2u64 << 16) | (2u64 << 32) | (1u64 << 48);
        header.slot_width[1].store(4, Ordering::Release);
        header.slot_height[1].store(4, Ordering::Release);
        header.slot_stride[1].store(16, Ordering::Release);
        header.slot_dirty_rect[1].store(packed_dirty, Ordering::Release);
        header.active_slot.store(1, Ordering::Release);
        header.seq.store(2, Ordering::Release);

        match reader.read_update_into(&mut scratch) {
            Some(FrameUpdate::ShmDirty {
                seq: 2,
                dirty,
                bgra_subrect,
                ..
            }) => {
                assert_eq!(
                    dirty,
                    DirtyRect {
                        x: 1,
                        y: 2,
                        w: 2,
                        h: 1
                    }
                );
                assert_eq!(bgra_subrect, dirty_bytes);
            }
            other => panic!("expected ShmDirty, got {other:?}"),
        }

        // Frame 3: DXGI mode metadata update.
        header.dxgi_tex_handles[0].store(0x1111, Ordering::Release);
        header.dxgi_tex_handles[1].store(0x2222, Ordering::Release);
        header.dxgi_fence_handle.store(0x3333, Ordering::Release);
        header.dxgi_fence_value.store(77, Ordering::Release);
        header.dxgi_generation.store(5, Ordering::Release);
        header.mode.store(FRAME_MODE_DXGI, Ordering::Release);
        header.active_slot.store(0, Ordering::Release);
        header.seq.store(3, Ordering::Release);

        match reader.read_update_into(&mut scratch) {
            Some(FrameUpdate::Dxgi(meta)) => {
                assert_eq!(meta.seq, 3);
                assert_eq!(meta.gecko_pid, 4242);
                assert_eq!(meta.generation, 5);
                assert_eq!(meta.tex_handles, [0x1111, 0x2222]);
                assert_eq!(meta.fence_handle, 0x3333);
                assert_eq!(meta.fence_value, 77);
            }
            other => panic!("expected Dxgi, got {other:?}"),
        }

        // SAFETY: Test cleanup.
        unsafe {
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: view.Value });
            CloseHandle(handle);
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn unix_mmap_shared_frame_reader_roundtrips() -> Result<(), PlatformError> {
        use std::io::Write;
        let path =
            std::env::temp_dir().join(format!("aether-shm-unix-test-{}.bin", std::process::id()));
        let slot_capacity = 64usize;
        let total_bytes = FRAME_HEADER_SIZE + slot_capacity * 2;
        let mut buf = vec![0u8; total_bytes];
        // SAFETY: Test buffer is aligned/sized >= FRAME_HEADER_SIZE and exclusively owned here.
        unsafe {
            let hdr = &mut *buf.as_mut_ptr().cast::<SharedFrameHeader>();
            hdr.magic = FRAME_SHM_MAGIC;
            hdr.version = FRAME_SHM_VERSION;
            hdr.slot_capacity_bytes = slot_capacity as u32;
            hdr.gecko_pid = std::process::id();
            hdr.slot_width[0].store(4, Ordering::Release);
            hdr.slot_height[0].store(4, Ordering::Release);
            hdr.slot_stride[0].store(16, Ordering::Release);
            hdr.active_slot.store(0, Ordering::Release);
            hdr.seq.store(1, Ordering::Release);
        }
        {
            let mut f = std::fs::File::create(&path)?;
            f.write_all(&buf)?;
            f.sync_all()?;
        }

        let name = path.to_string_lossy().into_owned();
        let mut reader = SharedFrameReader::open(&name, total_bytes)?;
        let mut scratch = Vec::new();
        let upd = reader.read_update_into(&mut scratch);
        let _ = std::fs::remove_file(&path);
        assert!(matches!(
            upd,
            Some(FrameUpdate::ShmFull {
                seq: 1,
                width: 4,
                height: 4,
                ..
            })
        ));
        Ok(())
    }
}
