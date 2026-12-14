//! Canonical STM32H743VIT6 (LQFP-100) Board Support Package (BSP).
//!
//! LOCKED 100% PIN-FOR-PIN TO `hardware/PINOUT_AND_POWER.md` & `hardware/pcb/vls_hw_box.kicad_sch`
//! (verified against STMicroelectronics DS12110 / RM0433):
//!
//! | Subsystem             | Signal            | MCU Pin | LQFP-100 | Alternate Function / Mode         |
//! |-----------------------|-------------------|---------|----------|-----------------------------------|
//! | Clocks                | HSE_IN / HSE_OUT  | PH0/PH1 | 12 / 13  | 25 MHz Crystal Oscillator         |
//! | Clocks                | LSE_IN / LSE_OUT  | PC14/15 |  8 /  9  | 32.768 kHz RTC Crystal (VBAT)     |
//! | Debug                 | SWDIO / SWCLK     | PA13/14 | 72 / 76  | AF0 SWD (internal header)         |
//! | ETH RMII (LAN8720A)   | ETH_RMII_REF_CLK  | PA1     | 23       | AF11 (50 MHz from PHY)            |
//! | ETH RMII (LAN8720A)   | ETH_MDIO          | PA2     | 24       | AF11                              |
//! | ETH RMII (LAN8720A)   | ETH_MDC           | PC1     | 16       | AF11                              |
//! | ETH RMII (LAN8720A)   | ETH_RMII_CRS_DV   | PA7     | 31       | AF11                              |
//! | ETH RMII (LAN8720A)   | ETH_RMII_RXD0     | PC4     | 32       | AF11                              |
//! | ETH RMII (LAN8720A)   | ETH_RMII_RXD1     | PC5     | 33       | AF11                              |
//! | ETH RMII (LAN8720A)   | ETH_RMII_TX_EN    | PB11    | 47       | AF11                              |
//! | ETH RMII (LAN8720A)   | ETH_RMII_TXD0     | PB12    | 51       | AF11                              |
//! | ETH RMII (LAN8720A)   | ETH_RMII_TXD1     | PB13    | 52       | AF11                              |
//! | ETH RMII (LAN8720A)   | ETH_PHY_NRST      | PB10    | 46       | GPIO Out PP (active-low)          |
//! | SPI1 FRAM (FM25V10)   | SPI1_SCK          | PB3     | 89       | AF5                               |
//! | SPI1 FRAM (FM25V10)   | SPI1_MISO         | PB4     | 90       | AF5                               |
//! | SPI1 FRAM (FM25V10)   | SPI1_MOSI         | PB5     | 91       | AF5                               |
//! | SPI1 FRAM (FM25V10)   | FRAM_CS_N         | PD6     | 87       | GPIO Out PP (active-low, 10k PU)  |
//! | QSPI NOR (W25Q64JV)   | QUADSPI_CLK       | PB2     | 36       | AF9                               |
//! | QSPI NOR (W25Q64JV)   | QUADSPI_BK1_NCS   | PB6     | 92       | AF10                              |
//! | QSPI NOR (W25Q64JV)   | QUADSPI_BK1_IO0   | PD11    | 58       | AF9                               |
//! | QSPI NOR (W25Q64JV)   | QUADSPI_BK1_IO1   | PD12    | 59       | AF9                               |
//! | QSPI NOR (W25Q64JV)   | QUADSPI_BK1_IO2   | PE2     |  1       | AF9                               |
//! | QSPI NOR (W25Q64JV)   | QUADSPI_BK1_IO3   | PD13    | 60       | AF9                               |
//! | I2C1 SE (ATECC608B)   | I2C1_SCL          | PB8     | 95       | AF4 Open-Drain (4.7k PU, 400 kHz) |
//! | I2C1 SE (ATECC608B)   | I2C1_SDA          | PB9     | 96       | AF4 Open-Drain (4.7k PU, 400 kHz) |
//! | SPI4 LCD (ST7789)     | SPI4_SCK          | PE12    | 42       | AF5                               |
//! | SPI4 LCD (ST7789)     | SPI4_MISO         | PE13    | 43       | AF5 (optional readback)           |
//! | SPI4 LCD (ST7789)     | SPI4_MOSI         | PE14    | 44       | AF5                               |
//! | SPI4 LCD (ST7789)     | LCD_CS_N          | PE11    | 41       | GPIO Out PP (active-low)          |
//! | SPI4 LCD (ST7789)     | LCD_DC            | PE10    | 40       | GPIO Out PP                       |
//! | SPI4 LCD (ST7789)     | LCD_RST_N         | PE8     | 38       | GPIO Out PP (active-low)          |
//! | SPI4 LCD (ST7789)     | LCD_BL_PWM        | PE9     | 39       | TIM1_CH1 AF1 / GPIO Out PP (10kPD)|
//! | USB OTG FS (ADuM3160) | USB_OTG_FS_DM     | PA11    | 70       | AF10                              |
//! | USB OTG FS (ADuM3160) | USB_OTG_FS_DP     | PA12    | 71       | AF10                              |
//! | USB OTG FS (ADuM3160) | USB_VBUS_SENS     | PA9     | 68       | GPIO Input (10k/10k divider)      |
//! | Buttons (EXTI0..3)    | BTN_CONFIRM_N     | PD0     | 81       | GPIO Input PullUp (active-low)    |
//! | Buttons (EXTI0..3)    | BTN_REJECT_N      | PD1     | 82       | GPIO Input PullUp (active-low)    |
//! | Buttons (EXTI0..3)    | BTN_UP_N          | PD2     | 83       | GPIO Input PullUp (active-low)    |
//! | Buttons (EXTI0..3)    | BTN_DOWN_N        | PD3     | 84       | GPIO Input PullUp (active-low)    |
//! | Mode Switch (EXTI4..5)| MODE_SETUP_N      | PE4     |  3       | GPIO Input PullUp (SP3T active-lo)|
//! | Mode Switch (EXTI4..5)| MODE_REC_N        | PE5     |  4       | GPIO Input PullUp (SP3T active-lo)|
//! | Indicators (TIM3)     | LED_GREEN         | PC6     | 63       | TIM3_CH1 AF2 / GPIO Out PP        |
//! | Indicators (TIM3)     | LED_RED           | PC7     | 64       | TIM3_CH2 AF2 / GPIO Out PP        |
//! | Indicators (TIM3)     | BUZZER_PWM        | PC8     | 65       | TIM3_CH3 AF2 / GPIO Out PP (NMOS) |
//! | Telemetry & Bench UART| VIN_ADC_SENS      | PA0     | 22       | ADC1_INP16 (100k/10k = 1/11)      |
//! | Telemetry & Bench UART| USART3_TX / RX    | PD8/PD9 | 55 / 56  | AF7 (Internal debug/bench UART)   |

