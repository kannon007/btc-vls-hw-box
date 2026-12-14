//! I2C1 driver for Microchip ATECC608B Secure Element (SOIC-8, 7-bit I2C addr 0x60).
//!
//! Hardware responsibilities:
//! 1. Hardware monotonic counter (Counter 0, up to 2,097,151 ticks) for
//!    strict physical anti-rollback binding against FRAM/NOR state snapshots.
//! 2. Hardware HMAC-SHA256 / KDF key slot (Slot 0) for binding storage AEAD keys
//!    to this physical Secure Element.
//! 3. Secondary FIPS-grade hardware entropy source mixed with STM32H7 TRNG.
//!
//! Note: Hardware PCB reserves free SPI3 pins (`PC10` SCK, `PC11` MISO, `PC12` MOSI,
//! `PA15` NSS per `hardware/PINOUT_AND_POWER.md`) for future Rev 2.0 `TROPIC01` open-silicon
//! secure element migration without reassigning any Rev 1.0 pins.

use embedded_hal::blocking::i2c::{Read, Write};

/// Default ATECC608B 7-bit I2C address (0xC0 >> 1 = 0x60).
pub const ATECC608B_I2C_ADDR: u8 = 0x60;

/// ATECC608B word address tokens.
mod word_addr {
    pub const RESET: u8 = 0x00;
    pub const SLEEP: u8 = 0x01;
    pub const IDLE: u8 = 0x02;
    pub const COMMAND: u8 = 0x03;
}

