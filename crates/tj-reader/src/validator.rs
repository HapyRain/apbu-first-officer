//! Dual-layer anti-corruption validation for live UE 5.8 actor/struct reads.
//!
//! - **Layer 1**: Single contiguous RPM + `UObject` header invariants
//!   (`vtable ∈ .rdata`, `ObjectFlags`, `InternalIndex`, `ClassPrivate`, canonical `OuterPrivate`).
//! - **Layer 2**: Strict `.is_finite()` + empirical semantic value ranges on every field.

use tj_core::{
    ContractInfo, FlightFlags, FlightPhase, FlightTelemetry, HazardInfo, HazardKind, PassengerInfo,
    PaxNeed, PaxState, SeatRef, StationKey, StationKind, StationMap, StationState, ThreatInfo,
    ThreatKind, Waypoint, WeatherCell, WeatherKind,
};

use crate::gobjects::{FORBIDDEN_OBJ_FLAGS, UOBJECT_HEADER_SIZE};
use crate::memory::{is_canonical_ptr, is_canonical_ptr_4, MemoryAccess};
use crate::offsets::{ExpectedClassPtrs, ResolvedOffsets, WayLayout};
use crate::pe::PeInfo;

/// Validated `UObject` header extracted by Layer-1 checks.
#[derive(Debug, Clone, Copy)]
pub struct ValidatedHeader {
    pub vtable: u64,
    pub flags: u32,
    pub internal_index: u32,
    pub class_private: u64,
    pub outer: u64,
}

/// Layer-1 `UObject` header integrity check (L1.1–L1.5).
#[inline]
pub fn validate_uobject_header(
    buf: &[u8],
    expected_class: u64,
    expected_index: Option<u32>,
    pe: &PeInfo,
    gobjects_num: u32,
) -> Option<ValidatedHeader> {
    if buf.len() < UOBJECT_HEADER_SIZE {
        return None;
    }
    let vtable = u64::from_le_bytes(buf[0x00..0x08].try_into().ok()?);
    let flags = u32::from_le_bytes(buf[0x08..0x0C].try_into().ok()?);
    let internal_index = u32::from_le_bytes(buf[0x0C..0x10].try_into().ok()?);
    let class_private = u64::from_le_bytes(buf[0x10..0x18].try_into().ok()?);
    let outer = u64::from_le_bytes(buf[0x20..0x28].try_into().ok()?);

    // L1.1: vtable ∈ .rdata and 8-byte aligned
    if !pe.is_vtable_valid(vtable) {
        return None;
    }
    // L1.2: reject CDO, archetype, and destroyed objects awaiting GC purge
    if (flags & FORBIDDEN_OBJ_FLAGS) != 0 {
        return None;
    }
    // L1.3: InternalIndex bounds & cached slot match
    if internal_index >= gobjects_num {
        return None;
    }
    if let Some(exp_idx) = expected_index {
        if internal_index != exp_idx {
            return None;
        }
    }
    // L1.4: exact ClassPrivate match
    if class_private != expected_class {
        return None;
    }
    // L1.5: canonical aligned OuterPrivate
    if !is_canonical_ptr(outer) {
        return None;
    }

    Some(ValidatedHeader {
        vtable,
        flags,
        internal_index,
        class_private,
        outer,
    })
}

/// Validated `TJGameState` fields for a single tick.
#[derive(Debug, Clone)]
pub struct ValidatedGameState {
    pub phase: FlightPhase,
    pub phase_start: f32,
    pub money: i32,
    pub quota: Option<i32>,
    pub quota_earned: Option<i32>,
    pub flights_left: i32,
    pub seats_taken: i32,
    pub gate_open: Option<bool>,
    pub plane_ptr: u64,
    pub biome: u8,
    pub distance_km: f32,
    pub danger: u8,
    pub seed: i32,
    pub is_night: bool,
    pub ridge_x: Option<f32>,
    pub ridge_alt: Option<f32>,
    pub raw_contract: Vec<u8>,
}

