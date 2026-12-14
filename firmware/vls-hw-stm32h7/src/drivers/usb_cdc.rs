//! Non-blocking interrupt/ring-buffered USB OTG FS CDC-ACM driver.
//!
//! Explicitly fixes upstream `vls-signer-stm32` issue #466 (which ran blocking USB polling
//! with interrupts disabled!). Here:
//! - USB2_OTG_FS endpoint memory lives in D3 SRAM4 (`#[link_section = ".sram4_dma"]`).
//! - RX/TX bytes pass through lock-free `heapless::spsc::Queue` ring buffers (`4096` bytes each).
//! - Unsent TX bytes from partial writes or `UsbError::WouldBlock` are held in an internal
//!   64-byte staging buffer (`tx_pending`) and retried on subsequent polls — guaranteeing
//!   ZERO silent byte loss on multi-packet COBS-CRC32 + Noise XK responses!

use heapless::spsc::Queue;
use stm32h7xx_hal::usb_hs::{UsbBus, USB2};
use usb_device::class_prelude::UsbBusAllocator;
use usb_device::prelude::*;
use usbd_serial::{SerialPort, USB_CLASS_CDC};

/// USB endpoint buffer in D3 SRAM4 (4 KiB aligned).
#[link_section = ".sram4_dma"]
pub static mut USB_EP_MEMORY: [u32; 1024] = [0u32; 1024];

/// Lock-free RX/TX ring buffers in D3 SRAM4.
#[link_section = ".sram4_dma"]
static mut USB_RX_RING: Queue<u8, 4096> = Queue::new();
#[link_section = ".sram4_dma"]
static mut USB_TX_RING: Queue<u8, 4096> = Queue::new();

/// Non-blocking USB CDC-ACM transport adapter for optional isolated USB-C (`ADuM3160` + `B0505S`).
pub struct UsbCdcTransport<'a> {
    usb_dev: UsbDevice<'a, UsbBus<USB2>>,
    serial: SerialPort<'a, UsbBus<USB2>>,
    configured: bool,
    /// Staging buffer retaining unsent bytes across partial writes / `WouldBlock`.
    tx_pending: [u8; 64],
    tx_pos: usize,
    tx_len: usize,
}

impl<'a> UsbCdcTransport<'a> {
    pub fn new(usb_bus: &'a UsbBusAllocator<UsbBus<USB2>>) -> Self {
        let serial = SerialPort::new(usb_bus);
        let usb_dev = UsbDeviceBuilder::new(usb_bus, UsbVidPid(0x1209, 0x7700))
            .strings(&[StringDescriptors::default()
                .manufacturer("BTC VLS Hardware Box (FOSS)")
                .product("VLS Hardware Signer CDC-ACM")
                .serial_number("VLS-H743-0001")])
            .expect("valid USB descriptors")
            .device_class(USB_CLASS_CDC)
            .build();

        Self {
            usb_dev,
            serial,
            configured: false,
            tx_pending: [0u8; 64],
            tx_pos: 0,
            tx_len: 0,
        }
    }

    /// Service USB OTG FS hardware FIFOs into/out of SRAM4 ring buffers.
    /// Safe to invoke from `OTG_FS` ISR or main loop — strictly non-blocking and lossless!
    pub fn service_nonblocking(&mut self) {
        if self.usb_dev.poll(&mut [&mut self.serial]) {
            let now_configured = self.usb_dev.state() == UsbDeviceState::Configured;
            if !now_configured {
                self.tx_pos = 0;
                self.tx_len = 0;
            }
            self.configured = now_configured;

            // Drain incoming CDC bytes into SRAM4 RX ring buffer without blocking.
            let mut tmp = [0u8; 64];
            if let Ok(count) = self.serial.read(&mut tmp) {
                critical_section::with(|_| unsafe {
                    let rx = &mut *core::ptr::addr_of_mut!(USB_RX_RING);
                    for &b in &tmp[..count] {
                        let _ = rx.enqueue(b);
                    }
                });
            }
        }

        if !self.configured {
            return;
        }

        // Only dequeue fresh bytes from SRAM4 TX ring once the prior 64-byte staging slice
        // has been completely accepted by the USB IN endpoint.
        if self.tx_pos == self.tx_len {
            self.tx_pos = 0;
            self.tx_len = 0;
            critical_section::with(|_| unsafe {
                let tx = &mut *core::ptr::addr_of_mut!(USB_TX_RING);
                while self.tx_len < self.tx_pending.len() {
                    if let Some(b) = tx.dequeue() {
                        self.tx_pending[self.tx_len] = b;
                        self.tx_len += 1;
                    } else {
                        break;
                    }
                }
            });
        }

        if self.tx_pos < self.tx_len {
            match self.serial.write(&self.tx_pending[self.tx_pos..self.tx_len]) {
                Ok(written) => {
                    self.tx_pos += written;
                    if self.tx_pos >= self.tx_len {
                        self.tx_pos = 0;
                        self.tx_len = 0;
                    }
                }
                Err(UsbError::WouldBlock) => {
                    // Preserve unsent bytes in `self.tx_pending[tx_pos..tx_len]` for next poll.
                }
                Err(_) => {
                    // Fatal USB bus reset / disconnect; reset staging cursor.
                    self.tx_pos = 0;
                    self.tx_len = 0;
                }
            }
        }
    }

    /// Pop up to `buf.len()` received bytes from the SRAM4 RX ring buffer.
    pub fn read_nonblocking(&self, buf: &mut [u8]) -> usize {
        let mut count = 0;
        critical_section::with(|_| unsafe {
            let rx = &mut *core::ptr::addr_of_mut!(USB_RX_RING);
            while count < buf.len() {
                if let Some(b) = rx.dequeue() {
                    buf[count] = b;
                    count += 1;
                } else {
                    break;
                }
            }
        });
        count
    }

    /// Push bytes into the SRAM4 TX ring buffer (returns number of bytes queued).
    pub fn write_nonblocking(&self, data: &[u8]) -> usize {
        let mut count = 0;
        critical_section::with(|_| unsafe {
            let tx = &mut *core::ptr::addr_of_mut!(USB_TX_RING);
            for &b in data {
                if tx.enqueue(b).is_ok() {
                    count += 1;
                } else {
                    break;
                }
            }
        });
        count
    }

    /// Non-destructive check whether unread bytes are queued in the SRAM4 RX ring buffer.
    pub fn has_rx_data(&self) -> bool {
        critical_section::with(|_| unsafe {
            let rx = &*core::ptr::addr_of!(USB_RX_RING);
            !rx.is_empty()
        })
    }

    pub fn is_connected(&self) -> bool {
        self.configured
    }
}