use cortex_m::peripheral::syst::SystClkSource;
use stm32h7xx_hal::ethernet::{self, EthernetDMA, EthernetMAC};
use stm32h7xx_hal::gpio::gpioa::{PA0, PA9};
use stm32h7xx_hal::gpio::gpiob::PB10;
use stm32h7xx_hal::gpio::gpioc::{PC6, PC7, PC8};
use stm32h7xx_hal::gpio::gpiod::{PD0, PD1, PD2, PD3, PD6};
use stm32h7xx_hal::gpio::gpioe::{PE4, PE5, PE8, PE9, PE10, PE11};
use stm32h7xx_hal::gpio::{Analog, Input, Output, PushPull, Speed};
use stm32h7xx_hal::i2c::I2c;
use stm32h7xx_hal::pac::{CorePeripherals, Peripherals, I2C1, SPI1, SPI4, USART3};
use stm32h7xx_hal::prelude::*;
use stm32h7xx_hal::rcc::rec::UsbClkSel;
use stm32h7xx_hal::rcc::PllConfigStrategy;
use stm32h7xx_hal::serial::Serial;
use stm32h7xx_hal::spi::{self, Spi};
use stm32h7xx_hal::usb_hs::{UsbBus, USB2};
use stm32h7xx_hal::xspi::{Qspi, QspiMode};
use usb_device::class_prelude::UsbBusAllocator;

use crate::drivers::display_st7789::St7789Display;
use crate::drivers::eth_net::{self, Lan8720aPhy};
use crate::drivers::fram_fm25v10::Fm25v10;
use crate::drivers::inputs::{ButtonInputs, ModeSwitch, StatusIndicators};
use crate::drivers::nor_w25q64jv::W25q64jv;
use crate::drivers::rtc_trng::{HardwareTrng, MonotonicRtc};
use crate::drivers::se_atecc608b::Atecc608b;
use crate::drivers::usb_cdc::USB_EP_MEMORY;