/// Reads and dual-layer validates `TJGameState` in ONE contiguous RPM.
pub fn read_game_state(
    mem: &dyn MemoryAccess,
    pe: &PeInfo,
    addr: u64,
    cached_index: Option<u32>,
    gobjects_num: u32,
    offsets: &ResolvedOffsets,
    expected: &ExpectedClassPtrs,
) -> Option<ValidatedGameState> {
    let gs = &offsets.game_state;
    let buf = mem.read_vec(addr, gs.max_read_end)?;
    validate_uobject_header(&buf, expected.tj_game_state, cached_index, pe, gobjects_num)?;

    let phase = FlightPhase::from_u8(*buf.get(gs.phase)?)?;
    let phase_start = read_f32(&buf, gs.phase_start)?;
    if !phase_start.is_finite() || !(-1.0..=1e7).contains(&phase_start) {
        return None;
    }
    let money = read_i32(&buf, gs.money)?;
    if !(-10_000_000..=100_000_000).contains(&money) {
        return None;
    }
    let quota = gs.quota.and_then(|o| read_i32(&buf, o));
    let quota_earned = gs.quota_earned.and_then(|o| read_i32(&buf, o));
    let flights_left = read_i32(&buf, gs.flights_left)?;
    if !(-10..=1000).contains(&flights_left) {
        return None;
    }
    let seats_taken = read_i32(&buf, gs.seats_taken)?;
    if !(0..=64).contains(&seats_taken) {
        return None;
    }
    let gate_open = gs.b_gate_open.and_then(|b| b.read_strict(&buf));
    let plane_ptr = read_u64(&buf, gs.plane)?;
    if plane_ptr != 0 && !is_canonical_ptr(plane_ptr) {
        return None;
    }

    let c_end = gs.active_contract + gs.active_contract_size;
    let c_buf = buf.get(gs.active_contract..c_end)?;
    let co = &offsets.contract;
    let biome = *c_buf.get(co.biome)?;
    let distance_km = read_f32(c_buf, co.distance_km)?;
    if !distance_km.is_finite() || !(0.0..=2000.0).contains(&distance_km) {
        return None;
    }
    let danger = *c_buf.get(co.danger)?;
    let seed = read_i32(c_buf, co.seed)?;
    let is_night = co
        .b_night
        .and_then(|b| b.read_strict(c_buf))
        .unwrap_or(false);
    let ridge_x = co
        .ridge_x
        .and_then(|o| read_f32(c_buf, o))
        .filter(|v| v.is_finite() && (0.0..=2_000_000.0).contains(v));
    let ridge_alt = co
        .ridge_alt
        .and_then(|o| read_f32(c_buf, o))
        .filter(|v| v.is_finite() && (0.0..=20_000.0).contains(v));

    Some(ValidatedGameState {
        phase,
        phase_start,
        money,
        quota,
        quota_earned,
        flights_left,
        seats_taken,
        gate_open,
        plane_ptr,
        biome,
        distance_km,
        danger,
        seed,
        is_night,
        ridge_x,
        ridge_alt,
        raw_contract: c_buf.to_vec(),
    })
}

/// Reads `TJContract::Cells` (`TArray<TJWeatherCell>`) with strict bounds and finite checks.
pub fn read_weather_cells(
    mem: &dyn MemoryAccess,
    raw_contract: &[u8],
    offsets: &ResolvedOffsets,
) -> Vec<WeatherCell> {
    let (Some(cells_off), Some(wc)) = (offsets.contract.cells, offsets.weather_cell) else {
        return Vec::new();
    };
    let Some((data_ptr, num)) = read_tarray_header(raw_contract, cells_off, 128) else {
        return Vec::new();
    };
    if num == 0 {
        return Vec::new();
    }
    let Some(bytes) = mem.read_vec(data_ptr, num * wc.elem_size) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(num);
    for i in 0..num {
        let e = &bytes[i * wc.elem_size..(i + 1) * wc.elem_size];
        let (Some(x), Some(y), Some(radius), Some(kind_raw), Some(power)) = (
            read_f32(e, wc.x),
            read_f32(e, wc.y),
            read_f32(e, wc.r),
            e.get(wc.cell_type).copied(),
            read_f32(e, wc.power),
        ) else {
            return Vec::new();
        };
        let Some(kind) = WeatherKind::from_u8(kind_raw) else {
            return Vec::new();
        };
        if !x.is_finite()
            || !y.is_finite()
            || !radius.is_finite()
            || !power.is_finite()
            || x.abs() > 2_000_000.0
            || y.abs() > 500_000.0
            || !(0.0..=500_000.0).contains(&radius)
            || !(-0.05..=10.0).contains(&power)
        {
            return Vec::new();
        }
        out.push(WeatherCell {
            x,
            y,
            radius,
            kind,
            power,
        });
    }
    out
}

