//! SPI4 driver for 2.0" ST7789V 240x320 IPS TFT display (`embedded-graphics` DrawTarget).
//!
//! Uses a compact 512-byte (256-pixel) transfer buffer rather than a 150 KiB full
//! framebuffer so STM32H743 SRAM stays dedicated to VLS channel state validation.

use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::geometry::{OriginDimensions, Size};
use embedded_graphics::pixelcolor::{Rgb565, raw::RawU16};
use embedded_graphics::prelude::*;
use embedded_graphics::primitives::Rectangle;
use embedded_hal::blocking::spi::Write as SpiWrite;
use embedded_hal::digital::v2::OutputPin;

/// Logical display dimensions in Landscape orientation (MADCTL MV=1, MX=1).
pub const DISPLAY_WIDTH: u32 = 320;
pub const DISPLAY_HEIGHT: u32 = 240;

mod cmd {
    pub const SWRESET: u8 = 0x01;
    pub const SLPOUT: u8 = 0x11;
    pub const INVON: u8 = 0x21;
    pub const DISPON: u8 = 0x29;
    pub const CASET: u8 = 0x2A;
    pub const RASET: u8 = 0x2B;
    pub const RAMWR: u8 = 0x2C;
    pub const MADCTL: u8 = 0x36;
    pub const COLMOD: u8 = 0x3A;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DisplayError {
    SpiBus,
    Gpio,
}

/// Concrete SPI4 driver for ST7789V 2.0" IPS TFT.
pub struct St7789Display<SPI, CS, DC, RST, BL> {
    spi: SPI,
    cs: CS,
    dc: DC,
    rst: RST,
    bl: BL,
}

impl<SPI, CS, DC, RST, BL> St7789Display<SPI, CS, DC, RST, BL>
where
    SPI: SpiWrite<u8>,
    CS: OutputPin,
    DC: OutputPin,
    RST: OutputPin,
    BL: OutputPin,
{
    pub fn new(spi: SPI, cs: CS, dc: DC, rst: RST, bl: BL) -> Self {
        Self {
            spi,
            cs,
            dc,
            rst,
            bl,
        }
    }

    /// Perform hardware reset and ST7789V initialization sequence (RGB565, 320x240 landscape).
    pub fn init(&mut self) -> Result<(), DisplayError> {
        self.cs.set_high().map_err(|_| DisplayError::Gpio)?;
        self.bl.set_low().map_err(|_| DisplayError::Gpio)?;

        // Hardware reset pulse >= 10 ms
        self.rst.set_low().map_err(|_| DisplayError::Gpio)?;
        cortex_m::asm::delay(480 * 15_000);
        self.rst.set_high().map_err(|_| DisplayError::Gpio)?;
        cortex_m::asm::delay(480 * 120_000);

        self.write_cmd(cmd::SWRESET)?;
        cortex_m::asm::delay(480 * 150_000);

        self.write_cmd(cmd::SLPOUT)?;
        cortex_m::asm::delay(480 * 120_000);

        // 16-bit RGB565 pixel format
        self.write_cmd_data(cmd::COLMOD, &[0x55])?;

        // Landscape orientation: MV=1 (row/col exchange), MX=1 (column mirror)
        self.write_cmd_data(cmd::MADCTL, &[0x60])?;

        // IPS panels require color inversion ON for accurate black/white levels
        self.write_cmd(cmd::INVON)?;
        cortex_m::asm::delay(480 * 10_000);

        self.write_cmd(cmd::DISPON)?;
        cortex_m::asm::delay(480 * 20_000);

        // Turn backlight ON after initial clear
        self.clear(Rgb565::BLACK)?;
        self.bl.set_high().map_err(|_| DisplayError::Gpio)?;
        Ok(())
    }

    pub fn set_backlight(&mut self, on: bool) -> Result<(), DisplayError> {
        if on {
            self.bl.set_high().map_err(|_| DisplayError::Gpio)
        } else {
            self.bl.set_low().map_err(|_| DisplayError::Gpio)
        }
    }

    fn write_cmd(&mut self, command: u8) -> Result<(), DisplayError> {
        self.dc.set_low().map_err(|_| DisplayError::Gpio)?;
        self.cs.set_low().map_err(|_| DisplayError::Gpio)?;
        let res = self.spi.write(&[command]);
        let _ = self.cs.set_high();
        res.map_err(|_| DisplayError::SpiBus)
    }

    fn write_cmd_data(&mut self, command: u8, data: &[u8]) -> Result<(), DisplayError> {
        self.write_cmd(command)?;
        if !data.is_empty() {
            self.dc.set_high().map_err(|_| DisplayError::Gpio)?;
            self.cs.set_low().map_err(|_| DisplayError::Gpio)?;
            let res = self.spi.write(data);
            let _ = self.cs.set_high();
            res.map_err(|_| DisplayError::SpiBus)?;
        }
        Ok(())
    }

    fn set_address_window(&mut self, x0: u16, y0: u16, x1: u16, y1: u16) -> Result<(), DisplayError> {
        self.write_cmd_data(
            cmd::CASET,
            &[(x0 >> 8) as u8, x0 as u8, (x1 >> 8) as u8, x1 as u8],
        )?;
        self.write_cmd_data(
            cmd::RASET,
            &[(y0 >> 8) as u8, y0 as u8, (y1 >> 8) as u8, y1 as u8],
        )?;
        self.write_cmd(cmd::RAMWR)
    }

    fn write_pixel_raw(&mut self, x: u16, y: u16, color: Rgb565) -> Result<(), DisplayError> {
        self.set_address_window(x, y, x, y)?;
        let raw = RawU16::from(color).into_inner().to_be_bytes();
        self.dc.set_high().map_err(|_| DisplayError::Gpio)?;
        self.cs.set_low().map_err(|_| DisplayError::Gpio)?;
        let res = self.spi.write(&raw);
        let _ = self.cs.set_high();
        res.map_err(|_| DisplayError::SpiBus)
    }
}

impl<SPI, CS, DC, RST, BL> OriginDimensions for St7789Display<SPI, CS, DC, RST, BL> {
    fn size(&self) -> Size {
        Size::new(DISPLAY_WIDTH, DISPLAY_HEIGHT)
    }
}

impl<SPI, CS, DC, RST, BL> DrawTarget for St7789Display<SPI, CS, DC, RST, BL>
where
    SPI: SpiWrite<u8>,
    CS: OutputPin,
    DC: OutputPin,
    RST: OutputPin,
    BL: OutputPin,
{
    type Color = Rgb565;
    type Error = DisplayError;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Self::Color>>,
    {
        for Pixel(coord, color) in pixels {
            if coord.x >= 0
                && coord.y >= 0
                && (coord.x as u32) < DISPLAY_WIDTH
                && (coord.y as u32) < DISPLAY_HEIGHT
            {
                self.write_pixel_raw(coord.x as u16, coord.y as u16, color)?;
            }
        }
        Ok(())
    }

    fn fill_solid(&mut self, area: &Rectangle, color: Self::Color) -> Result<(), Self::Error> {
        let clipped = area.intersection(&self.bounding_box());
        if clipped.size.width == 0 || clipped.size.height == 0 {
            return Ok(());
        }
        let x0 = clipped.top_left.x as u16;
        let y0 = clipped.top_left.y as u16;
        let x1 = x0 + (clipped.size.width as u16) - 1;
        let y1 = y0 + (clipped.size.height as u16) - 1;

        self.set_address_window(x0, y0, x1, y1)?;

        let px = RawU16::from(color).into_inner().to_be_bytes();
        let mut strip = [0u8; 512]; // 256 RGB565 pixels per SPI burst
        for chunk in strip.chunks_exact_mut(2) {
            chunk[0] = px[0];
            chunk[1] = px[1];
        }

        let mut remaining_pixels = (clipped.size.width as usize) * (clipped.size.height as usize);
        self.dc.set_high().map_err(|_| DisplayError::Gpio)?;
        self.cs.set_low().map_err(|_| DisplayError::Gpio)?;
        while remaining_pixels > 0 {
            let batch = core::cmp::min(remaining_pixels, 256);
            if let Err(_) = self.spi.write(&strip[..batch * 2]) {
                let _ = self.cs.set_high();
                return Err(DisplayError::SpiBus);
            }
            remaining_pixels -= batch;
        }
        let _ = self.cs.set_high();
        Ok(())
    }
}
