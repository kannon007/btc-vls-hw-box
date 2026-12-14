//! Hardware signer UI layouts rendered via `embedded-graphics` onto the 2.0" ST7789 IPS TFT.
//!
//! Directly renders `vls_hw_core::hal::{DashboardState, ApprovalPrompt, SecurityAlarm}`:
//! - Screen 1: 24/7 Enforcing Routing Telemetry Dashboard
//! - Screen 2: Physical Confirmation Prompt (On-chain sweep / AnchorSpend / Invoice / Keysend / Policy)
//! - Screen 3: Crimson Security Halt / Anti-Rollback / Sybil Alarm Screen

use core::fmt::Write;
use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::mono_font::ascii::{FONT_6X10, FONT_9X15_BOLD};
use embedded_graphics::mono_font::MonoTextStyle;
use embedded_graphics::pixelcolor::Rgb565;
use embedded_graphics::prelude::*;
use embedded_graphics::primitives::{PrimitiveStyle, Rectangle};
use embedded_graphics::text::Text;
use heapless::String;

use vls_hw_core::hal::{ApprovalPrompt, DashboardState, OperatingMode, SecurityAlarm};

fn mode_label(mode: OperatingMode) -> &'static str {
    match mode {
        OperatingMode::Enforcing => "ENFORCING",
        OperatingMode::Recovery => "RECOVERY",
        OperatingMode::Setup => "SETUP",
        OperatingMode::FaultHalt => "FAULT-HALT",
    }
}