/// Reads `TJContract::Way` according to the safely probed [`WayLayout`].
/// Any corrupted element drops the entire vector rather than emitting bad nav geometry.
pub fn read_waypoints(
    mem: &dyn MemoryAccess,
    raw_contract: &[u8],
    distance_km: f32,
    offsets: &ResolvedOffsets,
) -> Vec<Waypoint> {
    let Some(way_off) = offsets.contract.way else {
        return Vec::new();
    };
    let stride = match &offsets.way_layout {
        WayLayout::Vec2F32 { stride }
        | WayLayout::Vec2F64 { stride }
        | WayLayout::Vec3F32 { stride }
        | WayLayout::Vec3F64 { stride }
        | WayLayout::CustomStruct { stride, .. }
        | WayLayout::ScalarY { stride, .. } => *stride,
        WayLayout::Unknown { .. } => return Vec::new(),
    };
    let Some((data_ptr, num)) = read_tarray_header(raw_contract, way_off, 512) else {
        return Vec::new();
    };
    if num == 0 {
        return Vec::new();
    }
    let Some(bytes) = mem.read_vec(data_ptr, num * stride) else {
        return Vec::new();
    };

    let dest_x = distance_km * 1000.0;
    let mut out = Vec::with_capacity(num);
    for i in 0..num {
        let e = &bytes[i * stride..(i + 1) * stride];
        let wp_opt = match offsets.way_layout {
            WayLayout::Vec2F32 { .. } => match (read_f32(e, 0), read_f32(e, 4)) {
                (Some(x), Some(y)) => Some(Waypoint { x, y, alt: None }),
                _ => None,
            },
            WayLayout::Vec2F64 { .. } => match (read_f64(e, 0), read_f64(e, 8)) {
                (Some(x), Some(y)) => Some(Waypoint {
                    x: x as f32,
                    y: y as f32,
                    alt: None,
                }),
                _ => None,
            },
            WayLayout::Vec3F32 { .. } => match (read_f32(e, 0), read_f32(e, 4)) {
                (Some(x), Some(y)) => Some(Waypoint {
                    x,
                    y,
                    alt: read_f32(e, 8),
                }),
                _ => None,
            },
            WayLayout::Vec3F64 { .. } => match (read_f64(e, 0), read_f64(e, 8)) {
                (Some(x), Some(y)) => Some(Waypoint {
                    x: x as f32,
                    y: y as f32,
                    alt: read_f64(e, 16).map(|v| v as f32),
                }),
                _ => None,
            },
            WayLayout::CustomStruct {
                x_off,
                y_off,
                z_off,
                is_f64,
                ..
            } => {
                if is_f64 {
                    match (read_f64(e, x_off), read_f64(e, y_off)) {
                        (Some(x), Some(y)) => Some(Waypoint {
                            x: x as f32,
                            y: y as f32,
                            alt: z_off.and_then(|o| read_f64(e, o)).map(|v| v as f32),
                        }),
                        _ => None,
                    }
                } else {
                    match (read_f32(e, x_off), read_f32(e, y_off)) {
                        (Some(x), Some(y)) => Some(Waypoint {
                            x,
                            y,
                            alt: z_off.and_then(|o| read_f32(e, o)),
                        }),
                        _ => None,
                    }
                }
            }
            WayLayout::ScalarY { is_f64, .. } => {
                let t = if num <= 1 {
                    0.0
                } else {
                    i as f32 / (num - 1) as f32
                };
                let y_opt = if is_f64 {
                    read_f64(e, 0).map(|v| v as f32)
                } else {
                    read_f32(e, 0)
                };
                y_opt.map(|y| Waypoint {
                    x: t * dest_x,
                    y,
                    alt: None,
                })
            }
            WayLayout::Unknown { .. } => return Vec::new(),
        };
        let Some(wp) = wp_opt else {
            return Vec::new();
        };
        if !wp.x.is_finite()
            || !wp.y.is_finite()
            || wp.x.abs() > 2_000_000.0
            || wp.y.abs() > 500_000.0
            || wp.alt.is_some_and(|a| !a.is_finite() || a.abs() > 100_000.0)
        {
            return Vec::new();
        }
        out.push(wp);
    }
    out
}

/// Convenience helper constructing [`ContractInfo`] from validated game state + cached arrays.
pub fn build_contract_info(
    gs: &ValidatedGameState,
    weather_cells: Vec<WeatherCell>,
    waypoints: Vec<Waypoint>,
) -> ContractInfo {
    ContractInfo {
        biome: gs.biome,
        distance_km: gs.distance_km,
        danger: gs.danger,
        seed: gs.seed,
        is_night: gs.is_night,
        ridge_x: gs.ridge_x,
        ridge_alt: gs.ridge_alt,
        weather_cells,
        waypoints,
    }
}

/// Validated `TJPlane` telemetry payload.
#[derive(Debug, Clone, Copy)]
pub struct ValidatedPlane {
    pub flight: FlightTelemetry,
    pub window_broken: i16,
    pub window_patched: i16,
    pub birds_vec: Option<[f64; 3]>,
    pub threat: Option<ThreatInfo>,
}

