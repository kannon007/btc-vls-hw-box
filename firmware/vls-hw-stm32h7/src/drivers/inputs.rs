//! Physical user inputs (4 mechanical buttons + 3-position SP3T hardware Mode Switch)
//! and physical status outputs (Bi-color Red/Green LED + Piezo Buzzer alarm).
//!
//! All buttons and SP3T mode switch pins are active-low with internal pull-ups plus
//! external hardware RC debounce (10k / 100nF) and ESD diodes.

use embedded_hal::digital::v2::{InputPin, OutputPin};
use vls_hw_core::hal::{ButtonEvent, OperatingMode};

/// Debounce threshold in consecutive 1 ms samples (~20 ms).
const DEBOUNCE_TICKS: u8 = 20;

#[derive(Default)]
struct Debouncer {
    counter: u8,
    latched: bool,
}

impl Debouncer {
    fn sample(&mut self, pressed: bool) -> bool {
        if pressed {
            if self.counter < DEBOUNCE_TICKS {
                self.counter += 1;
            }
            if self.counter >= DEBOUNCE_TICKS && !self.latched {
                self.latched = true;
                return true;
            }
        } else {
            self.counter = 0;
            self.latched = false;
        }
        false
    }
}

/// 4 mechanical tactile switches (`PD0`=CONFIRM, `PD1`=REJECT, `PD2`=UP, `PD3`=DOWN, EXTI0..3).
pub struct ButtonInputs<BC, BR, BU, BD> {
    btn_confirm: BC,
    btn_reject: BR,
    btn_up: BU,
    btn_down: BD,
    db_confirm: Debouncer,
    db_reject: Debouncer,
    db_up: Debouncer,
    db_down: Debouncer,
}

impl<BC, BR, BU, BD> ButtonInputs<BC, BR, BU, BD>
where
    BC: InputPin,
    BR: InputPin,
    BU: InputPin,
    BD: InputPin,
{
    pub fn new(btn_confirm: BC, btn_reject: BR, btn_up: BU, btn_down: BD) -> Self {
        Self {
            btn_confirm,
            btn_reject,
            btn_up,
            btn_down,
            db_confirm: Debouncer::default(),
            db_reject: Debouncer::default(),
            db_up: Debouncer::default(),
            db_down: Debouncer::default(),
        }
    }

    /// Sample all 4 buttons once. Physical `Reject` takes hard fail-safe priority over `Confirm`.
    pub fn sample_once(&mut self) -> Option<ButtonEvent> {
        let reject = self.db_reject.sample(self.btn_reject.is_low().unwrap_or(false));
        let confirm = self.db_confirm.sample(self.btn_confirm.is_low().unwrap_or(false));
        let up = self.db_up.sample(self.btn_up.is_low().unwrap_or(false));
        let down = self.db_down.sample(self.btn_down.is_low().unwrap_or(false));

        if reject {
            Some(ButtonEvent::Reject)
        } else if confirm {
            Some(ButtonEvent::Confirm)
        } else if up {
            Some(ButtonEvent::Up)
        } else if down {
            Some(ButtonEvent::Down)
        } else {
            None
        }
    }
}

/// 3-position SP3T hardware mode lock switch (`PE4`=MODE_SETUP_N, `PE5`=MODE_REC_N, EXTI4..5).
///
/// Canonical truth table matching `hardware/PINOUT_AND_POWER.md` `(MODE_REC_N, MODE_SETUP_N)`:
/// - `(1, 1)` => `OperatingMode::Enforcing` (fail-safe default)
/// - `(1, 0)` => `OperatingMode::Setup`
/// - `(0, 1)` => `OperatingMode::Recovery`
/// - `(0, 0)` => `OperatingMode::FaultHalt` (tamper/short -> halt signing immediately!)
pub struct ModeSwitch<MS, MR> {
    mode_setup_n: MS,
    mode_rec_n: MR,
}

impl<MS, MR> ModeSwitch<MS, MR>
where
    MS: InputPin,
    MR: InputPin,
{
    pub fn new(mode_setup_n: MS, mode_rec_n: MR) -> Self {
        Self {
            mode_setup_n,
            mode_rec_n,
        }
    }

    pub fn read_mode(&mut self) -> OperatingMode {
        let rec_high = self.mode_rec_n.is_high().unwrap_or(true);
        let setup_high = self.mode_setup_n.is_high().unwrap_or(true);
        OperatingMode::from_active_low_pins(rec_high, setup_high)
    }
}

/// Bi-color status LED (`PC6` Green, `PC7` Red) and Piezo Buzzer (`PC8`).
pub struct StatusIndicators<LG, LR, BZ> {
    led_green: LG,
    led_red: LR,
    buzzer: BZ,
}

impl<LG, LR, BZ> StatusIndicators<LG, LR, BZ>
where
    LG: OutputPin,
    LR: OutputPin,
    BZ: OutputPin,
{
    pub fn new(led_green: LG, led_red: LR, buzzer: BZ) -> Self {
        let mut s = Self {
            led_green,
            led_red,
            buzzer,
        };
        s.set_idle_ok();
        s
    }

    pub fn set_idle_ok(&mut self) {
        let _ = self.led_green.set_high();
        let _ = self.led_red.set_low();
        let _ = self.buzzer.set_low();
    }

    pub fn set_awaiting_approval(&mut self) {
        let _ = self.led_green.set_high();
        let _ = self.led_red.set_high();
        self.beep_short();
    }

    /// Drive Red alarm LED and, when `buzzer_on == true`, emit audible 2.7 kHz AC piezo bursts
    /// onto passive `MLT-7525` (`PC8`). Never leaves `PC8` driven DC HIGH (protects coil/NMOS).
    pub fn set_security_alarm(&mut self, buzzer_on: bool) {
        let _ = self.led_green.set_low();
        let _ = self.led_red.set_high();
        let _ = self.buzzer.set_low();
        if buzzer_on {
            self.emit_alarm_bursts();
        }
    }

    /// Drive a 2.7 kHz square wave for `duration_ms` onto `PC8`, always ending LOW.
    fn drive_piezo_2700hz(&mut self, duration_ms: u32) {
        // 2.7 kHz -> ~2.7 cycles per ms, half-period ~185 us (~88,800 cycles at 480 MHz)
        let cycles = duration_ms.saturating_mul(27) / 10;
        for _ in 0..cycles {
            let _ = self.buzzer.set_high();
            cortex_m::asm::delay(480 * 185);
            let _ = self.buzzer.set_low();
            cortex_m::asm::delay(480 * 185);
        }
        let _ = self.buzzer.set_low();
    }

    /// Emit 3 distinct 120 ms audible 2.7 kHz piezo alarm bursts (leaving `PC8` LOW at rest).
    pub fn emit_alarm_bursts(&mut self) {
        for _ in 0..3 {
            self.drive_piezo_2700hz(120);
            cortex_m::asm::delay(480 * 80_000); // 80 ms inter-burst silence
        }
        let _ = self.buzzer.set_low();
    }

    /// Short 35 ms 2.7 kHz confirmation/attention chime on passive `MLT-7525` (`PC8`).
    pub fn beep_short(&mut self) {
        self.drive_piezo_2700hz(35);
    }
}
