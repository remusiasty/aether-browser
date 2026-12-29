use crate::platform::shm::DxgiFrameMetadata;
use rust_glass::paint::ImageId;
use rust_glass::prelude::Context;
use rust_glass::wgpu;
use std::collections::HashMap;
use windows::Win32::Foundation::{CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE};
use windows::Win32::Graphics::Direct3D12::{ID3D12Fence, ID3D12Resource};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcess, PROCESS_DUP_HANDLE};

struct DxgiSessionState {
    generation: u32,
    width: u32,
    height: u32,
    slots: [Option<wgpu::Texture>; 2],
    fence: Option<ID3D12Fence>,
    source_fence_handle: u64,
}

/// Zero-copy Windows DXGI shared texture + D3D12 fence importer for `wgpu` DX12.
#[derive(Default)]
pub struct DxgiFrameImporter {
    sessions: HashMap<String, DxgiSessionState>,
    child_process: Option<(u32, HANDLE)>,
}

// SAFETY: Windows process HANDLEs stored in `child_process` are safe to drop on the owning UI thread
// or send across threads when moving app state prior to event loop start.
unsafe impl Send for DxgiFrameImporter {}

impl Drop for DxgiFrameImporter {
    fn drop(&mut self) {
        self.clear();
        if let Some((_, handle)) = self.child_process.take() {
            // SAFETY: Valid process handle opened via `OpenProcess`.
            unsafe {
                let _ = CloseHandle(handle);
            }
        }
    }
}

impl DxgiFrameImporter {
    pub fn clear(&mut self) {
        self.sessions.clear();
    }

    pub fn remove_session(&mut self, session_id: &str) {
        self.sessions.remove(session_id);
    }

    fn ensure_child_process_handle(&mut self, pid: u32) -> Option<HANDLE> {
        if pid == 0 {
            return None;
        }
        if let Some((cached_pid, h)) = self.child_process {
            if cached_pid == pid && !h.is_invalid() {
                return Some(h);
            }
            if !h.is_invalid() {
                // SAFETY: Closing stale process handle before opening the new PID.
                unsafe {
                    let _ = CloseHandle(h);
                }
            }
            self.child_process = None;
        }
        // SAFETY: `pid` is the live Gecko process ID from the SHM header.
        let handle = unsafe { OpenProcess(PROCESS_DUP_HANDLE, false, pid) }.ok()?;
        if handle.is_invalid() {
            return None;
        }
        self.child_process = Some((pid, handle));
        Some(handle)
    }

    fn duplicate_from_child(&mut self, pid: u32, raw_handle: u64) -> Option<HANDLE> {
        if raw_handle == 0 {
            return None;
        }
        let child_proc = self.ensure_child_process_handle(pid)?;
        let mut local_handle = HANDLE::default();
        // SAFETY: `child_proc` has `PROCESS_DUP_HANDLE`; `raw_handle` is a kernel NT handle
        // created by Gecko's `CreateSharedHandle`.
        unsafe {
            DuplicateHandle(
                child_proc,
                HANDLE(raw_handle as usize as *mut _),
                GetCurrentProcess(),
                &mut local_handle,
                0,
                false,
                DUPLICATE_SAME_ACCESS,
            )
        }
        .ok()?;
        if local_handle.is_invalid() {
            return None;
        }
        Some(local_handle)
    }