/// Render the 24/7 Enforcing Routing Telemetry Dashboard (`DashboardState`) on 320x240 ST7789.
pub fn render_dashboard<D: DrawTarget<Color = Rgb565>>(
    display: &mut D,
    s: &DashboardState,
    heap_used_kb: u16,
    heap_peak_kb: u16,
) -> Result<(), D::Error> {
    display.clear(Rgb565::new(2, 4, 6))?;

    let header_bg = match s.mode {
        OperatingMode::Enforcing => Rgb565::new(0, 28, 12),
        OperatingMode::Recovery => Rgb565::new(28, 36, 0),
        OperatingMode::Setup => Rgb565::new(4, 24, 28),
        OperatingMode::FaultHalt => Rgb565::new(31, 0, 0),
    };
    Rectangle::new(Point::new(0, 0), Size::new(320, 30))
        .into_styled(PrimitiveStyle::with_fill(header_bg))
        .draw(display)?;

    let title_style = MonoTextStyle::new(&FONT_9X15_BOLD, Rgb565::WHITE);
    let label_style = MonoTextStyle::new(&FONT_6X10, Rgb565::new(20, 44, 24));
    let val_style = MonoTextStyle::new(&FONT_9X15_BOLD, Rgb565::new(28, 60, 28));
    let warn_style = MonoTextStyle::new(&FONT_6X10, Rgb565::new(31, 48, 0));

    let mut hdr: String<48> = String::new();
    let _ = write!(hdr, "VLS BOX [{}] #{}", mode_label(s.mode), s.chain_height);
    Text::new(&hdr, Point::new(8, 20), title_style).draw(display)?;

    let mut line: String<64> = String::new();
    let _ = write!(
        line,
        "CH: {}   CLAIM: {} sat",
        s.channel_count, s.claimable_sats
    );
    Text::new(&line, Point::new(10, 56), val_style).draw(display)?;

    line.clear();
    let _ = write!(
        line,
        "HTLC OUT: {} ({}s)  IN: {} ({}s)",
        s.offered_htlc_count, s.offered_htlc_sats, s.received_htlc_count, s.received_htlc_sats
    );
    Text::new(&line, Point::new(10, 82), label_style).draw(display)?;

    line.clear();
    let _ = write!(
        line,
        "FRAM GEN: {}  HOT: {} / {} B",
        s.generation, s.fram_used_bytes, s.fram_capacity_bytes
    );
    Text::new(&line, Point::new(10, 108), label_style).draw(display)?;

    // FRAM utilization bar
    Rectangle::new(Point::new(10, 118), Size::new(300, 12))
        .into_styled(PrimitiveStyle::with_stroke(Rgb565::WHITE, 1))
        .draw(display)?;
    if s.fram_capacity_bytes > 0 {
        let fill_w = (core::cmp::min(s.fram_used_bytes, s.fram_capacity_bytes) * 296
            / s.fram_capacity_bytes) as u32;
        if fill_w > 0 {
            Rectangle::new(Point::new(12, 120), Size::new(fill_w, 8))
                .into_styled(PrimitiveStyle::with_fill(Rgb565::new(0, 48, 16)))
                .draw(display)?;
        }
    }

    line.clear();
    let _ = write!(
        line,
        "HEAP: {} KB (PEAK {} KB / 696 KB)",
        heap_used_kb, heap_peak_kb
    );
    Text::new(&line, Point::new(10, 152), label_style).draw(display)?;

    line.clear();
    let trunc_last = truncate_chars(&s.last_action, 38);
    let _ = write!(line, "LAST: {}", trunc_last);
    Text::new(&line, Point::new(10, 174), label_style).draw(display)?;

    if let Some(ref alarm) = s.active_alarm {
        line.clear();
        match alarm {
            SecurityAlarm::ChainStalled { height, elapsed_secs } => {
                let _ = write!(line, "SYBIL WARN: STALLED #{} ({}s)", height, elapsed_secs);
            }
            SecurityAlarm::HashrateDrop { height, drop_percent } => {
                let _ = write!(line, "SYBIL WARN: HASHRATE -{}% #{}", drop_percent, height);
            }
            SecurityAlarm::OracleStale { height } => {
                let _ = write!(line, "TXOO WARN: ORACLE STALE #{}", height);
            }
            _ => {
                let _ = write!(line, "CRITICAL SECURITY ALARM ACTIVE");
            }
        }
        Text::new(&line, Point::new(10, 198), warn_style).draw(display)?;
    } else {
        Text::new("TXOO / HEARTBEAT: OK (24/7 ENFORCING)", Point::new(10, 198), label_style)
            .draw(display)?;
    }

    Rectangle::new(Point::new(0, 214), Size::new(320, 26))
        .into_styled(PrimitiveStyle::with_fill(Rgb565::new(4, 8, 12)))
        .draw(display)?;
    Text::new("ETH:7700 NOISE-XK | USB:COBS | NO TOUCH", Point::new(10, 231), label_style)
        .draw(display)?;

    Ok(())
}

