//! GPU time of the display passes, from Vulkan timestamp queries (CRT.md
//! unit D0). Each frame in flight owns three queries: before the display
//! work, before the tube pass (the signal passes and the upload lie
//! between), and after it. A slot's results are read when its fence has
//! signalled, so measuring never stalls the GPU.

use std::sync::atomic::{AtomicU32, Ordering};

use ash::vk;

use super::vk::{Gpu, VkCtx};

const STAMPS: u32 = 3;

/// The last measured display GPU time in microseconds, for the Statistics
/// overlay (`u32::MAX`: not measured).
static DISPLAY_GPU_US: AtomicU32 = AtomicU32::new(u32::MAX);

/// The display's GPU time of the newest measured frame (ms), if known.
pub fn last_display_ms() -> Option<f32> {
    let us = DISPLAY_GPU_US.load(Ordering::Relaxed);
    (us != u32::MAX).then(|| us as f32 / 1000.0)
}

/// GPU time of one frame's display work.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuTimes {
    /// Upload and the signal-rate passes (signal, history, halation).
    pub signal_ms: f32,
    /// The output-resolution tube (or Sharp/Smooth) pass.
    pub tube_ms: f32,
}

impl GpuTimes {
    pub fn display_ms(&self) -> f32 {
        self.signal_ms + self.tube_ms
    }
}

/// Running totals for averages (headless runs).
#[derive(Clone, Copy, Debug, Default)]
pub struct GpuTotals {
    pub frames: u32,
    pub signal_ms: f64,
    pub tube_ms: f64,
}

impl GpuTotals {
    pub fn avg(&self) -> Option<GpuTimes> {
        (self.frames > 0).then(|| GpuTimes {
            signal_ms: (self.signal_ms / self.frames as f64) as f32,
            tube_ms: (self.tube_ms / self.frames as f64) as f32,
        })
    }
}

pub struct GpuTimer {
    pool: vk::QueryPool,
    period_ns: f64,
    pending: Vec<bool>,
    pub last: Option<GpuTimes>,
    pub totals: GpuTotals,
}

impl GpuTimer {
    /// `None` when the queue cannot write timestamps.
    pub fn new(gpu: &Gpu, slots: usize) -> Option<GpuTimer> {
        if gpu.timestamp_period <= 0.0 {
            return None;
        }
        let info = vk::QueryPoolCreateInfo::default()
            .query_type(vk::QueryType::TIMESTAMP)
            .query_count(STAMPS * slots as u32);
        // SAFETY: valid create info; destroyed in `destroy`.
        let pool = unsafe { gpu.device.create_query_pool(&info, None) }.ctx("vkCreateQueryPool");
        match pool {
            Ok(pool) => Some(GpuTimer {
                pool,
                period_ns: gpu.timestamp_period as f64,
                pending: vec![false; slots],
                last: None,
                totals: GpuTotals::default(),
            }),
            Err(e) => {
                log::warn!("no GPU timing: {e}");
                None
            }
        }
    }

    /// Read the slot's previous results (its fence has signalled).
    pub fn collect(&mut self, d: &ash::Device, slot: usize) {
        if !std::mem::take(&mut self.pending[slot]) {
            return;
        }
        let mut t = [0u64; STAMPS as usize];
        // SAFETY: the queries were written by a submission that has completed.
        let r = unsafe { d.get_query_pool_results(self.pool, slot as u32 * STAMPS, &mut t, vk::QueryResultFlags::TYPE_64) };
        if r.is_err() {
            return;
        }
        let ms = |a: u64, b: u64| (b.saturating_sub(a) as f64 * self.period_ns / 1e6) as f32;
        let times = GpuTimes { signal_ms: ms(t[0], t[1]), tube_ms: ms(t[1], t[2]) };
        self.last = Some(times);
        self.totals.frames += 1;
        self.totals.signal_ms += times.signal_ms as f64;
        self.totals.tube_ms += times.tube_ms as f64;
        DISPLAY_GPU_US.store((times.display_ms() * 1000.0).round().min(u32::MAX as f32 - 1.0) as u32, Ordering::Relaxed);
    }

    /// Reset the slot's queries and write the first stamp (outside a
    /// render pass).
    pub fn begin(&mut self, d: &ash::Device, cmd: vk::CommandBuffer, slot: usize) {
        // SAFETY: recording outside a render pass; the queries are ours.
        unsafe {
            d.cmd_reset_query_pool(cmd, self.pool, slot as u32 * STAMPS, STAMPS);
        }
        self.stamp(d, cmd, slot, 0);
    }

    /// Stamp `i` (1: before the tube pass, 2: after it).
    pub fn stamp(&mut self, d: &ash::Device, cmd: vk::CommandBuffer, slot: usize, i: u32) {
        // SAFETY: recording; the query was reset in `begin`.
        unsafe {
            d.cmd_write_timestamp(cmd, vk::PipelineStageFlags::BOTTOM_OF_PIPE, self.pool, slot as u32 * STAMPS + i);
        }
        if i + 1 == STAMPS {
            self.pending[slot] = true;
        }
    }

    pub fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: the device is idle.
        unsafe { d.destroy_query_pool(self.pool, None) };
        self.pool = vk::QueryPool::null();
    }
}