/// Reads and dual-layer validates `TJPlane` (including `TJFlight`, `Birds`, and `Threat*`)
/// in ONE contiguous RPM.
pub fn read_plane(
    mem: &dyn MemoryAccess,
    pe: &PeInfo,
    addr: u64,
    cached_index: Option<u32>,
    gobjects_num: u32,
    offsets: &ResolvedOffsets,
    expected: &ExpectedClassPtrs,
) -> Option<ValidatedPlane> {
    let po = &offsets.plane;
    let fo = &offsets.flight;
    let buf = mem.read_vec(addr, po.max_read_end)?;
    validate_uobject_header(&buf, expected.tj_plane, cached_index, pe, gobjects_num)?;

    let fbuf = buf.get(po.flight..po.flight + fo.struct_size)?;

    let x = read_f32_finite_range(fbuf, fo.x, -2_000_000.0, 2_000_000.0)?;
    let y = read_f32_finite_range(fbuf, fo.y, -500_000.0, 500_000.0)?;
    let alt = read_f32_finite_range(fbuf, fo.alt, -2_000.0, 25_000.0)?;
    let heading = read_f32_finite_range(fbuf, fo.heading, -360.0, 360.0)?;
    let ap_heading = read_f32_finite_range(fbuf, fo.ap_heading, -720.0, 720.0)?;
    let ap_altitude = read_f32_finite_range(fbuf, fo.ap_altitude, -1_000.0, 50_000.0)?;
    let pitch = read_f32_finite_range(fbuf, fo.pitch, -180.0, 180.0)?;
    let roll = read_f32_finite_range(fbuf, fo.roll, -360.0, 360.0)?;
    let speed = read_f32_finite_range(fbuf, fo.speed, -10.0, 1_000.0)?;
    let vs = read_f32_finite_range(fbuf, fo.vs, -500.0, 500.0)?;
    let throttle = read_f32_finite_range(fbuf, fo.throttle, -0.05, 1.5)?;
    let fuel = read_f32_finite_range(fbuf, fo.fuel, -0.05, 1.5)?;
    let hull = read_f32_finite_range(fbuf, fo.hull, -10.0, 200.0)?;
    let turb = read_f32_finite_range(fbuf, fo.turb, -0.1, 10.0)?;
    let g_load = fo
        .g_load
        .and_then(|o| read_f32_finite_range(fbuf, o, -50.0, 50.0));
    let g_feel = fo
        .g_feel
        .and_then(|o| read_f32_finite_range(fbuf, o, -50.0, 50.0));
    let ice_l = read_f32_finite_range(fbuf, fo.ice_l, -0.05, 2.0)?;
    let ice_r = read_f32_finite_range(fbuf, fo.ice_r, -0.05, 2.0)?;
    let yoke_x = fo
        .yoke_x
        .and_then(|o| read_f32_finite_range(fbuf, o, -10.0, 10.0));
    let yoke_y = fo
        .yoke_y
        .and_then(|o| read_f32_finite_range(fbuf, o, -10.0, 10.0));
    let dest_x = read_f32_finite_range(fbuf, fo.dest_x, -1_000.0, 2_000_000.0)?;

    // Strictly decoded as `u8` (never reinterpreted with padding bytes 0x55..0x57 as f32!).
    let weather_raw = *fbuf.get(fo.weather)?;
    let weather = WeatherKind::from_u8(weather_raw)?;
    let weather_power = read_f32_finite_range(fbuf, fo.weather_power, -0.05, 5.0)?;
    let off_route = read_f32_finite_range(fbuf, fo.off_route, 0.0, 200_000.0)?;
    let ap_trip_at = read_f32_finite_range(fbuf, fo.ap_trip_at, -1_000.0, 1e7)?;

    let mut flags = FlightFlags::empty();
    let flag_map = [
        (fo.b_airborne, FlightFlags::AIRBORNE),
        (fo.b_gear, FlightFlags::GEAR),
        (fo.b_flaps, FlightFlags::FLAPS),
        (fo.b_ap, FlightFlags::AP),
        (fo.b_belt, FlightFlags::BELT),
        (fo.b_power, FlightFlags::POWER),
        (fo.b_eng0, FlightFlags::ENG0),
        (fo.b_eng1, FlightFlags::ENG1),
        (fo.b_stall, FlightFlags::STALL),
        (fo.b_crashed, FlightFlags::CRASHED),
        (fo.b_landed, FlightFlags::LANDED),
        (fo.b_smooth, FlightFlags::SMOOTH),
        (fo.b_door_open, FlightFlags::DOOR_OPEN),
        (fo.b_ditched, FlightFlags::DITCHED),
        (fo.b_boost, FlightFlags::BOOST),
        (fo.b_gpws, FlightFlags::GPWS),
    ];
    for (bf, bit) in flag_map {
        if bf.read_from(fbuf)? {
            flags.insert(bit);
        }
    }

    let window_broken = read_i16(&buf, po.window_broken)?;
    let window_patched = read_i16(&buf, po.window_patched)?;

    let birds_vec = po.birds.and_then(|off| {
        let v = read_vec3_f64(&buf, off)?;
        if v.iter().all(|c| c.is_finite() && c.abs() <= 2e6) && v.iter().any(|&c| c != 0.0) {
            Some(v)
        } else {
            None
        }
    });

    let threat = (|| -> Option<ThreatInfo> {
        let raw_kind = *buf.get(po.threat_kind)?;
        if raw_kind == 0 || raw_kind > 15 {
            return None;
        }
        let kind = ThreatKind::from_u8(raw_kind)?;
        let spawn_pos = read_vec3_f64(&buf, po.threat_pos)?;
        let vel = read_vec3_f64(&buf, po.threat_vel)?;
        let born_world_s = read_f32(&buf, po.threat_born)?;
        let start_world_s = read_f32(&buf, po.threat_start)?;
        let yaw_deg = read_f32(&buf, po.threat_yaw)?;

        if !spawn_pos.iter().all(|c| c.is_finite() && c.abs() <= 2e6)
            || !vel.iter().all(|c| c.is_finite() && c.abs() <= 1e5)
            || !born_world_s.is_finite()
            || !start_world_s.is_finite()
            || !yaw_deg.is_finite()
            || yaw_deg.abs() > 720.0
        {
            return None;
        }
        Some(ThreatInfo {
            kind,
            spawn_pos,
            vel,
            born_world_s,
            start_world_s,
            yaw_deg,
        })
    })();

    Some(ValidatedPlane {
        flight: FlightTelemetry {
            x: Some(x),
            y: Some(y),
            alt,
            heading,
            ap_heading: Some(ap_heading),
            ap_altitude: Some(ap_altitude),
            pitch,
            roll,
            speed,
            vs,
            throttle,
            fuel,
            hull,
            turb: Some(turb),
            g_load,
            g_feel,
            ice_l,
            ice_r,
            yoke_x,
            yoke_y,
            dest_x,
            weather,
            weather_power,
            off_route,
            ap_trip_at: Some(ap_trip_at),
            flags,
        },
        window_broken,
        window_patched,
        birds_vec,
        threat,
    })
}

