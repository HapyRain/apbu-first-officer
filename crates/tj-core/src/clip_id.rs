use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::model::{GuidanceCategory, GuidanceTier, Priority};

/// Canonical voice clip identifier (107 variants) shared 1:1 across
/// `tj-core`, `tj-audio`, `tj-voicegen`, and voicepack `manifest.toml` files.
///
/// Priority distribution: `P0 = 17`, `P1 = 19`, `P2 = 35`, `P3 = 36` (total `107`).
/// Standby-allowed: `27` (15 unconditional P0 + 2 crash-gated P0 + 5 AirborneDoorOpen* +
/// 2 PowerTrip* + 2 IcingWarning* + 1 HullLowWarning).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum ClipId {
    SeatEnteredPilot = 0,
    SeatEnteredCopilot,
    SeatLeftStandby,
    AuditionSample,
    PreTakeoffDoorMain,
    PreTakeoffDoorExitL,
    PreTakeoffDoorExitR,
    PreTakeoffDoorsMulti,
    PreTakeoffRampDown,
    PreTakeoffBeltSign,
    PreTakeoffPaxUnbuckledSummary,
    #[serde(rename = "pre_takeoff_pax_seat_1")]
    PreTakeoffPaxSeat1,
    #[serde(rename = "pre_takeoff_pax_seat_2")]
    PreTakeoffPaxSeat2,
    #[serde(rename = "pre_takeoff_pax_seat_3")]
    PreTakeoffPaxSeat3,
    #[serde(rename = "pre_takeoff_pax_seat_4")]
    PreTakeoffPaxSeat4,
    #[serde(rename = "pre_takeoff_pax_seat_5")]
    PreTakeoffPaxSeat5,
    #[serde(rename = "pre_takeoff_pax_seat_6")]
    PreTakeoffPaxSeat6,
    #[serde(rename = "pre_takeoff_pax_seat_7")]
    PreTakeoffPaxSeat7,
    #[serde(rename = "pre_takeoff_pax_seat_8")]
    PreTakeoffPaxSeat8,
    #[serde(rename = "pre_takeoff_pax_seat_9")]
    PreTakeoffPaxSeat9,
    #[serde(rename = "pre_takeoff_pax_seat_10")]
    PreTakeoffPaxSeat10,
    PreTakeoffReady,
    TakeoffStarted,
    TakeoffAirborne,
    PostTakeoffGearUp,
    PostTakeoffFlapsUp,
    PostTakeoffGearAndFlapsUp,
    AirborneDoorOpenMain,
    AirborneDoorOpenExitL,
    AirborneDoorOpenExitR,
    AirborneDoorOpenRamp,
    AirborneDoorOpenGeneric,
    #[serde(rename = "nav_rem_60km")]
    NavRem60km,
    #[serde(rename = "nav_rem_50km")]
    NavRem50km,
    #[serde(rename = "nav_rem_40km")]
    NavRem40km,
    #[serde(rename = "nav_rem_30km")]
    NavRem30km,
    #[serde(rename = "nav_rem_20km")]
    NavRem20km,
    #[serde(rename = "nav_rem_15km")]
    NavRem15km,
    #[serde(rename = "nav_rem_10km")]
    NavRem10km,
    #[serde(rename = "nav_rem_5km")]
    NavRem5km,
    #[serde(rename = "nav_rem_2km")]
    NavRem2km,
    NavOffRouteTurnLeft,
    NavOffRouteTurnRight,
    NavOffRouteSlightLeft,
    NavOffRouteSlightRight,
    NavOffRouteGeneric,
    NavBackOnRoute,
    CruiseHighThrottleTip,
    FuelLowCaution,
    FuelLowCritical,
    ApTrippedUnexpected,
    ApproachPrepare,
    ApproachGearMissing,
    ApproachFlapsMissing,
    ApproachBeltSignOff,
    ApproachDescentTooFast,
    ApproachFlareNow,
    ApproachBankTooSteep,
    LandingTouchdownSmooth,
    LandingTouchdownHard,
    LandingCompleteArrived,
    GpwsPullUp,
    StallRecover,
    Crashed,
    DitchedWater,
    HazardFireStartSolo,
    HazardFireStartMulti,
    HazardFireEscalateSolo,
    HazardFireEscalateMulti,
    KitchenFireSolo,
    KitchenFireMulti,
    CabinBreachSolo,
    CabinBreachMulti,
    EngineFailLeftSolo,
    EngineFailLeftMulti,
    EngineFailRightSolo,
    EngineFailRightMulti,
    EngineFailBoth,
    PowerTripSolo,
    PowerTripMulti,
    IcingWarningSolo,
    IcingWarningMulti,
    ThreatBirdsAhead,
    ThreatBirdsAbove,
    ThreatBirdsLeft,
    ThreatBirdsRight,
    ThreatUnknownAhead,
    ThreatUnknownLeft,
    ThreatUnknownRight,
    HullLowWarning,
    HazardFireCleared,
    KitchenFireCleared,
    CabinBreachCleared,
    PowerRestored,
    EngineRestarted,
    IcingCleared,
    WeatherTurbulence,
    WeatherStorm,
    WeatherIce,
    WeatherAirPockets,
    WeatherClear,
    MicrowaveDoneTip,
    CabinPuddleSolo,
    CabinPuddleMulti,
    CabinVomitSolo,
    CabinVomitMulti,
    CabinLeakOverflow,
    // Lookahead navigation, cruise speed coaching & pre-approach briefings (108–121)
    NavUpcomingTurnLeft,
    NavUpcomingTurnRight,
    NavUpcomingRidgeClimb,
    NavUpcomingWeatherStorm,
    NavUpcomingWeatherIce,
    NavUpcomingWeatherTurbulence,
    NavUpcomingWeatherAirPockets,
    CruiseSpeedPeriodic,
    CruiseSpeedTooFast,
    CruiseSpeedTooSlow,
    ApproachPreSlowDown,
    ApproachPreDescend,
    ApproachBriefNight,
    ApproachBriefHighDanger,
}

