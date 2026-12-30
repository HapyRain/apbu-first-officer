use crate::detectors::BACKUP_GPWS_EXTREME_VS_MPS;
use crate::model::DomainEvent;
use crate::snapshot::{FlightFlags, FlightPhase, GameSnapshot};

/// 低空进近下沉率提醒：对齐真实着陆区间（排除 < -22 m/s 坠毁俯冲，交给 GPWS）。
const DESCENT_MIN_ALT_M: f32 = 15.0;
const DESCENT_MAX_ALT_M: f32 = 160.0;
const DESCENT_VS_MPS: f32 = -6.0;
const DESCENT_CRASH_VS_MPS: f32 = -22.0;

/// 拉平提示：只在真正贴近跑道/地面的最后几米触发一次。
const FLARE_MIN_ALT_M: f32 = 2.0;
const FLARE_MAX_ALT_M: f32 = 20.0;
const FLARE_VS_MPS: f32 = -6.5;
const FLARE_PITCH_DEG: f32 = -8.0;
const FLARE_PITCH_VS_MPS: f32 = -3.5;

/// 兜底俯冲告警（仅在“没在降落姿态”或极端垂直俯冲时使用）。
const BACKUP_GPWS_MAX_ALT_M: f32 = 260.0;
const BACKUP_GPWS_MIN_ALT_M: f32 = 3.0;
const BACKUP_GPWS_VS_MPS: f32 = -32.0;
const BACKUP_GPWS_DEBOUNCE_LIVE_MS: u64 = 600;
const BACKUP_GPWS_DEBOUNCE_REPLAY_MS: u64 = 300;

/// 进近 / 着陆教练 + 兜底俯冲 GPWS 检测。
///
/// 设计原则（真机试飞反馈后重调）：
/// - 进近阶段默认玩家是在**正常降落**：起落架 + 襟翼已放下的最后低空段绝不再喊“近地/拉起”，
///   把“立即拉起”留给真正的俯冲（未放襟翼/起落架的俯冲，或 VS < -48 m/s 的极端下坠）。
/// - 正常下降只在“低空 + 明显过快”时提醒**一次**（40–150 m 且 VS < -16 m/s）。
/// - 拉平提示只在 2–20 m 且下降率偏大 / 机头下俯时提醒**一次**，不再每 10 秒重复。
/// - 触地后到滑跑停稳之间不再输出进近类提示（只留触地评价与到达提示）。
#[derive(Debug, Default)]
pub struct ApproachCoach {
    prev_phase: Option<FlightPhase>,
    prev_airborne: bool,
    last_airborne_vs: f32,
    last_airborne_pitch: f32,
    last_airborne_roll: f32,
    last_airborne_speed: f32,

    // Per-approach latches / timers
    approach_entered_latched: bool,
    gear_missing_since_ms: Option<u64>,
    last_gear_emit_ms: Option<u64>,
    flaps_missing_since_ms: Option<u64>,
    flaps_latched: bool,
    belt_off_since_ms: Option<u64>,
    belt_latched: bool,
    descent_fast_since_ms: Option<u64>,
    descent_latched: bool,
    flare_since_ms: Option<u64>,
    flare_latched: bool,
    bank_steep_since_ms: Option<u64>,
    last_bank_ms: Option<u64>,
    backup_gpws_since_ms: Option<u64>,
    backup_gpws_active: bool,
    last_backup_gpws_ms: Option<u64>,
    touchdown_latched: bool,
    landed_latched: bool,
}

impl ApproachCoach {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset_world(&mut self) {
        *self = Self::default();
    }

    pub fn reset_flight(&mut self) {
        *self = Self::default();
    }

    /// Updates approach coaching in live mode (`is_replay = false`).
    pub fn update(&mut self, snap: &GameSnapshot, _dt_ms: u64, out: &mut Vec<DomainEvent>) {
        self.update_with_replay(snap, false, out);
    }

    /// Updates approach coaching with an explicit replay flag for debounce selection.
    pub fn update_with_replay(
        &mut self,
        snap: &GameSnapshot,
        is_replay: bool,
        out: &mut Vec<DomainEvent>,
    ) {
        self.update_with_context(snap, is_replay, true, out);
    }