/// Reads and dual-layer validates a `TJStation` in ONE contiguous RPM.
pub fn read_station(
    mem: &dyn MemoryAccess,
    pe: &PeInfo,
    addr: u64,
    cached_index: Option<u32>,
    gobjects_num: u32,
    offsets: &ResolvedOffsets,
    expected: &ExpectedClassPtrs,
) -> Option<(StationKey, StationState)> {
    let so = &offsets.station;
    let buf = mem.read_vec(addr, so.max_read_end)?;
    validate_uobject_header(&buf, expected.tj_station, cached_index, pe, gobjects_num)?;

    let kind_raw = *buf.get(so.kind)?;
    if !(1..=35).contains(&kind_raw) {
        return None;
    }
    let kind = StationKind::from_u8(kind_raw)?;
    let index = read_i32(&buf, so.index)?;
    if !(-1..=40).contains(&index) {
        return None;
    }
    let state = *buf.get(so.state)?;
    if state > 3 {
        return None;
    }
    let timer = read_f32(&buf, so.timer)?;
    let progress = read_f32(&buf, so.progress)?;
    if !timer.is_finite() || !progress.is_finite() || !(-0.01..=2.0).contains(&progress) {
        return None;
    }
    let occupant = read_u64(&buf, so.occupant)?;
    if occupant != 0 && !is_canonical_ptr(occupant) {
        return None;
    }

    Some((
        StationKey { kind, index },
        StationState {
            state,
            timer,
            progress,
            occupied: occupant != 0,
        },
    ))
}

/// Reads and dual-layer validates a `TJHazard` in ONE contiguous RPM.
///
/// Doubly defeats the UE 60s GC purge corruption modes:
/// 1. Layer-1 `UObject` header validation catches freed/reused/destroyed actors;
/// 2. Layer-2 strict `Level ∈ 0.001..=2.0` rejects zeroed `Fire#0 lvl=0.00` ghosts and garbage.
pub fn read_hazard(
    mem: &dyn MemoryAccess,
    pe: &PeInfo,
    addr: u64,
    cached_index: Option<u32>,
    gobjects_num: u32,
    offsets: &ResolvedOffsets,
    expected: &ExpectedClassPtrs,
) -> Option<HazardInfo> {
    let ho = &offsets.hazard;
    let buf = mem.read_vec(addr, ho.max_read_end)?;
    validate_uobject_header(&buf, expected.tj_hazard, cached_index, pe, gobjects_num)?;

    let kind_raw = *buf.get(ho.kind)?;
    let kind = HazardKind::from_u8(kind_raw)?;
    let slot = read_i32(&buf, ho.slot)?;
    if !(-1..=64).contains(&slot) {
        return None;
    }
    let level = read_f32(&buf, ho.level)?;
    if !level.is_finite() || !(0.001..=2.0).contains(&level) {
        return None;
    }
    let progress = read_f32(&buf, ho.progress)?;
    if !progress.is_finite() || !(0.0..=2.0).contains(&progress) {
        return None;
    }

    Some(HazardInfo {
        entity_id: addr,
        kind,
        slot,
        level,
        progress,
    })
}

/// Validated `TJItem` subset used for extinguisher activity and charge tracking.
#[derive(Debug, Clone, Copy)]
pub struct ValidatedItem {
    pub kind: u8,
    pub charge: f32,
    pub active: bool,
}