/// Static policy metadata for a [`ClipId`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipPolicy {
    pub id_str: &'static str,
    pub priority: Priority,
    pub min_tier: GuidanceTier,
    pub allow_in_standby: bool,
    pub standby_crash_gated: bool,
    pub ttl_ms: u32,
    pub cooldown_ms: u32,
    pub category: GuidanceCategory,
    pub latched: bool,
    pub default_caption: &'static str,
}

/// Error returned when parsing an unknown string as [`ClipId`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("unknown ClipId: '{0}'")]
pub struct ParseClipIdError(pub String);

#[allow(clippy::too_many_arguments)]
const fn p(
    id_str: &'static str,
    priority: Priority,
    min_tier: GuidanceTier,
    allow_in_standby: bool,
    standby_crash_gated: bool,
    ttl_ms: u32,
    cooldown_ms: u32,
    category: GuidanceCategory,
    latched: bool,
    default_caption: &'static str,
) -> ClipPolicy {
    ClipPolicy {
        id_str,
        priority,
        min_tier,
        allow_in_standby,
        standby_crash_gated,
        ttl_ms,
        cooldown_ms,
        category,
        latched,
        default_caption,
    }
}

use GuidanceCategory::{Checklists, EconomyControl, Hazards, LandingFlavor, Navigation};
use GuidanceTier::{Detailed, Minimal, Standard};
use Priority::{P0Critical, P1High, P2Normal, P3Low};