/// Render physical-presence approval prompt (`ApprovalPrompt`) with `[CONFIRM]` / `[REJECT]` bar.
pub fn render_approval_prompt<D: DrawTarget<Color = Rgb565>>(
    display: &mut D,
    prompt: &ApprovalPrompt,
) -> Result<(), D::Error> {
    display.clear(Rgb565::new(4, 2, 0))?;

    Rectangle::new(Point::new(0, 0), Size::new(320, 32))
        .into_styled(PrimitiveStyle::with_fill(Rgb565::new(31, 40, 0)))
        .draw(display)?;

    let hdr_style = MonoTextStyle::new(&FONT_9X15_BOLD, Rgb565::BLACK);
    let bold_white = MonoTextStyle::new(&FONT_9X15_BOLD, Rgb565::WHITE);
    let body_style = MonoTextStyle::new(&FONT_6X10, Rgb565::new(30, 58, 26));

    Text::new("PHYSICAL CONFIRM REQUIRED", Point::new(14, 22), hdr_style).draw(display)?;

    let mut line: String<64> = String::new();
    match prompt {
        ApprovalPrompt::OnchainSpend { mode, outputs, fee_sats, timeout_secs } => {
            let _ = write!(line, "ON-CHAIN SWEEP [{}]", mode_label(*mode));
            Text::new(&line, Point::new(10, 54), bold_white).draw(display)?;
            if let Some(first) = outputs.first() {
                line.clear();
                let _ = write!(line, "AMT: {} sat (fee {} sat)", first.amount_sats, fee_sats);
                Text::new(&line, Point::new(10, 80), bold_white).draw(display)?;
                draw_wrapped_str(display, &first.address, 10, 106, body_style)?;
            }
            line.clear();
            let _ = write!(line, "OUTPUTS: {} | TIMEOUT: {}s", outputs.len(), timeout_secs);
            Text::new(&line, Point::new(10, 184), body_style).draw(display)?;
        }
        ApprovalPrompt::AnchorSpend { mode, dbid, outputs, fee_sats, timeout_secs } => {
            let _ = write!(line, "ANCHOR SPEND dbid={} [{}]", dbid, mode_label(*mode));
            Text::new(&line, Point::new(10, 54), bold_white).draw(display)?;
            line.clear();
            let _ = write!(line, "CPFP FEE: {} sat (outs={})", fee_sats, outputs.len());
            Text::new(&line, Point::new(10, 82), bold_white).draw(display)?;
            if let Some(first) = outputs.first() {
                draw_wrapped_str(display, &first.address, 10, 108, body_style)?;
            }
            line.clear();
            let _ = write!(line, "TIMEOUT: {}s (FAIL-CLOSED)", timeout_secs);
            Text::new(&line, Point::new(10, 184), body_style).draw(display)?;
        }
        ApprovalPrompt::Invoice { amount_msat, payee_hex, description, timeout_secs, .. } => {
            Text::new("HIGH-VALUE INVOICE", Point::new(10, 54), bold_white).draw(display)?;
            line.clear();
            let _ = write!(line, "AMT: {} sat ({} msat)", amount_msat / 1000, amount_msat);
            Text::new(&line, Point::new(10, 80), bold_white).draw(display)?;
            draw_wrapped_str(display, payee_hex, 10, 104, body_style)?;
            draw_wrapped_str(display, description, 10, 144, body_style)?;
            line.clear();
            let _ = write!(line, "TIMEOUT: {}s", timeout_secs);
            Text::new(&line, Point::new(10, 184), body_style).draw(display)?;
        }
        ApprovalPrompt::Keysend { amount_msat, payment_hash_hex, timeout_secs } => {
            Text::new("HIGH-VALUE KEYSEND", Point::new(10, 54), bold_white).draw(display)?;
            line.clear();
            let _ = write!(line, "AMT: {} sat", amount_msat / 1000);
            Text::new(&line, Point::new(10, 80), bold_white).draw(display)?;
            draw_wrapped_str(display, payment_hash_hex, 10, 108, body_style)?;
            line.clear();
            let _ = write!(line, "TIMEOUT: {}s", timeout_secs);
            Text::new(&line, Point::new(10, 184), body_style).draw(display)?;
        }
        ApprovalPrompt::PolicyChange { summary, timeout_secs } => {
            Text::new("POLICY / ALLOWLIST CHANGE", Point::new(10, 54), bold_white).draw(display)?;
            draw_wrapped_str(display, summary, 10, 86, body_style)?;
            line.clear();
            let _ = write!(line, "TIMEOUT: {}s", timeout_secs);
            Text::new(&line, Point::new(10, 184), body_style).draw(display)?;
        }
    }

    Rectangle::new(Point::new(0, 208), Size::new(160, 32))
        .into_styled(PrimitiveStyle::with_fill(Rgb565::new(0, 36, 8)))
        .draw(display)?;
    Rectangle::new(Point::new(160, 208), Size::new(160, 32))
        .into_styled(PrimitiveStyle::with_fill(Rgb565::new(28, 4, 4)))
        .draw(display)?;
    Text::new("[CONFIRM]", Point::new(34, 229), bold_white).draw(display)?;
    Text::new("[REJECT]", Point::new(202, 229), bold_white).draw(display)?;

    Ok(())
}