/// LAN8720A SMI PHY address (RXER/PHYAD0 pulled low => address 0).
pub const ETH_PHY_ADDR: u8 = 0;

/// Locally administered default MAC address (overridden by STM32 UID / factory OTP at boot).
pub const DEFAULT_MAC_ADDR: [u8; 6] = [0x02, 0x56, 0x4C, 0x53, 0x00, 0x01];

pub type FramDriver = Fm25v10<Spi<SPI1, spi::Enabled>, PD6<Output<PushPull>>>;
pub type SeDriver = Atecc608b<I2c<I2C1>>;
pub type DisplayDriver = St7789Display<
    Spi<SPI4, spi::Enabled>,
    PE11<Output<PushPull>>,
    PE10<Output<PushPull>>,
    PE8<Output<PushPull>>,
    PE9<Output<PushPull>>,
>;
pub type ButtonsDriver = ButtonInputs<PD0<Input>, PD1<Input>, PD2<Input>, PD3<Input>>;
pub type ModeSwitchDriver = ModeSwitch<PE4<Input>, PE5<Input>>;
pub type IndicatorsDriver =
    StatusIndicators<PC6<Output<PushPull>>, PC7<Output<PushPull>>, PC8<Output<PushPull>>>;

/// Fully initialized hardware board peripherals matching `hardware/PINOUT_AND_POWER.md`.
pub struct Board {
    pub fram: FramDriver,
    pub nor: W25q64jv,
    pub se: SeDriver,
    pub display: DisplayDriver,
    pub buttons: ButtonsDriver,
    pub mode_switch: ModeSwitchDriver,
    pub indicators: IndicatorsDriver,
    pub eth_dma: EthernetDMA<4, 4>,
    pub eth_mac: EthernetMAC,
    pub eth_phy: Lan8720aPhy,
    pub eth_phy_nrst: PB10<Output<PushPull>>,
    pub usb_bus: UsbBusAllocator<UsbBus<USB2>>,
    pub usb_vbus_sens: PA9<Input>,
    pub trng: HardwareTrng,
    pub rtc: MonotonicRtc,
    pub bench_uart: Serial<USART3>,
    pub vin_adc_pin: PA0<Analog>,
    pub mac_addr: [u8; 6],
}