const CLIP_POLICIES: [ClipPolicy; ClipId::COUNT] = [
    // 1–4: Seat & UI audition
    p("seat_entered_pilot", P3Low, Minimal, false, false, 4000, 30_000, LandingFlavor, false, "已入座主驾 · 导航就绪"),
    p("seat_entered_copilot", P3Low, Minimal, false, false, 4000, 30_000, LandingFlavor, false, "已入座副驾 · 导航就绪"),
    p("seat_left_standby", P3Low, Detailed, false, false, 4000, 30_000, LandingFlavor, false, "已离座 · 切换待机监控"),
    p("audition_sample", P2Normal, Minimal, false, false, 4000, 0, LandingFlavor, false, "语音包试听"),
    // 5–22: Pre-takeoff checklist
    p("pre_takeoff_door_main", P2Normal, Minimal, false, false, 4000, 25_000, Checklists, false, "起飞检查 · 主舱门未关"),
    p("pre_takeoff_door_exit_l", P2Normal, Minimal, false, false, 4000, 25_000, Checklists, false, "起飞检查 · 左应急门未关"),
    p("pre_takeoff_door_exit_r", P2Normal, Minimal, false, false, 4000, 25_000, Checklists, false, "起飞检查 · 右应急门未关"),
    p("pre_takeoff_doors_multi", P2Normal, Minimal, false, false, 4000, 25_000, Checklists, false, "起飞检查 · 多扇舱门未关"),
    p("pre_takeoff_ramp_down", P2Normal, Minimal, false, false, 4000, 25_000, Checklists, false, "起飞检查 · 登机坡道未收"),
    p("pre_takeoff_belt_sign", P2Normal, Minimal, false, false, 4000, 25_000, Checklists, false, "起飞检查 · 请开安全带灯"),
    p("pre_takeoff_pax_unbuckled_summary", P2Normal, Standard, false, false, 4000, 30_000, Checklists, false, "尚有乘客未系安全带"),
    p("pre_takeoff_pax_seat_1", P2Normal, Detailed, false, false, 4000, 30_000, Checklists, false, "1号座乘客未系安全带"),
    p("pre_takeoff_pax_seat_2", P2Normal, Detailed, false, false, 4000, 30_000, Checklists, false, "2号座乘客未系安全带"),
    p("pre_takeoff_pax_seat_3", P2Normal, Detailed, false, false, 4000, 30_000, Checklists, false, "3号座乘客未系安全带"),
    p("pre_takeoff_pax_seat_4", P2Normal, Detailed, false, false, 4000, 30_000, Checklists, false, "4号座乘客未系安全带"),
    p("pre_takeoff_pax_seat_5", P2Normal, Detailed, false, false, 4000, 30_000, Checklists, false, "5号座乘客未系安全带"),
    p("pre_takeoff_pax_seat_6", P2Normal, Detailed, false, false, 4000, 30_000, Checklists, false, "6号座乘客未系安全带"),
    p("pre_takeoff_pax_seat_7", P2Normal, Detailed, false, false, 4000, 30_000, Checklists, false, "7号座乘客未系安全带"),
    p("pre_takeoff_pax_seat_8", P2Normal, Detailed, false, false, 4000, 30_000, Checklists, false, "8号座乘客未系安全带"),
    p("pre_takeoff_pax_seat_9", P2Normal, Detailed, false, false, 4000, 30_000, Checklists, false, "9号座乘客未系安全带"),
    p("pre_takeoff_pax_seat_10", P2Normal, Detailed, false, false, 4000, 30_000, Checklists, false, "10号座乘客未系安全带"),
    p("pre_takeoff_ready", P3Low, Standard, false, false, 5000, 0, Checklists, true, "起飞检查通过 · 可以起飞"),
    // 23–27: Takeoff & climb
    p("takeoff_started", P3Low, Minimal, false, false, 4000, 0, Checklists, true, "开始滑跑起飞"),
    p("takeoff_airborne", P3Low, Standard, false, false, 4000, 0, Checklists, true, "已离地 · 保持爬升"),
    p("post_takeoff_gear_up", P2Normal, Minimal, false, false, 4000, 45_000, Checklists, false, "起飞后请收起起落架"),
    p("post_takeoff_flaps_up", P2Normal, Minimal, false, false, 4000, 45_000, Checklists, false, "起飞后请收起襟翼"),
    p("post_takeoff_gear_and_flaps_up", P2Normal, Minimal, false, false, 4000, 45_000, Checklists, false, "请收起起落架与襟翼"),
    // 28–32: Airborne door open (Standby-allowed)
    p("airborne_door_open_main", P1High, Minimal, true, false, 3000, 20_000, Hazards, false, "警告 · 空中主舱门已打开"),
    p("airborne_door_open_exit_l", P1High, Minimal, true, false, 3000, 20_000, Hazards, false, "警告 · 左侧应急门已打开"),
    p("airborne_door_open_exit_r", P1High, Minimal, true, false, 3000, 20_000, Hazards, false, "警告 · 右侧应急门已打开"),
    p("airborne_door_open_ramp", P1High, Minimal, true, false, 3000, 20_000, Hazards, false, "警告 · 空中坡道门已打开"),
    p("airborne_door_open_generic", P1High, Minimal, true, false, 3000, 20_000, Hazards, false, "警告 · 空中舱门未关闭"),
    // 33–41: Distance milestones
    p("nav_rem_60km", P3Low, Standard, false, false, 5000, 0, Navigation, true, "距离目的地 60 公里"),
    p("nav_rem_50km", P3Low, Standard, false, false, 5000, 0, Navigation, true, "距离目的地 50 公里"),
    p("nav_rem_40km", P3Low, Standard, false, false, 5000, 0, Navigation, true, "距离目的地 40 公里"),
    p("nav_rem_30km", P3Low, Standard, false, false, 5000, 0, Navigation, true, "距离目的地 30 公里"),
    p("nav_rem_20km", P3Low, Standard, false, false, 5000, 0, Navigation, true, "距离目的地 20 公里"),
    p("nav_rem_15km", P3Low, Standard, false, false, 5000, 0, Navigation, true, "距离目的地 15 公里"),
    p("nav_rem_10km", P3Low, Standard, false, false, 5000, 0, Navigation, true, "距离目的地 10 公里"),
    p("nav_rem_5km", P3Low, Standard, false, false, 5000, 0, Navigation, true, "距离目的地 5 公里"),
    p("nav_rem_2km", P3Low, Standard, false, false, 5000, 0, Navigation, true, "距离目的地 2 公里 · 准备落地"),
    // 42–47: Off-route guidance
    p("nav_off_route_turn_left", P2Normal, Minimal, false, false, 3500, 20_000, Navigation, false, "偏航 · 请向左修正航向"),
    p("nav_off_route_turn_right", P2Normal, Minimal, false, false, 3500, 20_000, Navigation, false, "偏航 · 请向右修正航向"),
    p("nav_off_route_slight_left", P2Normal, Detailed, false, false, 3500, 20_000, Navigation, false, "轻微偏右 · 稍向左修"),
    p("nav_off_route_slight_right", P2Normal, Detailed, false, false, 3500, 20_000, Navigation, false, "轻微偏左 · 稍向右修"),
    p("nav_off_route_generic", P2Normal, Minimal, false, false, 3500, 20_000, Navigation, false, "已偏离航线 · 请检查航向"),
    p("nav_back_on_route", P3Low, Detailed, false, false, 4000, 20_000, Navigation, false, "已回归航线"),
    // 48–51: Economy & AP
    p("cruise_high_throttle_tip", P2Normal, Standard, false, false, 4000, 180_000, EconomyControl, false, "巡航可适当收油门省油"),
    p("fuel_low_caution", P2Normal, Standard, false, false, 4000, 120_000, EconomyControl, false, "油量偏低 · 请注意节油"),
    p("fuel_low_critical", P1High, Minimal, false, false, 3000, 60_000, EconomyControl, false, "警告 · 燃油严重不足"),
    p("ap_tripped_unexpected", P2Normal, Standard, false, false, 3000, 20_000, EconomyControl, false, "自动驾驶已断开 · 请接管"),
    // 52–61: Approach & landing
    p("approach_prepare", P2Normal, Minimal, false, false, 4000, 0, Checklists, true, "进入进近 · 减速放轮放襟翼"),
    p("approach_gear_missing", P1High, Minimal, false, false, 2500, 15_000, Checklists, false, "警告 · 进近未放起落架"),
    p("approach_flaps_missing", P2Normal, Standard, false, false, 4000, 0, Checklists, true, "进近提示 · 尚未展开襟翼"),
    p("approach_belt_sign_off", P2Normal, Standard, false, false, 4000, 0, Checklists, true, "进近提示 · 请开安全带灯"),
    p("approach_descent_too_fast", P2Normal, Standard, false, false, 3000, 12_000, EconomyControl, false, "下降率偏大 · 注意减速拉平"),
    p("approach_flare_now", P2Normal, Standard, false, false, 4000, 0, EconomyControl, false, "即将接地 · 轻拉机头拉平"),
    p("approach_bank_too_steep", P2Normal, Detailed, false, false, 2500, 12_000, EconomyControl, false, "坡度过大 · 请改平机翼"),
    p("landing_touchdown_smooth", P3Low, Minimal, false, false, 5000, 0, LandingFlavor, true, "丝滑轻着陆！"),
    p("landing_touchdown_hard", P3Low, Minimal, false, false, 5000, 0, LandingFlavor, true, "硬着陆 · 下次温柔点"),
    p("landing_complete_arrived", P3Low, Minimal, false, false, 5000, 0, LandingFlavor, true, "已停稳 · 欢迎到达目的地"),
    // 62–78: P0 critical emergencies (17)
    p("gpws_pull_up", P0Critical, Minimal, true, false, 2000, 8_000, Hazards, false, "近地警告 · 立即拉起！"),
    p("stall_recover", P0Critical, Minimal, true, false, 2000, 8_000, Hazards, false, "失速警告 · 推杆增速！"),
    p("crashed", P0Critical, Minimal, true, true, 2000, 30_000, Hazards, false, "飞机坠毁！"),
    p("ditched_water", P0Critical, Minimal, true, true, 2000, 30_000, Hazards, false, "水上迫降！"),
    p("hazard_fire_start_solo", P0Critical, Minimal, true, false, 2000, 12_000, Hazards, false, "客舱起火 · 开AP去灭火"),
    p("hazard_fire_start_multi", P0Critical, Minimal, true, false, 2000, 12_000, Hazards, false, "客舱起火 · 通知乘务灭火"),
    p("hazard_fire_escalate_solo", P0Critical, Minimal, true, false, 2000, 15_000, Hazards, false, "火势扩大 · 立即处理！"),
    p("hazard_fire_escalate_multi", P0Critical, Minimal, true, false, 2000, 15_000, Hazards, false, "火势扩大 · 催乘务灭火！"),
    p("kitchen_fire_solo", P0Critical, Minimal, true, false, 2000, 15_000, Hazards, false, "疑似厨房起火 · 开AP去查"),
    p("kitchen_fire_multi", P0Critical, Minimal, true, false, 2000, 15_000, Hazards, false, "疑似厨房起火 · 通知乘务"),
    p("cabin_breach_solo", P0Critical, Minimal, true, false, 2000, 15_000, Hazards, false, "破窗失压 · 开AP去修补"),
    p("cabin_breach_multi", P0Critical, Minimal, true, false, 2000, 15_000, Hazards, false, "破窗失压 · 通知乘务修补"),
    p("engine_fail_left_solo", P0Critical, Minimal, true, false, 2000, 15_000, Hazards, false, "左发失效 · 稳住并去重启"),
    p("engine_fail_left_multi", P0Critical, Minimal, true, false, 2000, 15_000, Hazards, false, "左发失效 · 通知乘务重启"),
    p("engine_fail_right_solo", P0Critical, Minimal, true, false, 2000, 15_000, Hazards, false, "右发失效 · 稳住并去重启"),
    p("engine_fail_right_multi", P0Critical, Minimal, true, false, 2000, 15_000, Hazards, false, "右发失效 · 通知乘务重启"),
    p("engine_fail_both", P0Critical, Minimal, true, false, 2000, 15_000, Hazards, false, "双发失效 · 保持滑翔姿态！"),
    // 79–90: P1 hazards & threats
    p("power_trip_solo", P1High, Minimal, true, false, 3000, 12_000, Hazards, false, "电源跳闸 · 开AP复位电闸"),
    p("power_trip_multi", P1High, Minimal, true, false, 3000, 12_000, Hazards, false, "电源跳闸 · 通知乘务合闸"),
    p("icing_warning_solo", P1High, Minimal, true, false, 3000, 30_000, Hazards, false, "机身结冰 · 注意除冰"),
    p("icing_warning_multi", P1High, Minimal, true, false, 3000, 30_000, Hazards, false, "机身结冰 · 通知乘务除冰"),
    p("threat_birds_ahead", P1High, Minimal, false, false, 2500, 10_000, Hazards, false, "前方鸟群 · 建议拉升躲避"),
    p("threat_birds_above", P1High, Minimal, false, false, 2500, 10_000, Hazards, false, "前上方鸟群 · 下降或侧避"),
    p("threat_birds_left", P1High, Minimal, false, false, 2500, 10_000, Hazards, false, "左前方鸟群 · 向右规避"),
    p("threat_birds_right", P1High, Minimal, false, false, 2500, 10_000, Hazards, false, "右前方鸟群 · 向左规避"),
    p("threat_unknown_ahead", P1High, Minimal, false, false, 2500, 10_000, Hazards, false, "前方不明威胁 · 注意规避"),
    p("threat_unknown_left", P1High, Minimal, false, false, 2500, 10_000, Hazards, false, "左前方威胁 · 向右规避"),
    p("threat_unknown_right", P1High, Minimal, false, false, 2500, 10_000, Hazards, false, "右前方威胁 · 向左规避"),
    p("hull_low_warning", P1High, Minimal, true, false, 3000, 45_000, Hazards, false, "警告 · 机身耐久偏低"),
    // 91–96: Hazard cleared confirmations
    p("hazard_fire_cleared", P3Low, Standard, false, false, 5000, 5_000, Hazards, false, "客舱火情已扑灭"),
    p("kitchen_fire_cleared", P3Low, Standard, false, false, 5000, 5_000, Hazards, false, "厨房火情已解除"),
    p("cabin_breach_cleared", P3Low, Standard, false, false, 5000, 5_000, Hazards, false, "客舱破损已修补"),
    p("power_restored", P3Low, Standard, false, false, 5000, 5_000, Hazards, false, "供电已恢复正常"),
    p("engine_restarted", P3Low, Standard, false, false, 5000, 5_000, Hazards, false, "引擎已恢复运行"),
    p("icing_cleared", P3Low, Standard, false, false, 5000, 5_000, Hazards, false, "机身结冰已清除"),
    // 97–101: Weather
    p("weather_turbulence", P3Low, Standard, false, false, 5000, 20_000, Navigation, false, "进入颠簸区 · 注意系带"),
    p("weather_storm", P3Low, Standard, false, false, 5000, 20_000, Navigation, false, "进入风暴区 · 注意姿态"),
    p("weather_ice", P3Low, Standard, false, false, 5000, 20_000, Navigation, false, "进入结冰天气 · 注意除冰"),
    p("weather_air_pockets", P3Low, Standard, false, false, 5000, 20_000, Navigation, false, "前方晴空乱流 · 注意稳杆"),
    p("weather_clear", P3Low, Detailed, false, false, 5000, 20_000, Navigation, false, "天气转晴"),
    // 102–107: Cabin detail tips
    p("microwave_done_tip", P3Low, Detailed, false, false, 4000, 30_000, Hazards, false, "微波炉已热好 · 谨防烤糊"),
    p("cabin_puddle_solo", P3Low, Detailed, false, false, 5000, 45_000, Hazards, false, "客舱积水 · 记得拖干"),
    p("cabin_puddle_multi", P3Low, Detailed, false, false, 5000, 45_000, Hazards, false, "客舱积水 · 请乘务清理"),
    p("cabin_vomit_solo", P3Low, Detailed, false, false, 5000, 45_000, Hazards, false, "客舱有呕吐物 · 注意清理"),
    p("cabin_vomit_multi", P3Low, Detailed, false, false, 5000, 45_000, Hazards, false, "客舱有呕吐物 · 通知乘务"),
    p("cabin_leak_overflow", P3Low, Detailed, false, false, 5000, 45_000, Hazards, false, "客舱渗水溢出 · 注意清理"),
    // 108–121: Lookahead navigation, cruise speed coaching & pre-approach briefings
    p("nav_upcoming_turn_left", P2Normal, Standard, false, false, 5000, 25_000, Navigation, false, "前方弯道 · 准备左转"),
    p("nav_upcoming_turn_right", P2Normal, Standard, false, false, 5000, 25_000, Navigation, false, "前方弯道 · 准备右转"),
    p("nav_upcoming_ridge_climb", P1High, Minimal, false, false, 5000, 35_000, Navigation, false, "前方山脊 · 请提前拉升高度"),
    p("nav_upcoming_weather_storm", P2Normal, Standard, false, false, 6000, 30_000, Navigation, false, "前方雷暴区 · 请提前规划"),
    p("nav_upcoming_weather_ice", P2Normal, Standard, false, false, 6000, 30_000, Navigation, false, "前方结冰区 · 请提前规划"),
    p("nav_upcoming_weather_turbulence", P2Normal, Standard, false, false, 6000, 30_000, Navigation, false, "前方强湍流 · 请提前控速"),
    p("nav_upcoming_weather_air_pockets", P2Normal, Standard, false, false, 6000, 30_000, Navigation, false, "前方气穴区 · 注意高度波动"),
    p("cruise_speed_periodic", P3Low, Standard, false, false, 3500, 60_000, EconomyControl, false, "巡航正常 · 空速稳定"),
    p("cruise_speed_too_fast", P2Normal, Standard, false, false, 5000, 75_000, EconomyControl, false, "当前空速偏快 · 建议收油巡航"),
    p("cruise_speed_too_slow", P1High, Standard, false, false, 4500, 50_000, EconomyControl, false, "当前空速偏低 · 建议适当提速"),
    p("approach_pre_slow_down", P2Normal, Standard, false, false, 5000, 40_000, EconomyControl, true, "即将进近 · 建议提前减速"),
    p("approach_pre_descend", P2Normal, Standard, false, false, 5000, 40_000, EconomyControl, true, "即将进近 · 请提前规划下降"),
    p("approach_brief_night", P2Normal, Standard, false, false, 6000, 60_000, Navigation, true, "前方夜间进近 · 请提前控速对准"),
    p("approach_brief_high_danger", P2Normal, Standard, false, false, 6000, 60_000, Navigation, true, "高危航段进近 · 提前放轮减速"),
];

