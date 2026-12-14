//! Dual-region tracking global heap allocator placed in STM32H743 AXI SRAM (504 KiB)
//! + D2 SRAM1/2 (192 KiB) = 696 KiB total dynamic heap inside STM32H743VIT6's 1 MiB SRAM.
//!
//! Full 1,024 KiB STM32H743VIT6 SRAM allocation:
//! - DTCM   (0x2000_0000, 128 KiB): Stack + `.data` + `.bss` (zero-wait 480 MHz)
//! - AXI    (0x2400_0000, 512 KiB): Primary VLS Heap Pool A (504 KiB)
//! - SRAM12 (0x3000_0000, 256 KiB): Secondary VLS Heap Pool B (192 KiB) + `smoltcp` TCP rings (32 KiB)
//! - SRAM3  (0x3004_0000,  32 KiB): Ethernet DMA descriptor rings (MPU non-cacheable)
//! - SRAM4  (0x3800_0000,  64 KiB): USB2 OTG FS CDC-ACM lock-free SPSC ring buffers
//! - BKPSRAM(0x3880_0000,   4 KiB): VBAT-backed monotonic RTC watermark

use core::alloc::{GlobalAlloc, Layout};
use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicUsize, Ordering};
use embedded_alloc::LlffHeap;

/// Primary VLS heap pool in AXI SRAM (504 KiB of 512 KiB).
pub const AXI_HEAP_SIZE: usize = 504 * 1024;
/// Secondary overflow heap pool in D2 SRAM1/2 (192 KiB of 256 KiB; 64 KiB reserved for TCP sockets).
pub const SRAM12_HEAP_SIZE: usize = 192 * 1024;
/// Combined STM32H743 dynamic heap capacity (696 KiB).
pub const HEAP_SIZE: usize = AXI_HEAP_SIZE + SRAM12_HEAP_SIZE;

#[link_section = ".axisram"]
static mut AXI_HEAP_MEM: [MaybeUninit<u8>; AXI_HEAP_SIZE] = [MaybeUninit::uninit(); AXI_HEAP_SIZE];

#[link_section = ".sram12"]
static mut SRAM12_HEAP_MEM: [MaybeUninit<u8>; SRAM12_HEAP_SIZE] =
    [MaybeUninit::uninit(); SRAM12_HEAP_SIZE];

/// Snapshot of runtime dynamic heap usage.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HeapStats {
    pub capacity_bytes: usize,
    pub current_bytes: usize,
    pub peak_bytes: usize,
    pub total_allocs: usize,
    pub total_deallocs: usize,
    pub alloc_failures: usize,
}

/// Dual-pool global allocator spanning AXI SRAM + D2 SRAM1/2 with atomic peak telemetry.
pub struct TrackingHeap {
    axi: LlffHeap,
    sram12: LlffHeap,
    sram12_start: AtomicUsize,
    sram12_end: AtomicUsize,
    current: AtomicUsize,
    peak: AtomicUsize,
    total_allocs: AtomicUsize,
    total_deallocs: AtomicUsize,
    alloc_failures: AtomicUsize,
}

impl TrackingHeap {
    pub const fn empty() -> Self {
        Self {
            axi: LlffHeap::empty(),
            sram12: LlffHeap::empty(),
            sram12_start: AtomicUsize::new(0),
            sram12_end: AtomicUsize::new(0),
            current: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
            total_allocs: AtomicUsize::new(0),
            total_deallocs: AtomicUsize::new(0),
            alloc_failures: AtomicUsize::new(0),
        }
    }

    /// Initialize both AXI SRAM (504 KiB) and SRAM1/2 (192 KiB) heap pools once at early boot.
    ///
    /// # Safety
    /// Caller must invoke exactly once prior to any heap allocation or enabling interrupts.
    pub unsafe fn init_axisram(&self) {
        let axi_start = core::ptr::addr_of_mut!(AXI_HEAP_MEM) as usize;
        self.axi.init(axi_start, AXI_HEAP_SIZE);

        let s12_start = core::ptr::addr_of_mut!(SRAM12_HEAP_MEM) as usize;
        self.sram12_start.store(s12_start, Ordering::Release);
        self.sram12_end.store(s12_start + SRAM12_HEAP_SIZE, Ordering::Release);
        self.sram12.init(s12_start, SRAM12_HEAP_SIZE);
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
        let mut ptr = self.axi.alloc(layout);
        if ptr.is_null() {
            ptr = self.sram12.alloc(layout);
        }
        if ptr.is_null() {
            self.alloc_failures.fetch_add(1, Ordering::Relaxed);
        } else {
            self.total_allocs.fetch_add(1, Ordering::Relaxed);
            let new_cur = self.current.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            let mut prev_peak = self.peak.load(Ordering::Relaxed);
            while new_cur > prev_peak {
                match self.peak.compare_exchange_weak(
                    prev_peak,
                    new_cur,
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => break,
                    Err(actual) => prev_peak = actual,
                }
            }
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let addr = ptr as usize;
        let s12_start = self.sram12_start.load(Ordering::Acquire);
        let s12_end = self.sram12_end.load(Ordering::Acquire);
        if addr >= s12_start && addr < s12_end {
            self.sram12.dealloc(ptr, layout);
        } else {
            self.axi.dealloc(ptr, layout);
        }
        self.total_deallocs.fetch_add(1, Ordering::Relaxed);
        self.current.fetch_sub(layout.size(), Ordering::Relaxed);
    }
}

#[global_allocator]
pub static ALLOCATOR: TrackingHeap = TrackingHeap::empty();
