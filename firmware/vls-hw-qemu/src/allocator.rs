//! Tracking global heap allocator for bare-metal Cortex-M7 QEMU MPS2-AN500 execution.
//!
//! Sized to 640 KiB inside the 1 MiB STM32H743-faithful `RAM` region (`0x2000_0000`),
//! matching STM32H743's AXI SRAM (512 KiB) + SRAM1/2 (128 KiB available) heap envelope.

use core::alloc::{GlobalAlloc, Layout};
use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicUsize, Ordering};
use embedded_alloc::LlffHeap;

/// Dynamic heap size matching STM32H743VIT6 production budget (768 KiB inside 1 MiB SRAM:
/// 512 KiB AXI SRAM + 256 KiB D2 SRAM1/2, leaving 256 KiB for DTCM stack/.bss/.data & DMA).
pub const HEAP_SIZE: usize = 768 * 1024;

static mut HEAP_MEM: [MaybeUninit<u8>; HEAP_SIZE] = [MaybeUninit::uninit(); HEAP_SIZE];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HeapStats {
    pub capacity_bytes: usize,
    pub current_bytes: usize,
    pub peak_bytes: usize,
    pub total_allocs: usize,
    pub total_deallocs: usize,
    pub alloc_failures: usize,
}

pub struct TrackingHeap {
    inner: LlffHeap,
    current: AtomicUsize,
    peak: AtomicUsize,
    total_allocs: AtomicUsize,
    total_deallocs: AtomicUsize,
    alloc_failures: AtomicUsize,
}

impl TrackingHeap {
    pub const fn empty() -> Self {
        Self {
            inner: LlffHeap::empty(),
            current: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
            total_allocs: AtomicUsize::new(0),
            total_deallocs: AtomicUsize::new(0),
            alloc_failures: AtomicUsize::new(0),
        }
    }

    /// Initialize heap once at boot prior to any `alloc` usage.
    ///
    /// # Safety
    /// Must only be invoked once during early startup.
    pub unsafe fn init(&self) {
        let start = core::ptr::addr_of_mut!(HEAP_MEM) as usize;
        self.inner.init(start, HEAP_SIZE);
    }

    pub fn stats(&self) -> HeapStats {
        HeapStats {
            capacity_bytes: HEAP_SIZE,
            current_bytes: self.current.load(Ordering::Relaxed),
            peak_bytes: self.peak.load(Ordering::Relaxed),
            total_allocs: self.total_allocs.load(Ordering::Relaxed),
            total_deallocs: self.total_deallocs.load(Ordering::Relaxed),
            alloc_failures: self.alloc_failures.load(Ordering::Relaxed),
        }
    }

    pub fn reset_peak(&self) {
        let cur = self.current.load(Ordering::Relaxed);
        self.peak.store(cur, Ordering::Relaxed);
    }
}

unsafe impl GlobalAlloc for TrackingHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = self.inner.alloc(layout);
        if ptr.is_null() {
            self.alloc_failures.fetch_add(1, Ordering::Relaxed);
        } else {
            self.total_allocs.fetch_add(1, Ordering::Relaxed);
            let new_cur = self.current.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            let mut prev = self.peak.load(Ordering::Relaxed);
            while new_cur > prev {
                match self.peak.compare_exchange_weak(
                    prev,
                    new_cur,
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => break,
                    Err(actual) => prev = actual,
                }
            }
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        self.inner.dealloc(ptr, layout);
        self.total_deallocs.fetch_add(1, Ordering::Relaxed);
        self.current.fetch_sub(layout.size(), Ordering::Relaxed);
    }
}

#[global_allocator]
pub static ALLOCATOR: TrackingHeap = TrackingHeap::empty();