impl Board {
    /// Configure Cortex-M7 MPU + I/D-Cache, 480 MHz PLL clock tree (25 MHz HSE),
    /// and initialize every STM32H743VIT6 peripheral strictly per the LQFP-100 Pinout Contract.
    ///
    /// # Safety
    /// Must be called exactly once from `#[entry]` during system boot.
    pub unsafe fn init(mut cp: CorePeripherals, dp: Peripherals) -> Self {
        // 1. Configure Cortex-M7 MPU Region 0 for D2 SRAM3 (0x3004_0000, 32 KiB) as
        //    Non-Cacheable (TEX=0, C=0, B=0, Shareable) for coherent Ethernet DMA rings.
        configure_mpu_eth_sram3(&mut cp.MPU);

        // Enable Instruction Cache and Data Cache for full 480 MHz Cortex-M7 throughput.
        cp.SCB.enable_icache();
        cp.SCB.enable_dcache(&mut cp.CPUID);

        // 2. Power & Clock Tree: VOS0 -> 480 MHz SYSCLK from 25 MHz HSE (PH0/PH1)
        //    Enable backup domain write access (`PWR.CR1.DBP`) + backup regulator (`PWR.CR2.BREN`)
        //    so VBAT Backup SRAM (`0x3880_0000`) and LSE 32.768 kHz RTC work without BusFault!
        let pwr = dp.PWR.constrain();
        let pwrcfg = pwr.vos0(&dp.SYSCFG).backup_regulator().freeze();

        let rcc = dp.RCC.constrain();
        let mut ccdr = rcc
            .use_hse(25.MHz())
            .pll1_strategy(PllConfigStrategy::Iterative)
            .pll2_strategy(PllConfigStrategy::Iterative)
            .sys_ck(480.MHz())
            .hclk(240.MHz())
            .pclk1(120.MHz())
            .pclk2(120.MHz())
            .pclk3(120.MHz())
            .pclk4(120.MHz())
            .pll1_q_ck(120.MHz())
            .pll2_r_ck(100.MHz())
            .freeze(pwrcfg, &dp.SYSCFG);

        // Select HSI48 (48 MHz) for USB2_OTG_FS + RNG
        let _ = ccdr.peripheral.kernel_usb_clk_mux(UsbClkSel::Hsi48);

        // Configure SysTick for 1 kHz (1 ms monotonic uptime tick)
        cp.SYST.set_clock_source(SystClkSource::Core);
        cp.SYST.set_reload(480_000 - 1);
        cp.SYST.clear_current();
        cp.SYST.enable_counter();
        cp.SYST.enable_interrupt();

        // 3. Split GPIO ports A..E (LQFP-100 package)
        let gpioa = dp.GPIOA.split(ccdr.peripheral.GPIOA);
        let gpiob = dp.GPIOB.split(ccdr.peripheral.GPIOB);
        let gpioc = dp.GPIOC.split(ccdr.peripheral.GPIOC);
        let gpiod = dp.GPIOD.split(ccdr.peripheral.GPIOD);
        let gpioe = dp.GPIOE.split(ccdr.peripheral.GPIOE);

        // 4. Status LEDs & Piezo Buzzer: PC6(63) LED_GREEN, PC7(64) LED_RED, PC8(65) BUZZER_PWM
        let led_green = gpioc.pc6.into_push_pull_output();
        let led_red = gpioc.pc7.into_push_pull_output();
        let buzzer = gpioc.pc8.into_push_pull_output();
        let indicators = StatusIndicators::new(led_green, led_red, buzzer);

        // 5. Physical Buttons (EXTI0..3) & SP3T Mode Switch (EXTI4..5)
        //    PD0(81) CONFIRM, PD1(82) REJECT, PD2(83) UP, PD3(84) DOWN
        //    PE4(3) MODE_SETUP_N, PE5(4) MODE_REC_N
        let btn_confirm = gpiod.pd0.into_pull_up_input();
        let btn_reject = gpiod.pd1.into_pull_up_input();
        let btn_up = gpiod.pd2.into_pull_up_input();
        let btn_down = gpiod.pd3.into_pull_up_input();
        let mode_setup_n = gpioe.pe4.into_pull_up_input();
        let mode_rec_n = gpioe.pe5.into_pull_up_input();
        let buttons = ButtonInputs::new(btn_confirm, btn_reject, btn_up, btn_down);
        let mode_switch = ModeSwitch::new(mode_setup_n, mode_rec_n);

        // 6. SPI1 FRAM (FM25V10-GTR, 128 KiB):
        //    PB3(89) SCK AF5, PB4(90) MISO AF5, PB5(91) MOSI AF5, PD6(87) FRAM_CS_N
        let spi1_sck = gpiob.pb3.into_alternate::<5>().speed(Speed::VeryHigh);
        let spi1_miso = gpiob.pb4.into_alternate::<5>().speed(Speed::VeryHigh);
        let spi1_mosi = gpiob.pb5.into_alternate::<5>().speed(Speed::VeryHigh);
        let fram_cs = gpiod.pd6.into_push_pull_output();
        let spi1 = dp.SPI1.spi(
            (spi1_sck, spi1_miso, spi1_mosi),
            spi::MODE_0,
            20.MHz(),
            ccdr.peripheral.SPI1,
            &ccdr.clocks,
        );
        let fram = Fm25v10::new(spi1, fram_cs).expect("FRAM CS init");

        // 7. QUADSPI Bank 1 NOR Flash (W25Q64JVSSIQ, 8 MiB):
        //    PB2(36) CLK AF9, PB6(92) BK1_NCS AF10,
        //    PD11(58) BK1_IO0 AF9, PD12(59) BK1_IO1 AF9, PE2(1) BK1_IO2 AF9, PD13(60) BK1_IO3 AF9
        let qspi_clk = gpiob.pb2.into_alternate::<9>().speed(Speed::VeryHigh);
        let _qspi_ncs = gpiob.pb6.into_alternate::<10>().speed(Speed::VeryHigh);
        let qspi_io0 = gpiod.pd11.into_alternate::<9>().speed(Speed::VeryHigh);
        let qspi_io1 = gpiod.pd12.into_alternate::<9>().speed(Speed::VeryHigh);
        let qspi_io2 = gpioe.pe2.into_alternate::<9>().speed(Speed::VeryHigh);
        let qspi_io3 = gpiod.pd13.into_alternate::<9>().speed(Speed::VeryHigh);
        let qspi: Qspi<_> = dp.QUADSPI.bank1(
            (qspi_clk, qspi_io0, qspi_io1, qspi_io2, qspi_io3),
            stm32h7xx_hal::xspi::Config::new(40.MHz()).mode(QspiMode::OneBit),
            &ccdr.clocks,
            ccdr.peripheral.QSPI,
        );
        let nor = W25q64jv::new(qspi).expect("W25Q64JV init");

        // 8. I2C1 Secure Element (ATECC608B-SSHDA-T, 0x60, 400 kHz):
        //    PB8(95) I2C1_SCL AF4 OD, PB9(96) I2C1_SDA AF4 OD
        let i2c1_scl = gpiob.pb8.into_alternate_open_drain::<4>();
        let i2c1_sda = gpiob.pb9.into_alternate_open_drain::<4>();
        let i2c1 = dp.I2C1.i2c(
            (i2c1_scl, i2c1_sda),
            400.kHz(),
            ccdr.peripheral.I2C1,
            &ccdr.clocks,
        );
        let se = Atecc608b::new(i2c1);

        // 9. SPI4 2.0" ST7789 240x320 IPS TFT:
        //    PE12(42) SPI4_SCK AF5, PE13(43) SPI4_MISO AF5, PE14(44) SPI4_MOSI AF5
        //    PE11(41) LCD_CS_N, PE10(40) LCD_DC, PE8(38) LCD_RST_N, PE9(39) LCD_BL_PWM
        let spi4_sck = gpioe.pe12.into_alternate::<5>().speed(Speed::VeryHigh);
        let spi4_miso = gpioe.pe13.into_alternate::<5>().speed(Speed::VeryHigh);
        let spi4_mosi = gpioe.pe14.into_alternate::<5>().speed(Speed::VeryHigh);
        let lcd_cs = gpioe.pe11.into_push_pull_output();
        let lcd_dc = gpioe.pe10.into_push_pull_output();
        let lcd_rst = gpioe.pe8.into_push_pull_output();
        let lcd_bl = gpioe.pe9.into_push_pull_output();
        let spi4 = dp.SPI4.spi(
            (spi4_sck, spi4_miso, spi4_mosi),
            spi::MODE_0,
            24.MHz(),
            ccdr.peripheral.SPI4,
            &ccdr.clocks,
        );
        let display = St7789Display::new(spi4, lcd_cs, lcd_dc, lcd_rst, lcd_bl);

        // 10. RMII Ethernet (LAN8720A + HR911105A 1500Vrms MagJack):
        //     PA1(23) REF_CLK AF11, PA2(24) MDIO AF11, PC1(16) MDC AF11, PA7(31) CRS_DV AF11,
        //     PC4(32) RXD0 AF11, PC5(33) RXD1 AF11, PB11(47) TX_EN AF11,
        //     PB12(51) TXD0 AF11, PB13(52) TXD1 AF11, PB10(46) ETH_PHY_NRST
        let mut eth_phy_nrst = gpiob.pb10.into_push_pull_output();
        let _ = eth_phy_nrst.set_low();
        cortex_m::asm::delay(480 * 10_000); // 10 ms PHY hardware reset pulse
        let _ = eth_phy_nrst.set_high();
        cortex_m::asm::delay(480 * 25_000); // 25 ms settle for 50 MHz REF_CLK

        let rmii_ref_clk = gpioa.pa1.into_alternate::<11>().speed(Speed::VeryHigh);
        let rmii_mdio = gpioa.pa2.into_alternate::<11>().speed(Speed::VeryHigh);
        let rmii_mdc = gpioc.pc1.into_alternate::<11>().speed(Speed::VeryHigh);
        let rmii_crs_dv = gpioa.pa7.into_alternate::<11>().speed(Speed::VeryHigh);
        let rmii_rxd0 = gpioc.pc4.into_alternate::<11>().speed(Speed::VeryHigh);
        let rmii_rxd1 = gpioc.pc5.into_alternate::<11>().speed(Speed::VeryHigh);
        let rmii_tx_en = gpiob.pb11.into_alternate::<11>().speed(Speed::VeryHigh);
        let rmii_txd0 = gpiob.pb12.into_alternate::<11>().speed(Speed::VeryHigh);
        let rmii_txd1 = gpiob.pb13.into_alternate::<11>().speed(Speed::VeryHigh);

        let mac_addr = DEFAULT_MAC_ADDR;
        let des_ring = eth_net::take_des_ring();
        let (eth_dma, mut eth_mac) = ethernet::new(
            dp.ETHERNET_MAC,
            dp.ETHERNET_MTL,
            dp.ETHERNET_DMA,
            (
                rmii_ref_clk,
                rmii_mdio,
                rmii_mdc,
                rmii_crs_dv,
                rmii_rxd0,
                rmii_rxd1,
                rmii_tx_en,
                rmii_txd0,
                rmii_txd1,
            ),
            des_ring,
            smoltcp::wire::EthernetAddress(mac_addr),
            ccdr.peripheral.ETH1MAC,
            &ccdr.clocks,
        );
        let eth_phy = Lan8720aPhy::new(ETH_PHY_ADDR);
        eth_phy.init(&mut eth_mac);

        // 11. USB2_OTG_FS (Optional ADuM3160 isolated USB-C):
        //     PA11(70) DM AF10, PA12(71) DP AF10, PA9(68) VBUS_SENS GPIO Input
        let usb_dm = gpioa.pa11.into_alternate::<10>();
        let usb_dp = gpioa.pa12.into_alternate::<10>();
        let usb_vbus_sens = gpioa.pa9.into_floating_input();
        let usb = USB2::new(
            dp.OTG2_HS_GLOBAL,
            dp.OTG2_HS_DEVICE,
            dp.OTG2_HS_PWRCLK,
            usb_dm,
            usb_dp,
            ccdr.peripheral.USB2OTG,
            &ccdr.clocks,
        );
        let usb_bus = UsbBus::new(usb, &mut *core::ptr::addr_of_mut!(USB_EP_MEMORY));

        // 12. Internal Hardware TRNG & VBAT Hardware LSE RTC + Backup SRAM watermark
        let rng = dp.RNG.constrain(ccdr.peripheral.RNG, &ccdr.clocks);
        let trng = HardwareTrng::new(rng);
        let rtc = MonotonicRtc::init_hardware(dp.RTC);

        // 13. Telemetry ADC (PA0 = VIN_ADC_SENS, 1/11 divider) & Bench UART (USART3 PD8/PD9 AF7)
        let vin_adc_pin = gpioa.pa0.into_analog();
        let usart3_tx = gpiod.pd8.into_alternate::<7>();
        let usart3_rx = gpiod.pd9.into_alternate::<7>();
        let bench_uart = dp
            .USART3
            .serial(
                (usart3_tx, usart3_rx),
                115_200.bps(),
                ccdr.peripheral.USART3,
                &ccdr.clocks,
            )
            .expect("USART3 init");

        Self {
            fram,
            nor,
            se,
            display,
            buttons,
            mode_switch,
            indicators,
            eth_dma,
            eth_mac,
            eth_phy,
            eth_phy_nrst,
            usb_bus,
            usb_vbus_sens,
            trng,
            rtc,
            bench_uart,
            vin_adc_pin,
            mac_addr,
        }
    }
}