    /// Imports Gecko's shared DXGI textures on demand, waits on the shared D3D12 fence on the GPU
    /// command queue, and schedules a zero-CPU-copy GPU texture blit into `image_id`.
    pub fn import_and_schedule(
        &mut self,
        ctx: &mut Context,
        session_id: &str,
        image_id: ImageId,
        meta: &DxgiFrameMetadata,
    ) -> bool {
        if meta.width == 0
            || meta.height == 0
            || meta.tex_handles[0] == 0
            || meta.tex_handles[1] == 0
            || meta.fence_handle == 0
        {
            return false;
        }
        if ctx.gpu_backend() != Some(wgpu::Backend::Dx12) {
            return false;
        }
        let Some(device) = ctx.wgpu_device().cloned() else {
            return false;
        };

        let slot_idx = meta.active_slot & 1;
        let needs_tex_reimport = match self.sessions.get(session_id) {
            Some(s) => {
                s.generation != meta.generation
                    || s.width != meta.width
                    || s.height != meta.height
                    || s.slots[slot_idx].is_none()
            }
            None => true,
        };
        let needs_fence_import = match self.sessions.get(session_id) {
            Some(s) => s.fence.is_none() || s.source_fence_handle != meta.fence_handle,
            None => true,
        };

        let mut new_slots: Option<[Option<wgpu::Texture>; 2]> = None;
        let mut new_fence: Option<ID3D12Fence> = None;

        if needs_tex_reimport {
            let mut imported = [None, None];
            for (i, &src_handle) in meta.tex_handles.iter().enumerate() {
                let Some(dup) = self.duplicate_from_child(meta.gecko_pid, src_handle) else {
                    return false;
                };
                // SAFETY: `device` is active DX12 backend; `dup` is a duplicated NT texture handle.
                let opened = unsafe {
                    device.as_hal::<wgpu::hal::api::Dx12>().and_then(|hal_dev| {
                        let mut res: Option<ID3D12Resource> = None;
                        let hr = hal_dev.raw_device().OpenSharedHandle(dup, &mut res);
                        if hr.is_err() {
                            return None;
                        }
                        let d3d12_res = res?;
                        let size = wgpu::Extent3d {
                            width: meta.width,
                            height: meta.height,
                            depth_or_array_layers: 1,
                        };
                        let hal_tex = wgpu::hal::dx12::Device::texture_from_raw(
                            d3d12_res,
                            wgpu::TextureFormat::Bgra8Unorm,
                            wgpu::TextureDimension::D2,
                            size,
                            1,
                            1,
                        );
                        let desc = wgpu::TextureDescriptor {
                            label: Some("aether-gecko-dxgi-shared"),
                            size,
                            mip_level_count: 1,
                            sample_count: 1,
                            dimension: wgpu::TextureDimension::D2,
                            format: wgpu::TextureFormat::Bgra8Unorm,
                            usage: wgpu::TextureUsages::COPY_SRC,
                            view_formats: &[],
                        };
                        Some(device.create_texture_from_hal::<wgpu::hal::api::Dx12>(
                            hal_tex,
                            &desc,
                            wgpu::TextureUses::COPY_SRC,
                        ))
                    })
                };
                // SAFETY: D3D12 `OpenSharedHandle` holds its own reference on success; close our dup handle.
                unsafe {
                    let _ = CloseHandle(dup);
                }
                let Some(tex) = opened else {
                    return false;
                };
                imported[i] = Some(tex);
            }
            new_slots = Some(imported);
        }

        if needs_fence_import {
            let Some(dup_fence) = self.duplicate_from_child(meta.gecko_pid, meta.fence_handle)
            else {
                return false;
            };
            // SAFETY: `dup_fence` is a duplicated NT fence handle from Gecko's D3D11Device5::CreateFence.
            let opened_fence = unsafe {
                device.as_hal::<wgpu::hal::api::Dx12>().and_then(|hal_dev| {
                    let mut fence: Option<ID3D12Fence> = None;
                    let hr = hal_dev.raw_device().OpenSharedHandle(dup_fence, &mut fence);
                    if hr.is_err() { None } else { fence }
                })
            };
            // SAFETY: Close duplicated handle once `OpenSharedHandle` completes.
            unsafe {
                let _ = CloseHandle(dup_fence);
            }
            if opened_fence.is_none() {
                return false;
            }
            new_fence = opened_fence;
        }

        let entry = self
            .sessions
            .entry(session_id.to_owned())
            .or_insert_with(|| DxgiSessionState {
                generation: 0,
                width: 0,
                height: 0,
                slots: [None, None],
                fence: None,
                source_fence_handle: 0,
            });
        if let Some(slots) = new_slots {
            entry.generation = meta.generation;
            entry.width = meta.width;
            entry.height = meta.height;
            entry.slots = slots;
        }
        if let Some(fence) = new_fence {
            entry.fence = Some(fence);
            entry.source_fence_handle = meta.fence_handle;
        }

        let Some(ref fence) = entry.fence else {
            return false;
        };
        let Some(ref src_tex) = entry.slots[slot_idx] else {
            return false;
        };

        // Order the DX12 command queue after Gecko's D3D11 fence without blocking the CPU.
        // SAFETY: `fence` is a valid shared ID3D12Fence opened on this ID3D12Device.
        let waited = unsafe {
            device
                .as_hal::<wgpu::hal::api::Dx12>()
                .is_some_and(|hal_dev| hal_dev.raw_queue().Wait(fence, meta.fence_value).is_ok())
        };
        if !waited {
            return false;
        }

        ctx.update_image_from_texture(image_id, meta.width, meta.height, src_tex.clone());
        true
    }
}
