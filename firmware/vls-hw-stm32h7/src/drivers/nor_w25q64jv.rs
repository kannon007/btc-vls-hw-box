//! QUADSPI driver for Winbond W25Q64JVSSIQ (64 Mbit / 8 MiB NOR Flash).
//!
//! Used for authenticated encrypted (ChaCha20-Poly1305) cold snapshots,
//! closed-channel historical archive, and A/B firmware staging.
//!
//! Hardware geometry:
//! - Capacity: 8,388,608 bytes (8 MiB)
//! - Sector size (minimum erase unit): 4,096 bytes (4 KiB)
//! - Page size (maximum single write unit): 256 bytes

use stm32h7xx_hal::pac::QUADSPI;
use stm32h7xx_hal::xspi::{Qspi, QspiMode, QspiWord};

pub const NOR_SIZE_BYTES: usize = 8 * 1024 * 1024;
pub const NOR_SECTOR_SIZE: usize = 4 * 1024;
pub const NOR_PAGE_SIZE: usize = 256;

/// Winbond W25Q64JV JEDEC ID: Manufacturer 0xEF, Memory Type 0x40, Capacity 0x17 (64Mbit).
pub const W25Q64JV_JEDEC_ID: [u8; 3] = [0xEF, 0x40, 0x17];

mod cmd {
    pub const WRITE_ENABLE: u8 = 0x06;
    pub const READ_STATUS_1: u8 = 0x05;
    pub const READ_STATUS_2: u8 = 0x35;
    pub const WRITE_STATUS_2: u8 = 0x31;
    pub const READ_DATA: u8 = 0x03;
    pub const PAGE_PROGRAM: u8 = 0x02;
    pub const SECTOR_ERASE_4K: u8 = 0x20;
    pub const JEDEC_ID: u8 = 0x9F;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NorError {
    OutOfBounds,
    UnalignedSector,
    QspiBus,
    InvalidJedecId([u8; 3]),
    BusyTimeout,
}

/// Concrete STM32H7 QUADSPI driver for Winbond W25Q64JV.
pub struct W25q64jv {
    qspi: Qspi<QUADSPI>,
}

impl W25q64jv {
    pub fn new(mut qspi: Qspi<QUADSPI>) -> Result<Self, NorError> {
        qspi.configure_mode(QspiMode::OneBit)
            .map_err(|_| NorError::QspiBus)?;
        Ok(Self { qspi })
    }

    /// Read 3-byte JEDEC ID (`0x9F`) and verify Winbond W25Q64JV (`0xEF, 0x40, 0x17`).
    pub fn verify_device(&mut self) -> Result<[u8; 3], NorError> {
        let mut id = [0u8; 3];
        self.qspi
            .read_extended(
                QspiWord::U8(cmd::JEDEC_ID),
                QspiWord::None,
                QspiWord::None,
                0,
                &mut id,
            )
            .map_err(|_| NorError::QspiBus)?;
        if id != W25Q64JV_JEDEC_ID {
            return Err(NorError::InvalidJedecId(id));
        }
        Ok(id)
    }

    fn read_status_1(&mut self) -> Result<u8, NorError> {
        let mut sr = [0u8; 1];
        self.qspi
            .read_extended(
                QspiWord::U8(cmd::READ_STATUS_1),
                QspiWord::None,
                QspiWord::None,
                0,
                &mut sr,
            )
            .map_err(|_| NorError::QspiBus)?;
        Ok(sr[0])
    }

    fn wait_ready(&mut self, max_polls: u32) -> Result<(), NorError> {
        for _ in 0..max_polls {
            if (self.read_status_1()? & 0x01) == 0 {
                return Ok(());
            }
            cortex_m::asm::delay(480); // ~1 us at 480 MHz
        }
        Err(NorError::BusyTimeout)
    }

    fn write_enable(&mut self) -> Result<(), NorError> {
        self.qspi
            .write_extended(
                QspiWord::U8(cmd::WRITE_ENABLE),
                QspiWord::None,
                QspiWord::None,
                &[],
            )
            .map_err(|_| NorError::QspiBus)
    }