/// Configure Cortex-M7 MPU Region 0 over D2 SRAM3 (`0x3004_0000`, 32 KiB) as
/// Non-Cacheable / Strongly-Ordered Shareable so Ethernet DMA descriptors & RX/TX
/// rings remain coherent when D-Cache is enabled.
unsafe fn configure_mpu_eth_sram3(mpu: &mut cortex_m::peripheral::MPU) {
    // Disable MPU during configuration
    mpu.ctrl.write(0);
    // Select Region 0
    mpu.rnr.write(0);
    // Base Address = 0x3004_0000 (32 KiB aligned)
    mpu.rbar.write(0x3004_0000);
    // RASR: ENABLE=1, SIZE=14 (2^(14+1) = 32 KiB), AP=0b011 (Full RW),
    //       TEX=0b001, S=1, C=0, B=0 (Normal Non-Cacheable Shareable), XN=1
    let rasr: u32 = (1 << 28) // XN (Execute Never)
        | (0b011 << 24)       // AP: Full Access
        | (0b001 << 19)       // TEX=1 (Normal)
        | (1 << 18)           // S=1 (Shareable)
        | (0 << 17)           // C=0 (Non-cacheable)
        | (0 << 16)           // B=0 (Non-bufferable)
        | (14 << 1)           // SIZE = 32 KiB
        | 1;                  // ENABLE
    mpu.rasr.write(rasr);
    // Enable MPU with PRIVDEFENA=1 (default memory map for all other regions)
    mpu.ctrl.write((1 << 2) | 1);
    cortex_m::asm::dsb();
    cortex_m::asm::isb();
}