/// ATECC608B command opcodes (Datasheet DS40002227).
mod opcode {
    pub const INFO: u8 = 0x30;
    pub const RANDOM: u8 = 0x1B;
    pub const COUNTER: u8 = 0x24;
    pub const MAC: u8 = 0x08;
    pub const SHA: u8 = 0x47;
    pub const NONCE: u8 = 0x16;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SeError {
    I2cBus,
    WakeFailed,
    CrcMismatch,
    InvalidResponseLen(u8),
    DeviceStatus(u8),
    CounterExhausted,
}

/// ATECC608B polynomial 0x8005 CRC-16 (bit-reversed as specified by Microchip).
pub fn atecc_crc16(data: &[u8]) -> [u8; 2] {
    let mut crc: u16 = 0;
    for &byte in data {
        let mut shift: u8 = 0x01;
        while shift != 0 {
            let data_bit: u16 = if (byte & shift) != 0 { 1 } else { 0 };
            let crc_bit: u16 = (crc >> 15) & 1;
            crc <<= 1;
            if data_bit != crc_bit {
                crc ^= 0x8005;
            }
            shift <<= 1;
        }
    }
    [(crc & 0xFF) as u8, (crc >> 8) as u8]
}

/// Concrete I2C driver for Microchip ATECC608B.
pub struct Atecc608b<I2C> {
    i2c: I2C,
    addr: u8,
}

impl<I2C> Atecc608b<I2C>
where
    I2C: Write + Read,
{
    pub fn new(i2c: I2C) -> Self {
        Self {
            i2c,
            addr: ATECC608B_I2C_ADDR,
        }
    }

    pub fn with_address(i2c: I2C, addr: u8) -> Self {
        Self { i2c, addr }
    }

    /// Wake the ATECC608B from sleep by driving SDA low >= 60 us (writing 0x00 to addr 0x00)
    /// and waiting tWHI (~1.5 ms), then reading the 4-byte wake token `[0x04, 0x11, 0x33, 0x43]`.
    pub fn wake(&mut self) -> Result<(), SeError> {
        // Ignore NACK on general-call wake pulse; it only serves to pull SDA low > 60 us.
        let _ = self.i2c.write(0x00, &[0x00]);
        cortex_m::asm::delay(480 * 2_000); // ~2 ms at 480 MHz
        let mut resp = [0u8; 4];
        self.i2c.read(self.addr, &mut resp).map_err(|_| SeError::WakeFailed)?;
        if resp != [0x04, 0x11, 0x33, 0x43] {
            return Err(SeError::WakeFailed);
        }
        Ok(())
    }

    /// Place ATECC608B into low-power Idle state.
    pub fn idle(&mut self) -> Result<(), SeError> {
        self.i2c
            .write(self.addr, &[word_addr::IDLE])
            .map_err(|_| SeError::I2cBus)
    }

    /// Place ATECC608B into Sleep state.
    pub fn sleep(&mut self) -> Result<(), SeError> {
        self.i2c
            .write(self.addr, &[word_addr::SLEEP])
            .map_err(|_| SeError::I2cBus)
    }

    /// Send a framed ATECC608B command packet and read back the CRC-verified response payload.
    fn execute(
        &mut self,
        op: u8,
        param1: u8,
        param2: u16,
        data: &[u8],
        exec_delay_us: u32,
        out_buf: &mut [u8],
    ) -> Result<usize, SeError> {
        // Packet: [word_addr(1), count(1), op(1), p1(1), p2_lo(1), p2_hi(1), data(N), crc(2)]
        let count = (7 + data.len()) as u8;
        let mut tx = [0u8; 80];
        if (count as usize + 1) > tx.len() {
            return Err(SeError::InvalidResponseLen(count));
        }
        tx[0] = word_addr::COMMAND;
        tx[1] = count;
        tx[2] = op;
        tx[3] = param1;
        tx[4] = (param2 & 0xFF) as u8;
        tx[5] = (param2 >> 8) as u8;
        tx[6..6 + data.len()].copy_from_slice(data);
        let crc = atecc_crc16(&tx[1..6 + data.len()]);
        tx[6 + data.len()] = crc[0];
        tx[7 + data.len()] = crc[1];

        self.i2c
            .write(self.addr, &tx[..8 + data.len()])
            .map_err(|_| SeError::I2cBus)?;

        // Wait command execution time before polling response.
        cortex_m::asm::delay(480u32.saturating_mul(exec_delay_us));

        // Read response frame: [count, payload..., crc_lo, crc_hi]
        let mut rx = [0u8; 72];
        let mut read_ok = false;
        for _ in 0..20 {
            if self.i2c.read(self.addr, &mut rx[..out_buf.len() + 3]).is_ok() {
                read_ok = true;
                break;
            }
            cortex_m::asm::delay(480 * 1_000); // 1 ms retry
        }
        if !read_ok {
            return Err(SeError::I2cBus);
        }

        let resp_len = rx[0] as usize;
        if resp_len < 4 || resp_len > rx.len() {
            return Err(SeError::InvalidResponseLen(rx[0]));
        }
        let expected_crc = atecc_crc16(&rx[..resp_len - 2]);
        if rx[resp_len - 2] != expected_crc[0] || rx[resp_len - 1] != expected_crc[1] {
            return Err(SeError::CrcMismatch);
        }

        let payload_len = resp_len - 3;
        if payload_len == 1 && out_buf.len() > 1 {
            // Single-byte error status packet
            return Err(SeError::DeviceStatus(rx[1]));
        }
        if payload_len > out_buf.len() {
            return Err(SeError::InvalidResponseLen(rx[0]));
        }
        out_buf[..payload_len].copy_from_slice(&rx[1..1 + payload_len]);
        Ok(payload_len)
    }

    /// Read 4-byte silicon revision via `Info(Revision)`.
    pub fn read_revision(&mut self) -> Result<[u8; 4], SeError> {
        let mut rev = [0u8; 4];
        self.execute(opcode::INFO, 0x00, 0x0000, &[], 2_000, &mut rev)?;
        Ok(rev)
    }

    /// Read 32 bytes of hardware TRNG entropy from ATECC608B.
    pub fn read_random(&mut self) -> Result<[u8; 32], SeError> {
        let mut rnd = [0u8; 32];
        self.execute(opcode::RANDOM, 0x00, 0x0000, &[], 23_000, &mut rnd)?;
        Ok(rnd)
    }

    /// Read hardware monotonic counter (`counter_id`: 0 or 1).
    pub fn read_counter(&mut self, counter_id: u16) -> Result<u64, SeError> {
        let mut buf = [0u8; 4];
        self.execute(opcode::COUNTER, 0x00, counter_id & 0x01, &[], 25_000, &mut buf)?;
        Ok(u32::from_le_bytes(buf) as u64)
    }

    /// Atomically increment hardware monotonic counter (`counter_id`: 0 or 1) and
    /// return the new monotonic counter value. Hardware guarantees strictly non-decreasing
    /// persistence even under sudden power loss.
    pub fn increment_counter(&mut self, counter_id: u16) -> Result<u64, SeError> {
        let mut buf = [0u8; 4];
        self.execute(opcode::COUNTER, 0x01, counter_id & 0x01, &[], 25_000, &mut buf)?;
        let val = u32::from_le_bytes(buf) as u64;
        if val >= 2_097_151 {
            return Err(SeError::CounterExhausted);
        }
        Ok(val)
    }

    /// Compute hardware-bound MAC over a 32-byte challenge using internal slot key
    /// (used to derive the storage AEAD key bound to this physical ATECC608B).
    pub fn compute_slot_mac(&mut self, slot: u16, challenge: &[u8; 32]) -> Result<[u8; 32], SeError> {
        // Load challenge into TempKey via Nonce(PassThrough = 0x03)
        let mut status = [0u8; 1];
        self.execute(opcode::NONCE, 0x03, 0x0000, challenge, 7_000, &mut status)?;
        if status[0] != 0x00 {
            return Err(SeError::DeviceStatus(status[0]));
        }
        // Compute MAC(mode = 0x01: TempKey + Slot)
        let mut mac = [0u8; 32];
        self.execute(opcode::MAC, 0x01, slot, &[], 14_000, &mut mac)?;
        Ok(mac)
    }

    /// Reset I/O pointer on ATECC608B without powering down.
    pub fn reset_io(&mut self) -> Result<(), SeError> {
        self.i2c
            .write(self.addr, &[word_addr::RESET])
            .map_err(|_| SeError::I2cBus)
    }

    /// Hardware SHA-256 single-shot helper (optional verification helper).
    pub fn sha256_init(&mut self) -> Result<(), SeError> {
        let mut st = [0u8; 1];
        self.execute(opcode::SHA, 0x00, 0x0000, &[], 9_000, &mut st)?;
        if st[0] != 0x00 {
            return Err(SeError::DeviceStatus(st[0]));
        }
        Ok(())
    }
}