impl ClipId {
    /// Total number of canonical clip identifiers.
    pub const COUNT: usize = 121;

    /// All 121 canonical `ClipId` variants in specification table order.
    pub const ALL: &'static [ClipId] = &[
        Self::SeatEnteredPilot,
        Self::SeatEnteredCopilot,
        Self::SeatLeftStandby,
        Self::AuditionSample,
        Self::PreTakeoffDoorMain,
        Self::PreTakeoffDoorExitL,
        Self::PreTakeoffDoorExitR,
        Self::PreTakeoffDoorsMulti,
        Self::PreTakeoffRampDown,
        Self::PreTakeoffBeltSign,
        Self::PreTakeoffPaxUnbuckledSummary,
        Self::PreTakeoffPaxSeat1,
        Self::PreTakeoffPaxSeat2,
        Self::PreTakeoffPaxSeat3,
        Self::PreTakeoffPaxSeat4,
        Self::PreTakeoffPaxSeat5,
        Self::PreTakeoffPaxSeat6,
        Self::PreTakeoffPaxSeat7,
        Self::PreTakeoffPaxSeat8,
        Self::PreTakeoffPaxSeat9,
        Self::PreTakeoffPaxSeat10,
        Self::PreTakeoffReady,
        Self::TakeoffStarted,
        Self::TakeoffAirborne,
        Self::PostTakeoffGearUp,
        Self::PostTakeoffFlapsUp,
        Self::PostTakeoffGearAndFlapsUp,
        Self::AirborneDoorOpenMain,
        Self::AirborneDoorOpenExitL,
        Self::AirborneDoorOpenExitR,
        Self::AirborneDoorOpenRamp,
        Self::AirborneDoorOpenGeneric,
        Self::NavRem60km,
        Self::NavRem50km,
        Self::NavRem40km,
        Self::NavRem30km,
        Self::NavRem20km,
        Self::NavRem15km,
        Self::NavRem10km,
        Self::NavRem5km,
        Self::NavRem2km,
        Self::NavOffRouteTurnLeft,
        Self::NavOffRouteTurnRight,
        Self::NavOffRouteSlightLeft,
        Self::NavOffRouteSlightRight,
        Self::NavOffRouteGeneric,
        Self::NavBackOnRoute,
        Self::CruiseHighThrottleTip,
        Self::FuelLowCaution,
        Self::FuelLowCritical,
        Self::ApTrippedUnexpected,
        Self::ApproachPrepare,
        Self::ApproachGearMissing,
        Self::ApproachFlapsMissing,
        Self::ApproachBeltSignOff,
        Self::ApproachDescentTooFast,
        Self::ApproachFlareNow,
        Self::ApproachBankTooSteep,
        Self::LandingTouchdownSmooth,
        Self::LandingTouchdownHard,
        Self::LandingCompleteArrived,
        Self::GpwsPullUp,
        Self::StallRecover,
        Self::Crashed,
        Self::DitchedWater,
        Self::HazardFireStartSolo,
        Self::HazardFireStartMulti,
        Self::HazardFireEscalateSolo,
        Self::HazardFireEscalateMulti,
        Self::KitchenFireSolo,
        Self::KitchenFireMulti,
        Self::CabinBreachSolo,
        Self::CabinBreachMulti,
        Self::EngineFailLeftSolo,
        Self::EngineFailLeftMulti,
        Self::EngineFailRightSolo,
        Self::EngineFailRightMulti,
        Self::EngineFailBoth,
        Self::PowerTripSolo,
        Self::PowerTripMulti,
        Self::IcingWarningSolo,
        Self::IcingWarningMulti,
        Self::ThreatBirdsAhead,
        Self::ThreatBirdsAbove,
        Self::ThreatBirdsLeft,
        Self::ThreatBirdsRight,
        Self::ThreatUnknownAhead,
        Self::ThreatUnknownLeft,
        Self::ThreatUnknownRight,
        Self::HullLowWarning,
        Self::HazardFireCleared,
        Self::KitchenFireCleared,
        Self::CabinBreachCleared,
        Self::PowerRestored,
        Self::EngineRestarted,
        Self::IcingCleared,
        Self::WeatherTurbulence,
        Self::WeatherStorm,
        Self::WeatherIce,
        Self::WeatherAirPockets,
        Self::WeatherClear,
        Self::MicrowaveDoneTip,
        Self::CabinPuddleSolo,
        Self::CabinPuddleMulti,
        Self::CabinVomitSolo,
        Self::CabinVomitMulti,
        Self::CabinLeakOverflow,
        Self::NavUpcomingTurnLeft,
        Self::NavUpcomingTurnRight,
        Self::NavUpcomingRidgeClimb,
        Self::NavUpcomingWeatherStorm,
        Self::NavUpcomingWeatherIce,
        Self::NavUpcomingWeatherTurbulence,
        Self::NavUpcomingWeatherAirPockets,
        Self::CruiseSpeedPeriodic,
        Self::CruiseSpeedTooFast,
        Self::CruiseSpeedTooSlow,
        Self::ApproachPreSlowDown,
        Self::ApproachPreDescend,
        Self::ApproachBriefNight,
        Self::ApproachBriefHighDanger,
    ];

    /// O(1) policy lookup by enum discriminant.
    #[inline]
    pub const fn policy(self) -> ClipPolicy {
        CLIP_POLICIES[self as usize]
    }

    /// Canonical snake_case manifest ID string.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        self.policy().id_str
    }

    /// Returns the `PreTakeoffPaxSeat1..=10` variant for a 1-based seat number (`1..=10`).
    pub const fn pre_takeoff_pax_seat(seat_1_based: u8) -> Option<Self> {
        match seat_1_based {
            1 => Some(Self::PreTakeoffPaxSeat1),
            2 => Some(Self::PreTakeoffPaxSeat2),
            3 => Some(Self::PreTakeoffPaxSeat3),
            4 => Some(Self::PreTakeoffPaxSeat4),
            5 => Some(Self::PreTakeoffPaxSeat5),
            6 => Some(Self::PreTakeoffPaxSeat6),
            7 => Some(Self::PreTakeoffPaxSeat7),
            8 => Some(Self::PreTakeoffPaxSeat8),
            9 => Some(Self::PreTakeoffPaxSeat9),
            10 => Some(Self::PreTakeoffPaxSeat10),
            _ => None,
        }
    }
}

impl fmt::Display for ClipId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ClipId {
    type Err = ParseClipIdError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        for &clip in Self::ALL {
            if clip.as_str() == s {
                return Ok(clip);
            }
        }
        Err(ParseClipIdError(s.to_owned()))
    }
}