/// Reads and dual-layer validates a `TJItem` in ONE contiguous RPM.
pub fn read_item(
    mem: &dyn MemoryAccess,
    pe: &PeInfo,
    addr: u64,
    cached_index: Option<u32>,
    gobjects_num: u32,
    offsets: &ResolvedOffsets,
    expected: &ExpectedClassPtrs,
) -> Option<ValidatedItem> {
    let io = &offsets.item;
    let buf = mem.read_vec(addr, io.max_read_end)?;
    validate_uobject_header(&buf, expected.tj_item, cached_index, pe, gobjects_num)?;

    let kind = *buf.get(io.kind)?;
    if kind > 53 {
        return None;
    }
    let charge = read_f32(&buf, io.charge)?;
    if !charge.is_finite() || !(-0.05..=10.0).contains(&charge) {
        return None;
    }
    let active = io.b_active.read_strict(&buf)?;

    Some(ValidatedItem {
        kind,
        charge,
        active,
    })
}

/// Reads and dual-layer validates a `TJPassenger` (header + reflected payload span, 2 RPMs).
/// Keyed by stable `entity_id = addr` (resolves `SeatIndex == -1` collision).
pub fn read_passenger(
    mem: &dyn MemoryAccess,
    pe: &PeInfo,
    addr: u64,
    cached_index: Option<u32>,
    gobjects_num: u32,
    offsets: &ResolvedOffsets,
    expected: &ExpectedClassPtrs,
) -> Option<PassengerInfo> {
    let po = &offsets.passenger;
    let mut hdr = [0u8; UOBJECT_HEADER_SIZE];
    if !mem.read_bytes(addr, &mut hdr) {
        return None;
    }
    validate_uobject_header(&hdr, expected.tj_passenger, cached_index, pe, gobjects_num)?;

    let payload_len = po.payload_end.checked_sub(po.payload_start)?;
    let payload = mem.read_vec(addr + po.payload_start as u64, payload_len)?;
    let rel = |off: usize| -> Option<usize> { off.checked_sub(po.payload_start) };

    let pstate_raw = *payload.get(rel(po.p_state)?)?;
    let state = PaxState::from_u8(pstate_raw)?;
    let seat_index = read_i32(&payload, rel(po.seat_index)?)?;
    if !(-1..=40).contains(&seat_index) {
        return None;
    }
    let belt_rel = crate::offsets::BoolFieldOffset {
        byte_offset: rel(po.belt_close.byte_offset)?,
        byte_mask: po.belt_close.byte_mask,
    };
    let buckled = belt_rel.read_strict(&payload)?;

    let satisfaction = match po.satisfaction {
        Some(off) => {
            let v = read_f32(&payload, rel(off)?)?;
            if !v.is_finite() || !(-10.0..=200.0).contains(&v) {
                return None;
            }
            Some(v)
        }
        None => None,
    };
    let need = po
        .need
        .and_then(rel)
        .and_then(|r| payload.get(r).copied())
        .and_then(PaxNeed::from_u8);
    let asleep = po.b_asleep.and_then(|bf| {
        let r = crate::offsets::BoolFieldOffset {
            byte_offset: rel(bf.byte_offset)?,
            byte_mask: bf.byte_mask,
        };
        r.read_strict(&payload)
    });

    Some(PassengerInfo {
        entity_id: addr,
        state,
        seat_index,
        buckled,
        satisfaction,
        need,
        asleep,
    })
}

/// Validated `TJCrew` pointer snapshot.
#[derive(Debug, Clone, Copy)]
pub struct ValidatedCrew {
    pub entity_id: u64,
    pub seat_ptr: u64,
}

/// Reads and Layer-1 validates a `TJCrew` (header + payload span, 2 RPMs).
pub fn read_crew(
    mem: &dyn MemoryAccess,
    pe: &PeInfo,
    addr: u64,
    cached_index: Option<u32>,
    gobjects_num: u32,
    offsets: &ResolvedOffsets,
    expected: &ExpectedClassPtrs,
) -> Option<ValidatedCrew> {
    let co = &offsets.crew;
    let mut hdr = [0u8; UOBJECT_HEADER_SIZE];
    if !mem.read_bytes(addr, &mut hdr) {
        return None;
    }
    validate_uobject_header(&hdr, expected.tj_crew, cached_index, pe, gobjects_num)?;

    let len = co.payload_end.checked_sub(co.payload_start)?;
    let payload = mem.read_vec(addr + co.payload_start as u64, len)?;
    let seat_ptr = read_u64(&payload, co.seat - co.payload_start)?;

    Some(ValidatedCrew {
        entity_id: addr,
        seat_ptr,
    })
}

/// Resolves `crew.Seat` pointer to a validated [`SeatRef`].
pub fn resolve_seat_ref(
    mem: &dyn MemoryAccess,
    pe: &PeInfo,
    seat_ptr: u64,
    station_keys: &std::collections::HashMap<u64, StationKey>,
    gobjects_num: u32,
    offsets: &ResolvedOffsets,
    expected: &ExpectedClassPtrs,
) -> SeatRef {
    if seat_ptr == 0 {
        return SeatRef::None;
    }
    if let Some(key) = station_keys.get(&seat_ptr) {
        return station_key_to_seat_ref(*key);
    }
    if !is_canonical_ptr(seat_ptr) {
        return SeatRef::None;
    }
    match read_station(mem, pe, seat_ptr, None, gobjects_num, offsets, expected) {
        Some((key, _)) => station_key_to_seat_ref(key),
        None => SeatRef::None,
    }
}

