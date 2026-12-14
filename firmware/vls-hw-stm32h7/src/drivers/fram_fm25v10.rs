//! SPI1 driver for Infineon/Cypress FM25V10-GTR (1 Mbit / 128 KiB SPI FRAM).
//!
//! Characteristics:
//! - Capacity: 131,072 bytes (17-bit address, transmitted as 3-byte big-endian `[0x00|A16, A15..8, A7..0]`)
//! - Endurance: 10^14 read/write cycles (virtually unlimited for 24/7 Lightning HTLC commits)
//! - Zero write delay: instant byte-level persistence without erase cycles
//! - SPI Mode 0 (CPOL=0, CPHA=0) or Mode 3 up to 40 MHz

use embedded_hal::blocking::spi::{Transfer, Write};
use embedded_hal::digital::v2::OutputPin;

/// Total capacity of FM25V10-GTR in bytes (128 KiB).
pub const FRAM_SIZE_BYTES: usize = 128 * 1024;

/// FM25V10-GTR SPI opcodes (Datasheet 001-84499).
mod opcode {
    pub const WREN: u8 = 0x06; // Set Write Enable Latch
    pub const WRDI: u8 = 0x04; // Reset Write Enable Latch
    pub const RDSR: u8 = 0x05; // Read Status Register
    pub const WRSR: u8 = 0x01; // Write Status Register
    pub const READ: u8 = 0x03; // Read Memory Data
    pub const FSTRD: u8 = 0x0B; // Fast Read Memory Data
    pub const WRITE: u8 = 0x02; // Write Memory Data
    pub const SLEEP: u8 = 0xB9; // Enter Sleep Mode
    pub const RDID: u8 = 0x9F; // Read 9-byte Device ID
}

/// Expected 9-byte RDID response prefix for Infineon/Cypress FM25V10:
/// 6 continuation bytes (0x7F) + 0xC2 (Cypress/Ramtron) + 0x24 (1Mbit FRAM family) + 0x00 (rev)
pub const EXPECTED_FAMILY_BYTE: u8 = 0x24;
pub const EXPECTED_MFG_BYTE: u8 = 0xC2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FramError {
    OutOfBounds,
    SpiBus,
    ChipSelect,
    InvalidDeviceId([u8; 9]),
    WriteProtectFault,
}

/// Concrete SPI driver for FM25V10-GTR.
pub struct Fm25v10<SPI, CS> {
    spi: SPI,
    cs: CS,
}