    /// Role-aware approach update so Standby never burns cockpit coaching latches while backup
    /// GPWS, touchdown, and full-stop tracking remain active.
    pub fn update_with_context(
        &mut self,
        snap: &GameSnapshot,
        is_replay: bool,
        is_cockpit: bool,
        out: &mut Vec<DomainEvent>,
    ) {
        let now_ms = snap.captured_at_ms;
        let Some(f) = snap.flight else {
            // Preserve prev_phase / prev_airborne so a missing Plane frame cannot swallow ApproachEntered.
            return;
        };

        let airborne = f.flags.contains(FlightFlags::AIRBORNE);
        let crashed = f.flags.contains(FlightFlags::CRASHED);

        // Reset per-approach latches on a go-around (Approach -> Cruise).
        if self.prev_phase == Some(FlightPhase::Approach) && snap.phase == FlightPhase::Cruise {
            self.approach_entered_latched = false;
            self.flaps_latched = false;
            self.belt_latched = false;
            self.descent_latched = false;
            self.flare_latched = false;
            self.last_gear_emit_ms = None;
            self.last_bank_ms = None;
            self.last_backup_gpws_ms = None;
            self.touchdown_latched = false;
        }

        // Cruise -> Approach transition (require prior phase so mid-flight attach stays quiet)
        if self.prev_phase.is_some()
            && is_cockpit
            && snap.phase == FlightPhase::Approach
            && self.prev_phase != Some(FlightPhase::Approach)
            && !self.approach_entered_latched
        {
            self.approach_entered_latched = true;
            out.push(DomainEvent::ApproachEntered {
                rem_m: f.rem_m(),
                alt: f.alt,
            });
        }

        // Touchdown detection (Airborne 1 -> 0 in Approach or Landed && !Crashed && !Ditched)
        if self.prev_airborne
            && !airborne
            && matches!(snap.phase, FlightPhase::Approach | FlightPhase::Landed)
            && !crashed
            && !f.flags.contains(FlightFlags::DITCHED)
            && !self.touchdown_latched
        {
            self.touchdown_latched = true;
            out.push(DomainEvent::Touchdown {
                smooth: f.flags.contains(FlightFlags::SMOOTH),
                speed: self.last_airborne_speed,
                last_vs: self.last_airborne_vs,
                pitch: self.last_airborne_pitch,
                roll: self.last_airborne_roll,
            });
        }

        // Full stop detection (require prior phase so mid-flight attach on ramp never fires)
        if self.prev_phase.is_some()
            && snap.phase == FlightPhase::Landed
            && self.prev_phase != Some(FlightPhase::Landed)
            && !self.landed_latched
        {
            self.landed_latched = true;
            out.push(DomainEvent::LandedStopped);
        }

        if airborne {
            self.last_airborne_vs = f.vs;
            self.last_airborne_pitch = f.pitch;
            self.last_airborne_roll = f.roll;
            self.last_airborne_speed = f.speed;
        }

        // Active Approach coaching（仅空中、非坠毁时）
        if snap.phase == FlightPhase::Approach && airborne && !crashed {
            let gear = f.flags.contains(FlightFlags::GEAR);
            let flaps = f.flags.contains(FlightFlags::FLAPS);
            let belt = f.flags.contains(FlightFlags::BELT);
            let replay = is_replay;
            let landing_config = gear && flaps;

            // 0. 兜底俯冲 GPWS：只在“明显不是在降落”的俯冲时兜底。
            //    - 未同时放起落架+襟翼：VS < -32 m/s 且高度 < 260 m，持续 0.6 s（回放 0.3 s）；
            //    - 已放起落架+襟翼（正在降落）：只有 VS < -48 m/s 的极端下坠才报。
            //    - 游戏自带 bGpws 已亮时交给 SystemsTracker，不重复报。
            let dive = f.alt > BACKUP_GPWS_MIN_ALT_M
                && f.alt < BACKUP_GPWS_MAX_ALT_M
                && f.vs < BACKUP_GPWS_VS_MPS
                && (!landing_config || f.vs < BACKUP_GPWS_EXTREME_VS_MPS);
            if dive && !f.flags.contains(FlightFlags::GPWS) {
                let since = *self.backup_gpws_since_ms.get_or_insert(now_ms);
                let debounce = if replay {
                    BACKUP_GPWS_DEBOUNCE_REPLAY_MS
                } else {
                    BACKUP_GPWS_DEBOUNCE_LIVE_MS
                };
                if !self.backup_gpws_active
                    && now_ms.saturating_sub(since) >= debounce
                    && self
                        .last_backup_gpws_ms
                        .is_none_or(|t| now_ms.saturating_sub(t) >= 8_000)
                {
                    self.backup_gpws_active = true;
                    self.last_backup_gpws_ms = Some(now_ms);
                    out.push(DomainEvent::GpwsActive {
                        alt: f.alt,
                        vs: f.vs,
                    });
                }
            } else {
                self.backup_gpws_since_ms = None;
                self.backup_gpws_active = false;
            }

            // 1. ApproachGearMissing (Alt < 300 m && !GEAR for >= 1.0 s, cd 15 s)
            if is_cockpit && f.alt < 300.0 && !gear {
                let since = *self.gear_missing_since_ms.get_or_insert(now_ms);
                if now_ms.saturating_sub(since) >= 1_000
                    && self
                        .last_gear_emit_ms
                        .is_none_or(|t| now_ms.saturating_sub(t) >= 15_000)
                {
                    self.last_gear_emit_ms = Some(now_ms);
                    out.push(DomainEvent::ApproachGearMissing { alt: f.alt });
                }
            } else {
                self.gear_missing_since_ms = None;
            }

            // 2. ApproachFlapsMissing (Alt < 220 m && GEAR && !FLAPS for >= 2.0 s, once)
            if is_cockpit && f.alt < 220.0 && gear && !flaps && !self.flaps_latched {
                let since = *self.flaps_missing_since_ms.get_or_insert(now_ms);
                if now_ms.saturating_sub(since) >= 2_000 {
                    self.flaps_latched = true;
                    out.push(DomainEvent::ApproachFlapsMissing { alt: f.alt });
                }
            } else {
                self.flaps_missing_since_ms = None;
            }

            // 3. ApproachBeltSignOff (Alt < 350 m && !BELT for >= 3.0 s, once)
            if is_cockpit && f.alt < 350.0 && !belt && !self.belt_latched {
                let since = *self.belt_off_since_ms.get_or_insert(now_ms);
                if now_ms.saturating_sub(since) >= 3_000 {
                    self.belt_latched = true;
                    out.push(DomainEvent::ApproachBeltSignOff { alt: f.alt });
                }
            } else {
                self.belt_off_since_ms = None;
            }

            // 4. DescentTooFast：末段进近（15–160 m、已放轮）且 VS ∈ (-22, -6.0] m/s，每次进近提醒一次。
            let too_fast = is_cockpit
                && gear
                && (DESCENT_MIN_ALT_M..=DESCENT_MAX_ALT_M).contains(&f.alt)
                && f.vs <= DESCENT_VS_MPS
                && f.vs > DESCENT_CRASH_VS_MPS;
            if too_fast && !self.descent_latched {
                let since = *self.descent_fast_since_ms.get_or_insert(now_ms);
                let debounce = if replay { 500 } else { 900 };
                if now_ms.saturating_sub(since) >= debounce {
                    self.descent_latched = true;
                    out.push(DomainEvent::ApproachDescentTooFast {
                        alt: f.alt,
                        vs: f.vs,
                    });
                }
            } else if !too_fast {
                self.descent_fast_since_ms = None;
            }

            // 5. Flare cue：贴近地面的最后几米（2–20 m），下降率偏大或机头下俯时才提示一次。
            let flare = is_cockpit
                && (FLARE_MIN_ALT_M..FLARE_MAX_ALT_M).contains(&f.alt)
                && (f.vs < FLARE_VS_MPS
                    || (f.pitch < FLARE_PITCH_DEG && f.vs < FLARE_PITCH_VS_MPS));
            if flare && !self.flare_latched {
                let since = *self.flare_since_ms.get_or_insert(now_ms);
                let debounce = if replay { 250 } else { 500 };
                if now_ms.saturating_sub(since) >= debounce {
                    self.flare_latched = true;
                    out.push(DomainEvent::ApproachFlareRequired {
                        alt: f.alt,
                        vs: f.vs,
                    });
                }
            } else if !flare {
                self.flare_since_ms = None;
            }

            // 6. Bank too steep (Alt < 120 m && |Roll| > 20 deg for >= 1.2 s, cd 12 s)
            if is_cockpit && f.alt < 120.0 && f.roll.abs() > 20.0 {
                let since = *self.bank_steep_since_ms.get_or_insert(now_ms);
                if now_ms.saturating_sub(since) >= 1_200
                    && self
                        .last_bank_ms
                        .is_none_or(|t| now_ms.saturating_sub(t) >= 12_000)
                {
                    self.last_bank_ms = Some(now_ms);
                    out.push(DomainEvent::ApproachBankTooSteep {
                        alt: f.alt,
                        roll: f.roll,
                    });
                }
            } else {
                self.bank_steep_since_ms = None;
            }
        } else {
            self.gear_missing_since_ms = None;
            self.flaps_missing_since_ms = None;
            self.belt_off_since_ms = None;
            self.descent_fast_since_ms = None;
            self.flare_since_ms = None;
            self.bank_steep_since_ms = None;
            self.backup_gpws_since_ms = None;
            self.backup_gpws_active = false;
        }

        self.prev_phase = Some(snap.phase);
        self.prev_airborne = airborne;
    }
}