#[inline]
pub fn station_key_to_seat_ref(key: StationKey) -> SeatRef {
    match key.kind {
        StationKind::PilotSeat => SeatRef::PilotSeat,
        StationKind::CopilotSeat => SeatRef::CopilotSeat,
        StationKind::Seat => SeatRef::PassengerSeat(key.index),
        other => SeatRef::Other(other as u8),
    }
}

/// Reads the local player's current `TJCrew` pawn pointer from a validated `TJPlayerController`.
pub fn read_pc_pawn(
    mem: &dyn MemoryAccess,
    pe: &PeInfo,
    pc_addr: u64,
    cached_index: Option<u32>,
    gobjects_num: u32,
    offsets: &ResolvedOffsets,
    expected: &ExpectedClassPtrs,
) -> Option<u64> {
    let pco = &offsets.player_controller;
    let mut hdr = [0u8; UOBJECT_HEADER_SIZE];
    if !mem.read_bytes(pc_addr, &mut hdr) {
        return None;
    }
    validate_uobject_header(
        &hdr,
        expected.tj_player_controller,
        cached_index,
        pe,
        gobjects_num,
    )?;

    let pawn = mem.read_u64(pc_addr + pco.pawn as u64).unwrap_or(0);
    if is_canonical_ptr(pawn) {
        return Some(pawn);
    }
    if let Some(ack_off) = pco.acknowledged_pawn {
        let ack = mem.read_u64(pc_addr + ack_off as u64).unwrap_or(0);
        if is_canonical_ptr(ack) {
            return Some(ack);
        }
    }
    None
}

/// Selects the local player's `TJPlayerController` on standalone, client, or multiplayer
/// Listen-Server Host (`N × TJPlayerController`).
///
/// Strict priority order:
/// 1. When `pcs.len() == 1`, return that single PC directly.
/// 2. Primary: PC whose `Player` pointer is non-null, passes Layer-1 `UObject` check, and
///    matches `LocalPlayer` / `TJLocalPlayer` (either by `ClassPrivate` pointer or class name
///    ending with `"LocalPlayer"`).
/// 3. Secondary: PC whose `NetConnection` is `0`.
/// 4. Final fallback: `tracing::warn!` and pick the PC with lowest `InternalIndex`.
pub fn select_local_player_controller(
    mem: &dyn MemoryAccess,
    pe: &PeInfo,
    pcs: &[(u64, u32)],
    gobjects_num: u32,
    offsets: &ResolvedOffsets,
    expected: &ExpectedClassPtrs,
    mut class_name_of: impl FnMut(u64) -> Option<String>,
) -> Option<(u64, u32)> {
    if pcs.is_empty() {
        return None;
    }
    if pcs.len() == 1 {
        return Some(pcs[0]);
    }

    let pco = &offsets.player_controller;
    let mut hdr = [0u8; UOBJECT_HEADER_SIZE];
    let mut player_hdr = [0u8; UOBJECT_HEADER_SIZE];

    // 1. Primary: Player -> ULocalPlayer / TJLocalPlayer.
    if let Some(player_off) = pco.player {
        for &(pc_addr, idx) in pcs {
            if !mem.read_bytes(pc_addr, &mut hdr) {
                continue;
            }
            if validate_uobject_header(
                &hdr,
                expected.tj_player_controller,
                Some(idx),
                pe,
                gobjects_num,
            )
            .is_none()
            {
                continue;
            }
            let Some(player_ptr) = mem.read_u64(pc_addr + player_off as u64) else {
                continue;
            };
            if !is_canonical_ptr(player_ptr) || !mem.read_bytes(player_ptr, &mut player_hdr) {
                continue;
            }
            let p_vt = u64::from_le_bytes(player_hdr[0x00..0x08].try_into().unwrap());
            let p_flags = u32::from_le_bytes(player_hdr[0x08..0x0C].try_into().unwrap());
            let p_cls = u64::from_le_bytes(player_hdr[0x10..0x18].try_into().unwrap());
            if !pe.is_vtable_valid(p_vt) || (p_flags & FORBIDDEN_OBJ_FLAGS) != 0 {
                continue;
            }
            let is_local = expected.is_local_player_class(p_cls)
                || (is_canonical_ptr(p_cls)
                    && class_name_of(p_cls).is_some_and(|n| n.ends_with("LocalPlayer")));
            if is_local {
                return Some((pc_addr, idx));
            }
        }
    }

    // 2. Secondary: NetConnection == 0 (remote clients own a non-null UNetConnection on host).
    if let Some(nc_off) = pco.net_connection {
        for &(pc_addr, idx) in pcs {
            if !mem.read_bytes(pc_addr, &mut hdr) {
                continue;
            }
            if validate_uobject_header(
                &hdr,
                expected.tj_player_controller,
                Some(idx),
                pe,
                gobjects_num,
            )
            .is_none()
            {
                continue;
            }
            if let Some(0) = mem.read_u64(pc_addr + nc_off as u64) {
                return Some((pc_addr, idx));
            }
        }
    }

    // 3. Final fallback: lowest InternalIndex (host PC is spawned before remote client PCs).
    let chosen = pcs.iter().copied().min_by_key(|&(_, idx)| idx)?;
    tracing::warn!(
        pc_count = pcs.len(),
        chosen_addr = format_args!("0x{:x}", chosen.0),
        chosen_idx = chosen.1,
        "multiple TJPlayerControllers present without LocalPlayer/NetConnection match; falling back to lowest InternalIndex"
    );
    Some(chosen)
}