impl<SPI, CS> Fm25v10<SPI, CS>
where
    SPI: Write<u8> + Transfer<u8>,
    CS: OutputPin,
{
    pub fn new(spi: SPI, mut cs: CS) -> Result<Self, FramError> {
        cs.set_high().map_err(|_| FramError::ChipSelect)?;
        Ok(Self { spi, cs })
    }

    #[inline]
    fn select(&mut self) -> Result<(), FramError> {
        self.cs.set_low().map_err(|_| FramError::ChipSelect)
    }

    #[inline]
    fn deselect(&mut self) -> Result<(), FramError> {
        self.cs.set_high().map_err(|_| FramError::ChipSelect)
    }

    /// Read the 9-byte JEDEC/Cypress Device ID via `RDID` (0x9F).
    pub fn read_device_id(&mut self) -> Result<[u8; 9], FramError> {
        let mut id = [0u8; 9];
        self.select()?;
        let res = self.spi.write(&[opcode::RDID]).map_err(|_| FramError::SpiBus);
        let res2 = if res.is_ok() {
            self.spi.transfer(&mut id).map(|_| ()).map_err(|_| FramError::SpiBus)
        } else {
            res
        };
        let _ = self.deselect();
        res2?;
        Ok(id)
    }

    /// Verify that an authentic FM25V10-GTR is present on SPI1.
    pub fn verify_device(&mut self) -> Result<[u8; 9], FramError> {
        let id = self.read_device_id()?;
        if id[6] != EXPECTED_MFG_BYTE || (id[7] & 0xFE) != EXPECTED_FAMILY_BYTE {
            return Err(FramError::InvalidDeviceId(id));
        }
        Ok(id)
    }

    /// Read FM25V10 status register (`RDSR`).
    pub fn read_status(&mut self) -> Result<u8, FramError> {
        let mut buf = [opcode::RDSR, 0x00];
        self.select()?;
        let res = self.spi.transfer(&mut buf);
        let _ = self.deselect();
        res.map_err(|_| FramError::SpiBus)?;
        Ok(buf[1])
    }

    /// Clear block write-protect bits (`BP1=0, BP0=0`) so Ping-Pong slots are writable.
    pub fn clear_block_protect(&mut self) -> Result<(), FramError> {
        self.write_enable()?;
        self.select()?;
        let res = self.spi.write(&[opcode::WRSR, 0x00]);
        let _ = self.deselect();
        res.map_err(|_| FramError::SpiBus)?;
        let sr = self.read_status()?;
        if (sr & 0x0C) != 0 {
            return Err(FramError::WriteProtectFault);
        }
        Ok(())
    }

    fn write_enable(&mut self) -> Result<(), FramError> {
        self.select()?;
        let res = self.spi.write(&[opcode::WREN]);
        let _ = self.deselect();
        res.map_err(|_| FramError::SpiBus)
    }

    pub fn write_disable(&mut self) -> Result<(), FramError> {
        self.select()?;
        let res = self.spi.write(&[opcode::WRDI]);
        let _ = self.deselect();
        res.map_err(|_| FramError::SpiBus)
    }

    /// Read bytes starting at 17-bit address `offset`.
    pub fn read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), FramError> {
        if offset.checked_add(buf.len()).map_or(true, |end| end > FRAM_SIZE_BYTES) {
            return Err(FramError::OutOfBounds);
        }
        if buf.is_empty() {
            return Ok(());
        }
        buf.fill(0);
        let header = [
            opcode::READ,
            ((offset >> 16) & 0x01) as u8,
            ((offset >> 8) & 0xFF) as u8,
            (offset & 0xFF) as u8,
        ];
        self.select()?;
        let r1 = self.spi.write(&header).map_err(|_| FramError::SpiBus);
        let r2 = if r1.is_ok() {
            self.spi.transfer(buf).map(|_| ()).map_err(|_| FramError::SpiBus)
        } else {
            r1
        };
        let _ = self.deselect();
        r2
    }

    /// Write bytes starting at 17-bit address `offset`.
    /// Immediately durable on FM25V10 upon CS deassertion (no polling wait required).
    pub fn write(&mut self, offset: usize, data: &[u8]) -> Result<(), FramError> {
        if offset.checked_add(data.len()).map_or(true, |end| end > FRAM_SIZE_BYTES) {
            return Err(FramError::OutOfBounds);
        }
        if data.is_empty() {
            return Ok(());
        }
        self.write_enable()?;
        let header = [
            opcode::WRITE,
            ((offset >> 16) & 0x01) as u8,
            ((offset >> 8) & 0xFF) as u8,
            (offset & 0xFF) as u8,
        ];
        self.select()?;
        let r1 = self.spi.write(&header).map_err(|_| FramError::SpiBus);
        let r2 = if r1.is_ok() {
            self.spi.write(data).map_err(|_| FramError::SpiBus)
        } else {
            r1
        };
        let _ = self.deselect();
        r2
    }

    /// Put FM25V10 into low-power sleep mode (e.g., on emergency tamper/halt).
    pub fn enter_sleep(&mut self) -> Result<(), FramError> {
        self.select()?;
        let res = self.spi.write(&[opcode::SLEEP]);
        let _ = self.deselect();
        res.map_err(|_| FramError::SpiBus)
    }

    pub fn capacity(&self) -> usize {
        FRAM_SIZE_BYTES
    }

    /// Fast read with 1 dummy byte (`FSTRD` 0x0B) for high-frequency SPI reads.
    pub fn fast_read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), FramError> {
        if offset.checked_add(buf.len()).map_or(true, |end| end > FRAM_SIZE_BYTES) {
            return Err(FramError::OutOfBounds);
        }
        if buf.is_empty() {
            return Ok(());
        }
        buf.fill(0);
        let header = [
            opcode::FSTRD,
            ((offset >> 16) & 0x01) as u8,
            ((offset >> 8) & 0xFF) as u8,
            (offset & 0xFF) as u8,
            0x00, // dummy byte
        ];
        self.select()?;
        let r1 = self.spi.write(&header).map_err(|_| FramError::SpiBus);
        let r2 = if r1.is_ok() {
            self.spi.transfer(buf).map(|_| ()).map_err(|_| FramError::SpiBus)
        } else {
            r1
        };
        let _ = self.deselect();
        r2
    }
}
