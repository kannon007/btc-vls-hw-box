use alloc::collections::VecDeque;

use crate::hal::SecurityAlarm;

/// Configuration for the out-of-band Chain / Heartbeat Sybil Watchdog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WatchdogConfig {
    /// Expected average block interval in seconds (600s for Bitcoin mainnet).
    pub expected_block_interval_secs: u64,
    /// Maximum elapsed RTC seconds without a new validated block before flagging `ChainStalled`.
    pub stale_block_threshold_secs: u64,
    /// Number of blocks in the rolling window used to estimate effective network hashrate.
    pub hashrate_window_blocks: usize,
    /// Percentage drop in observed block arrival rate triggering `HashrateDrop` alarm (default 25%).
    pub hashrate_drop_alarm_pct: u8,
}

impl Default for WatchdogConfig {
    fn default() -> Self {
        Self {
            expected_block_interval_secs: 600,
            stale_block_threshold_secs: 7200, // 2 hours without any valid block -> Sybil/eclipse alarm
            hashrate_window_blocks: 12,       // ~2 hours rolling window
            hashrate_drop_alarm_pct: 25,      // >= 25% hashrate drop alarm
        }
    }
}

/// Out-of-band Watchdog / Heartbeat Sybil detector.
///
/// Tracks real VBAT RTC timestamps against validated Bitcoin block arrivals (and VLS signed
/// heartbeats) to detect eclipse/Sybil attacks where a compromised host feeds stalled headers or
/// low-difficulty/partitioned chain tips showing a >= 25% effective hashrate drop.
pub struct ChainWatchdog {
    config: WatchdogConfig,
    last_height: u32,
    last_block_rtc_secs: Option<u64>,
    last_block_header_time: u64,
    /// Rolling queue of `(height, rtc_secs_received, header_timestamp)` for rate calculation.
    window: VecDeque<(u32, u64, u64)>,
    last_heartbeat_rtc_secs: Option<u64>,
    last_alarm: Option<SecurityAlarm>,
}

impl ChainWatchdog {
    /// Initialize watchdog with policy thresholds and starting chain height.
    pub fn new(config: WatchdogConfig, initial_height: u32, initial_rtc_secs: u64) -> Self {
        let mut window = VecDeque::with_capacity(config.hashrate_window_blocks + 1);
        window.push_back((initial_height, initial_rtc_secs, initial_rtc_secs));
        Self {
            config,
            last_height: initial_height,
            last_block_rtc_secs: Some(initial_rtc_secs),
            last_block_header_time: initial_rtc_secs,
            window,
            last_heartbeat_rtc_secs: None,
            last_alarm: None,
        }
    }

    /// Record a newly validated block header from `AddBlock` along with current hardware RTC time.
    pub fn on_block_added(
        &mut self,
        height: u32,
        header_time_secs: u64,
        rtc_now_secs: u64,
    ) -> Option<SecurityAlarm> {
        self.last_height = height;
        self.last_block_rtc_secs = Some(rtc_now_secs);
        self.last_block_header_time = header_time_secs;

        self.window.push_back((height, rtc_now_secs, header_time_secs));
        while self.window.len() > self.config.hashrate_window_blocks + 1 {
            self.window.pop_front();
        }
        self.evaluate(rtc_now_secs)
    }

    /// Record a VLS signed heartbeat emission (`GetHeartbeat`).
    pub fn on_heartbeat(&mut self, height: u32, rtc_now_secs: u64) -> Option<SecurityAlarm> {
        self.last_heartbeat_rtc_secs = Some(rtc_now_secs);
        if height > self.last_height {
            self.last_height = height;
        }
        self.evaluate(rtc_now_secs)
    }

    /// Evaluate stalled-block and >= 25% hashrate-drop alarms against hardware VBAT RTC time.
    pub fn evaluate(&mut self, rtc_now_secs: u64) -> Option<SecurityAlarm> {
        // 1. Check hard stall: elapsed RTC time since last validated block exceeds threshold.
        if let Some(last_rtc) = self.last_block_rtc_secs {
            let elapsed = rtc_now_secs.saturating_sub(last_rtc);
            if elapsed >= self.config.stale_block_threshold_secs {
                let alarm = SecurityAlarm::ChainStalled {
                    height: self.last_height,
                    elapsed_secs: elapsed,
                };
                self.last_alarm = Some(alarm.clone());
                return Some(alarm);
            }
        }

        // 2. Check rolling hashrate drop over the configured block window.
        // Observed block rate = blocks / elapsed_secs; expected = blocks / (blocks * expected_interval).
        // Effective hashrate ratio = expected_elapsed / actual_elapsed.
        // Drop % = (1 - expected_elapsed / actual_elapsed) * 100
        //        = ((actual_elapsed - expected_elapsed) * 100) / actual_elapsed.
        if self.window.len() > self.config.hashrate_window_blocks {
            if let (Some(&(h0, rtc0, _)), Some(&(h1, rtc1, _))) =
                (self.window.front(), self.window.back())
            {
                let blocks = h1.saturating_sub(h0) as u64;
                let actual_elapsed = rtc1.saturating_sub(rtc0);
                if blocks > 0 && actual_elapsed > 0 {
                    let expected_elapsed = blocks.saturating_mul(self.config.expected_block_interval_secs);
                    if actual_elapsed > expected_elapsed {
                        let drop_pct = ((actual_elapsed - expected_elapsed)
                            .saturating_mul(100)
                            / actual_elapsed)
                            .min(100) as u8;
                        if drop_pct >= self.config.hashrate_drop_alarm_pct {
                            let alarm = SecurityAlarm::HashrateDrop {
                                height: self.last_height,
                                drop_percent: drop_pct,
                            };
                            self.last_alarm = Some(alarm.clone());
                            return Some(alarm);
                        }
                    }
                }
            }
        }

        self.last_alarm = None;
        None
    }

    /// Return the most recent active alarm, if any.
    pub fn active_alarm(&self) -> Option<&SecurityAlarm> {
        self.last_alarm.as_ref()
    }

    /// Return the last validated block height seen by the watchdog.
    pub fn last_height(&self) -> u32 {
        self.last_height
    }

    /// Return the last validated block header timestamp.
    pub fn last_block_header_time(&self) -> u64 {
        self.last_block_header_time
    }

    /// Return the last RTC timestamp at which a heartbeat was generated.
    pub fn last_heartbeat_rtc_secs(&self) -> Option<u64> {
        self.last_heartbeat_rtc_secs
    }
}