/// Render high-visibility crimson Security Alarm / Anti-Rollback Halt screen (`SecurityAlarm`).
pub fn render_alarm<D: DrawTarget<Color = Rgb565>>(
    display: &mut D,
    alarm: &SecurityAlarm,
) -> Result<(), D::Error> {
    display.clear(Rgb565::new(18, 0, 0))?;

    Rectangle::new(Point::new(0, 0), Size::new(320, 36))
        .into_styled(PrimitiveStyle::with_fill(Rgb565::new(31, 0, 0)))
        .draw(display)?;

    let title_style = MonoTextStyle::new(&FONT_9X15_BOLD, Rgb565::WHITE);
    let body_style = MonoTextStyle::new(&FONT_6X10, Rgb565::WHITE);

    let mut line: String<64> = String::new();
    match alarm {
        SecurityAlarm::RollbackDetected { stored_gen, se_counter } => {
            Text::new("SECURITY HALT: ROLLBACK!", Point::new(10, 24), title_style).draw(display)?;
            Text::new("FRAM / NOR ROLLBACK DETECTED", Point::new(10, 64), title_style)
                .draw(display)?;
            let _ = write!(line, "FRAM GEN: {} < SE COUNTER: {}", stored_gen, se_counter);
            Text::new(&line, Point::new(10, 96), body_style).draw(display)?;
        }
        SecurityAlarm::TamperDetected { reason } => {
            Text::new("SECURITY HALT: TAMPER!", Point::new(10, 24), title_style).draw(display)?;
            draw_wrapped_str(display, reason, 10, 68, body_style)?;
        }
        SecurityAlarm::ChainStalled { height, elapsed_secs } => {
            Text::new("SYBIL ALARM: CHAIN STALLED", Point::new(10, 24), title_style)
                .draw(display)?;
            let _ = write!(line, "HEIGHT #{} STALLED FOR {}s", height, elapsed_secs);
            Text::new(&line, Point::new(10, 74), body_style).draw(display)?;
        }
        SecurityAlarm::HashrateDrop { height, drop_percent } => {
            Text::new("SYBIL ALARM: HASHRATE DROP", Point::new(10, 24), title_style)
                .draw(display)?;
            let _ = write!(line, "HEIGHT #{}: -{}% EFFECTIVE RATE", height, drop_percent);
            Text::new(&line, Point::new(10, 74), body_style).draw(display)?;
        }
        SecurityAlarm::OracleStale { height } => {
            Text::new("TXOO ALARM: ORACLE STALE", Point::new(10, 24), title_style).draw(display)?;
            let _ = write!(line, "NO VALID UTXO PROOF AT #{}", height);
            Text::new(&line, Point::new(10, 74), body_style).draw(display)?;
        }
    }

    Text::new("SIGNING LOCKED UNTIL OPERATOR AUDIT.", Point::new(10, 198), body_style)
        .draw(display)?;
    Ok(())
}

/// UTF-8 char-boundary-safe prefix truncation (never panics on multi-byte UTF-8 input!).
fn truncate_chars(text: &str, max_chars: usize) -> &str {
    match text.char_indices().nth(max_chars) {
        Some((byte_idx, _)) => &text[..byte_idx],
        None => text,
    }
}

/// UTF-8 char-boundary-safe split at `max_chars` characters.
fn split_at_chars(text: &str, max_chars: usize) -> (&str, &str) {
    match text.char_indices().nth(max_chars) {
        Some((byte_idx, _)) => (&text[..byte_idx], &text[byte_idx..]),
        None => (text, ""),
    }
}

fn draw_wrapped_str<D: DrawTarget<Color = Rgb565>>(
    display: &mut D,
    text: &str,
    x: i32,
    y: i32,
    style: MonoTextStyle<'_, Rgb565>,
) -> Result<(), D::Error> {
    let (line1, rest) = split_at_chars(text, 48);
    Text::new(line1, Point::new(x, y), style).draw(display)?;
    if !rest.is_empty() {
        let line2 = truncate_chars(rest, 48);
        Text::new(line2, Point::new(x, y + 14), style).draw(display)?;
    }
    Ok(())
}