/// Disambiguates multiple live `TJGameState` instances (e.g., during SeamlessTravel):
/// prefers the one pointing to a valid canonical `TJPlane*`, tiebreaking by highest `InternalIndex`.
pub fn select_active_game_state(
    mem: &dyn MemoryAccess,
    pe: &PeInfo,
    game_states: &[(u64, u32)],
    gobjects_num: u32,
    offsets: &ResolvedOffsets,
    expected: &ExpectedClassPtrs,
) -> Option<(u64, u32)> {
    if game_states.is_empty() {
        return None;
    }
    if game_states.len() == 1 {
        return Some(game_states[0]);
    }
    game_states
        .iter()
        .copied()
        .filter_map(|(addr, idx)| {
            let gs = read_game_state(mem, pe, addr, Some(idx), gobjects_num, offsets, expected)?;
            let has_valid_plane = gs.plane_ptr != 0
                && read_plane(mem, pe, gs.plane_ptr, None, gobjects_num, offsets, expected)
                    .is_some();
            Some(((has_valid_plane, idx), (addr, idx)))
        })
        .max_by_key(|(rank, _)| *rank)
        .map(|(_, pair)| pair)
}

/// Builds a `StationMap` and pointer->key lookup table for a slice of cached stations.
pub fn read_all_stations(
    mem: &dyn MemoryAccess,
    pe: &PeInfo,
    stations: &[(u64, u32)],
    gobjects_num: u32,
    offsets: &ResolvedOffsets,
    expected: &ExpectedClassPtrs,
) -> (StationMap, std::collections::HashMap<u64, StationKey>) {
    let mut map = StationMap::new();
    let mut by_addr = std::collections::HashMap::with_capacity(stations.len());
    for &(addr, idx) in stations {
        if let Some((key, state)) =
            read_station(mem, pe, addr, Some(idx), gobjects_num, offsets, expected)
        {
            by_addr.insert(addr, key);
            map.insert(key, state);
        }
    }
    (map, by_addr)
}

#[inline]
fn read_tarray_header(buf: &[u8], off: usize, max_len: usize) -> Option<(u64, usize)> {
    let ptr = read_u64(buf, off)?;
    let num = read_i32(buf, off + 8)?;
    let max = read_i32(buf, off + 12)?;
    if num == 0 {
        return Some((0, 0));
    }
    if num < 0 || num > max || num as usize > max_len || !is_canonical_ptr_4(ptr) {
        return None;
    }
    Some((ptr, num as usize))
}

#[inline]
fn read_i16(buf: &[u8], off: usize) -> Option<i16> {
    let s = buf.get(off..off + 2)?;
    Some(i16::from_le_bytes([s[0], s[1]]))
}

#[inline]
fn read_i32(buf: &[u8], off: usize) -> Option<i32> {
    let s = buf.get(off..off + 4)?;
    Some(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

#[inline]
fn read_u64(buf: &[u8], off: usize) -> Option<u64> {
    let s = buf.get(off..off + 8)?;
    Some(u64::from_le_bytes([
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
    ]))
}

#[inline]
fn read_f32(buf: &[u8], off: usize) -> Option<f32> {
    let s = buf.get(off..off + 4)?;
    Some(f32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

#[inline]
fn read_f64(buf: &[u8], off: usize) -> Option<f64> {
    let s = buf.get(off..off + 8)?;
    Some(f64::from_le_bytes([
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
    ]))
}

#[inline]
fn read_f32_finite_range(buf: &[u8], off: usize, lo: f32, hi: f32) -> Option<f32> {
    let v = read_f32(buf, off)?;
    if v.is_finite() && (lo..=hi).contains(&v) {
        Some(v)
    } else {
        None
    }
}

#[inline]
fn read_vec3_f64(buf: &[u8], off: usize) -> Option<[f64; 3]> {
    Some([
        read_f64(buf, off)?,
        read_f64(buf, off + 8)?,
        read_f64(buf, off + 16)?,
    ])
}