    /// Enable Quad Enable (QE) bit in Status Register 2 for quad-line reads if desired.
    pub fn ensure_quad_enable(&mut self) -> Result<(), NorError> {
        let mut sr2 = [0u8; 1];
        self.qspi
            .read_extended(
                QspiWord::U8(cmd::READ_STATUS_2),
                QspiWord::None,
                QspiWord::None,
                0,
                &mut sr2,
            )
            .map_err(|_| NorError::QspiBus)?;
        if (sr2[0] & 0x02) == 0 {
            self.write_enable()?;
            self.qspi
                .write_extended(
                    QspiWord::U8(cmd::WRITE_STATUS_2),
                    QspiWord::None,
                    QspiWord::None,
                    &[sr2[0] | 0x02],
                )
                .map_err(|_| NorError::QspiBus)?;
            self.wait_ready(100_000)?;
        }
        Ok(())
    }

    /// Read arbitrary byte slice from NOR Flash.
    pub fn read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), NorError> {
        if offset.checked_add(buf.len()).map_or(true, |end| end > NOR_SIZE_BYTES) {
            return Err(NorError::OutOfBounds);
        }
        if buf.is_empty() {
            return Ok(());
        }
        // Chunk reads to keep QSPI FIFO transfers deterministic and bounded.
        let mut pos = 0;
        while pos < buf.len() {
            let chunk_len = core::cmp::min(buf.len() - pos, 256);
            let addr = (offset + pos) as u32;
            self.qspi
                .read_extended(
                    QspiWord::U8(cmd::READ_DATA),
                    QspiWord::U24(addr),
                    QspiWord::None,
                    0,
                    &mut buf[pos..pos + chunk_len],
                )
                .map_err(|_| NorError::QspiBus)?;
            pos += chunk_len;
        }
        Ok(())
    }

    /// Erase a single 4 KiB sector (offset must be 4096-byte aligned).
    pub fn erase_sector(&mut self, offset: usize) -> Result<(), NorError> {
        if offset >= NOR_SIZE_BYTES || offset + NOR_SECTOR_SIZE > NOR_SIZE_BYTES {
            return Err(NorError::OutOfBounds);
        }
        if offset % NOR_SECTOR_SIZE != 0 {
            return Err(NorError::UnalignedSector);
        }
        self.write_enable()?;
        self.qspi
            .write_extended(
                QspiWord::U8(cmd::SECTOR_ERASE_4K),
                QspiWord::U24(offset as u32),
                QspiWord::None,
                &[],
            )
            .map_err(|_| NorError::QspiBus)?;
        // W25Q64JV 4KB sector erase max time is 400 ms.
        self.wait_ready(500_000)
    }

    /// Program bytes spanning one or more 256-byte pages. Target sector(s)
    /// must have been erased first.
    pub fn write(&mut self, offset: usize, data: &[u8]) -> Result<(), NorError> {
        if offset.checked_add(data.len()).map_or(true, |end| end > NOR_SIZE_BYTES) {
            return Err(NorError::OutOfBounds);
        }
        let mut pos = 0;
        while pos < data.len() {
            let cur_addr = offset + pos;
            let page_rem = NOR_PAGE_SIZE - (cur_addr % NOR_PAGE_SIZE);
            let chunk_len = core::cmp::min(data.len() - pos, page_rem);

            self.write_enable()?;
            self.qspi
                .write_extended(
                    QspiWord::U8(cmd::PAGE_PROGRAM),
                    QspiWord::U24(cur_addr as u32),
                    QspiWord::None,
                    &data[pos..pos + chunk_len],
                )
                .map_err(|_| NorError::QspiBus)?;
            self.wait_ready(20_000)?;
            pos += chunk_len;
        }
        Ok(())
    }

    pub fn capacity(&self) -> usize {
        NOR_SIZE_BYTES
    }

    pub fn sector_size(&self) -> usize {
        NOR_SECTOR_SIZE
    }
}
