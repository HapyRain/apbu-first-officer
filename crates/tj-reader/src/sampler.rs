//! Single-thread layered polling scheduler (10 Hz / 2 Hz / 1 Hz), `world_epoch` tracker,
//! and reconnect state machine implementing [`tj_core::SnapshotSource`].

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tj_core::{
    AttachStatus, CrewInfo, FlightPhase, GameSnapshot, PassengerInfo, SeatRef, SnapshotSource,
    SourceEvent, StationKey, Waypoint, WeatherCell,
};

use crate::cache::ScanCache;
use crate::error::ReaderError;
use crate::fname::FNamePool;
use crate::gobjects::{FilteredWorldObjects, GObjects, RawObjHeader};
use crate::memory::MemoryAccess;
use crate::offsets::{ExpectedClassPtrs, ResolvedOffsets};
use crate::pe::PeInfo;
use crate::reflect::resolve_all_offsets;
use crate::validator::{
    build_contract_info, read_all_stations, read_crew, read_game_state, read_hazard, read_item,
    read_passenger, read_pc_pawn, read_plane, read_waypoints, read_weather_cells,
    resolve_seat_ref, select_active_game_state, select_local_player_controller,
};

/// `ETJItem::Extinguisher == 1` (empirically verified against live UE 5.8 sessions).
const ITEM_KIND_EXTINGUISHER: u8 = 1;
const MAX_CONSECUTIVE_RPM_FAILURES: u32 = 10;
const RESCAN_MIN_INTERVAL_MS: u64 = 250;
const RESCAN_BACKOFF_INTERVAL_MS: u64 = 1_000;
const SLEEP_SLICE_MS: u64 = 25;
/// Scheduled Tier-C cadence while no world is loaded (Main Menu): 1 s.
const TIER_C_SEARCH_MS: u64 = 1_000;
/// Scheduled Tier-C cadence once a world is active: 2 s (phase/world transitions still trigger
/// an immediate rescan via the 250 ms-cooldown urgent path).
const TIER_C_STEADY_MS: u64 = 2_000;
/// Backoff multipliers while searching for the game process: ×1 → ×2 → ×3 → ×5 (capped).
/// With the default `search_poll_ms = 1000` that is 1 s → 2 s → 3 s → 5 s.
const SEARCH_BACKOFF_MULT: [u64; 4] = [1, 2, 3, 5];

/// Delay before the next "is the game running?" process enumeration.
#[inline]
fn search_backoff_ms(base_ms: u64, miss_streak: u32) -> u64 {
    let mult = SEARCH_BACKOFF_MULT[(miss_streak as usize).min(SEARCH_BACKOFF_MULT.len() - 1)];
    base_ms.max(1).saturating_mul(mult)
}

/// Runtime configuration for [`LiveMemorySource`].
#[derive(Debug, Clone)]
pub struct ReaderConfig {
    pub target_exe: String,
    pub cache_path: PathBuf,
    pub boot_grace_ms: u64,
    pub search_poll_ms: u64,
    pub tick_ms: u64,
}

impl ReaderConfig {
    pub fn with_cache_dir(cache_dir: PathBuf) -> Self {
        Self {
            target_exe: "TrashJet-Win64-Shipping.exe".into(),
            cache_path: cache_dir.join("scan_cache.json"),
            boot_grace_ms: 15_000,
            search_poll_ms: 1_000,
            tick_ms: 100,
        }
    }

    pub fn default_cache_path() -> PathBuf {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            PathBuf::from(local).join("APBUFirstOfficer").join("scan_cache.json")
        } else {
            PathBuf::from("scan_cache.json")
        }
    }
}

impl Default for ReaderConfig {
    fn default() -> Self {
        Self {
            target_exe: "TrashJet-Win64-Shipping.exe".into(),
            cache_path: Self::default_cache_path(),
            boot_grace_ms: 15_000,
            search_poll_ms: 1_000,
            tick_ms: 100,
        }
    }
}

/// Outcome of a single [`LayeredSampler::step`] call.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub enum SampleStep {
    Event(SourceEvent),
    Idle,
    Disconnected { reason: String },
}

/// Pure, generic 10 Hz / 2 Hz / 1 Hz sampler testable completely offline against `MockMemory`.
pub struct LayeredSampler<M: MemoryAccess> {
    pub mem: M,
    pub pe: PeInfo,
    pub fname: FNamePool,
    pub gobjects: GObjects,
    pub expected: ExpectedClassPtrs,
    pub offsets: ResolvedOffsets,

    pub world_epoch: u64,
    pub seq: u64,
    tick: u64,
    last_rescan_ms: u64,
    last_tier_c_ms: Option<u64>,
    need_tier_b_immediate: bool,
    consecutive_failures: u32,
    gobj_fail_streak: u32,
    gs_fail_streak: u32,
    empty_gs_streak: u8,
    pending_urgent_rescan: bool,
    plane_miss_streak: u32,
    seat_miss_streak: u32,

    // Cached entity lists from Tier C (1 Hz)
    active_gs: Option<(u64, u32)>,
    last_plane_ptr: u64,
    last_phase: Option<FlightPhase>,
    last_phase_start: Option<f32>,
    local_pc: Option<(u64, u32)>,
    stations: Vec<(u64, u32)>,
    hazards: Vec<(u64, u32)>,
    passengers: Vec<(u64, u32)>,
    items: Vec<(u64, u32)>,
    crews: Vec<(u64, u32)>,

    // Cached Tier B results (2 Hz)
    pax_telemetry_available: bool,
    cached_passengers: Vec<PassengerInfo>,
    cached_crews: Vec<CrewInfo>,
    cached_crew_count: u8,
    cached_ext_active: bool,
    cached_ext_charges: Vec<f32>,

    // Contract array cache (invalidated when seed/distance_km changes)
    last_contract_key: Option<(i32, u32)>,
    cached_cells: Vec<WeatherCell>,
    cached_waypoints: Vec<Waypoint>,

    // Reusable scratch buffers for the Tier-C full rescan (avoid per-second reallocation)
    scan_items: Vec<(u32, u64)>,
    scan_headers: Vec<RawObjHeader>,
    scan_chunk_buf: Vec<u8>,
    scan_block_buf: Vec<u8>,
    filtered_scratch: FilteredWorldObjects,
}

impl<M: MemoryAccess> LayeredSampler<M> {
    pub fn new(
        mem: M,
        pe: PeInfo,
        fname: FNamePool,
        gobjects: GObjects,
        expected: ExpectedClassPtrs,
        offsets: ResolvedOffsets,
        initial_world_epoch: u64,
    ) -> Self {
        Self {
            mem,
            pe,
            fname,
            gobjects,
            expected,
            offsets,
            world_epoch: initial_world_epoch,
            seq: 0,
            tick: 0,
            last_rescan_ms: 0,
            last_tier_c_ms: None,
            need_tier_b_immediate: true,
            consecutive_failures: 0,
            gobj_fail_streak: 0,
            gs_fail_streak: 0,
            empty_gs_streak: 0,
            pending_urgent_rescan: false,
            plane_miss_streak: 0,
            seat_miss_streak: 0,
            active_gs: None,
            last_plane_ptr: 0,
            last_phase: None,
            last_phase_start: None,
            local_pc: None,
            stations: Vec::new(),
            hazards: Vec::new(),
            passengers: Vec::new(),
            items: Vec::new(),
            crews: Vec::new(),
            pax_telemetry_available: false,
            cached_passengers: Vec::new(),
            cached_crews: Vec::new(),
            cached_crew_count: 0,
            cached_ext_active: false,
            cached_ext_charges: Vec::new(),
            last_contract_key: None,
            cached_cells: Vec::new(),
            cached_waypoints: Vec::new(),
            scan_items: Vec::new(),
            scan_headers: Vec::new(),
            scan_chunk_buf: Vec::new(),
            scan_block_buf: Vec::new(),
            filtered_scratch: FilteredWorldObjects::default(),
        }
    }

    /// Runs a single scheduler tick (10 Hz cadence in production).
    pub fn step(&mut self, now_ms: u64) -> SampleStep {
        if !self.mem.is_process_alive() {
            return SampleStep::Disconnected {
                reason: format!("process {} exited", self.mem.pid()),
            };
        }

        let current_tick = self.tick;
        self.tick = self.tick.wrapping_add(1);

        // Tier C: initial scan + every 1 s while searching for a world (Main Menu), or every 2 s
        // once a world is active. Transitions still trigger immediate rescans below.
        let tier_c_interval = if self.active_gs.is_some() {
            TIER_C_STEADY_MS
        } else {
            TIER_C_SEARCH_MS
        };
        let tier_c_due = self
            .last_tier_c_ms
            .is_none_or(|t| now_ms.saturating_sub(t) >= tier_c_interval);
        if tier_c_due {
            match self.run_tier_c(now_ms) {
                Ok(Some(event)) => return SampleStep::Event(event),
                Ok(None) => {}
                Err(reason) => return SampleStep::Disconnected { reason },
            }
        }

        let Some((gs_addr, gs_idx)) = self.active_gs else {
            // In Main Menu (no TJGameState): stay idle while 1 Hz Tier C watches for match entry.
            return SampleStep::Idle;
        };

        // Tier A (10 Hz): GameState + Plane + Stations + Hazards + local seat.
        let Some(gs) = read_game_state(
            &self.mem,
            &self.pe,
            gs_addr,
            Some(gs_idx),
            self.gobjects.num_elements,
            &self.offsets,
            &self.expected,
        ) else {
            self.gs_fail_streak += 1;
            self.consecutive_failures += 1;
            if self.consecutive_failures >= MAX_CONSECUTIVE_RPM_FAILURES {
                return SampleStep::Disconnected {
                    reason: "exceeded consecutive RPM failure threshold reading TJGameState".into(),
                };
            }
            if self.gs_fail_streak >= 3 && self.can_rescan_after(now_ms, RESCAN_MIN_INTERVAL_MS) {
                match self.run_tier_c(now_ms) {
                    Ok(Some(event)) => return SampleStep::Event(event),
                    Ok(None) => {}
                    Err(reason) => return SampleStep::Disconnected { reason },
                }
            }
            return SampleStep::Idle;
        };
        self.gs_fail_streak = 0;
        self.consecutive_failures = 0;

        // Detect world/plane/phase-rewind transitions -> world_epoch bump.
        let mut urgent_rescan = false;
        let mut backoff_rescan = false;
        if let Some(prev_phase) = self.last_phase {
            if prev_phase != gs.phase {
                urgent_rescan = true;
            }
        }
        if let Some(prev_ps) = self.last_phase_start {
            if gs.phase != FlightPhase::Lobby && gs.phase_start < prev_ps - 5.0 {
                self.bump_world_epoch();
                urgent_rescan = true;
            }
        }
        if self.last_plane_ptr != 0 && gs.plane_ptr != 0 && self.last_plane_ptr != gs.plane_ptr {
            self.bump_world_epoch();
            self.last_contract_key = None;
            urgent_rescan = true;
        }
        if gs.plane_ptr != 0 {
            self.last_plane_ptr = gs.plane_ptr;
        }
        self.last_phase = Some(gs.phase);
        self.last_phase_start = Some(gs.phase_start);

        // Read & validate TJPlane if non-null.
        let plane = if gs.plane_ptr != 0 {
            match read_plane(
                &self.mem,
                &self.pe,
                gs.plane_ptr,
                None,
                self.gobjects.num_elements,
                &self.offsets,
                &self.expected,
            ) {
                Some(p) => {
                    self.plane_miss_streak = 0;
                    Some(p)
                }
                None => {
                    self.plane_miss_streak = self.plane_miss_streak.saturating_add(1);
                    if self.plane_miss_streak == 1 {
                        urgent_rescan = true;
                    } else {
                        backoff_rescan = true;
                    }
                    None
                }
            }
        } else {
            self.plane_miss_streak = 0;
            None
        };

        // Re-read contract arrays only when (seed, distance_km) changes.
        let c_key = (gs.seed, gs.distance_km.to_bits());
        if self.last_contract_key != Some(c_key) {
            self.cached_cells = read_weather_cells(&self.mem, &gs.raw_contract, &self.offsets);
            self.cached_waypoints =
                read_waypoints(&self.mem, &gs.raw_contract, gs.distance_km, &self.offsets);
            self.last_contract_key = Some(c_key);
        }
        let contract = build_contract_info(
            &gs,
            self.cached_cells.clone(),
            self.cached_waypoints.clone(),
        );

        let (station_map, station_by_addr) = read_all_stations(
            &self.mem,
            &self.pe,
            &self.stations,
            self.gobjects.num_elements,
            &self.offsets,
            &self.expected,
        );

        let mut hazards = Vec::with_capacity(self.hazards.len());
        for &(ha, idx) in &self.hazards {
            if let Some(h) = read_hazard(
                &self.mem,
                &self.pe,
                ha,
                Some(idx),
                self.gobjects.num_elements,
                &self.offsets,
                &self.expected,
            ) {
                hazards.push(h);
            }
        }

        // Local player pawn -> seat.
        let local_pawn_ptr = self.local_pc.and_then(|(pc_addr, idx)| {
            read_pc_pawn(
                &self.mem,
                &self.pe,
                pc_addr,
                Some(idx),
                self.gobjects.num_elements,
                &self.offsets,
                &self.expected,
            )
        });
        let local_seat = match local_pawn_ptr {
            Some(crew_addr) => match read_crew(
                &self.mem,
                &self.pe,
                crew_addr,
                None,
                self.gobjects.num_elements,
                &self.offsets,
                &self.expected,
            ) {
                Some(crew) => {
                    if crew.seat_ptr != 0 && !station_by_addr.contains_key(&crew.seat_ptr) {
                        self.seat_miss_streak = self.seat_miss_streak.saturating_add(1);
                        if self.seat_miss_streak == 1 {
                            urgent_rescan = true;
                        } else {
                            backoff_rescan = true;
                        }
                    } else {
                        self.seat_miss_streak = 0;
                    }
                    resolve_seat_ref(
                        &self.mem,
                        &self.pe,
                        crew.seat_ptr,
                        &station_by_addr,
                        self.gobjects.num_elements,
                        &self.offsets,
                        &self.expected,
                    )
                }
                None => {
                    self.seat_miss_streak = 0;
                    SeatRef::None
                }
            },
            None => {
                self.seat_miss_streak = 0;
                SeatRef::None
            }
        };

        // Tier B (2 Hz) + immediate after world_epoch bump.
        if self.need_tier_b_immediate || current_tick % 5 == 0 {
            self.run_tier_b(&station_by_addr, local_pawn_ptr);
            self.need_tier_b_immediate = false;
        }

        // Event-driven rescan (250 ms cooldown for transitions/first miss; 1000 ms backoff for repeats).
        let urgent_due = urgent_rescan || self.pending_urgent_rescan;
        let should_rescan = if urgent_due {
            if self.can_rescan_after(now_ms, RESCAN_MIN_INTERVAL_MS) {
                self.pending_urgent_rescan = false;
                true
            } else {
                // Remember deferred urgent transition so it fires as soon as cooldown expires.
                self.pending_urgent_rescan = true;
                false
            }
        } else if backoff_rescan {
            self.can_rescan_after(now_ms, RESCAN_BACKOFF_INTERVAL_MS)
        } else {
            false
        };
        if should_rescan {
            let prev_gs = self.active_gs;
            match self.run_tier_c(now_ms) {
                Ok(Some(event)) => return SampleStep::Event(event),
                Ok(None) if self.active_gs != prev_gs => return SampleStep::Idle,
                Ok(None) => {}
                Err(reason) => return SampleStep::Disconnected { reason },
            }
        }

        self.consecutive_failures = 0;
        self.seq = self.seq.wrapping_add(1);

        let (flight, window_broken, window_patched, birds_vec, threat) = match plane {
            Some(p) => (
                Some(p.flight),
                p.window_broken,
                p.window_patched,
                p.birds_vec,
                p.threat,
            ),
            None => (None, 0, 0, None, None),
        };

        let snapshot = GameSnapshot {
            seq: self.seq,
            world_epoch: self.world_epoch,
            captured_at_ms: now_ms,
            phase: gs.phase,
            phase_start: gs.phase_start,
            money: Some(gs.money),
            quota: gs.quota,
            quota_earned: gs.quota_earned,
            flights_left: Some(gs.flights_left),
            seats_taken: Some(gs.seats_taken),
            gate_open: gs.gate_open,
            contract: Some(contract),
            flight,
            local_seat,
            crew_count: self.cached_crew_count,
            crews: self.cached_crews.clone(),
            pax_telemetry_available: self.pax_telemetry_available,
            stations: station_map,
            hazards,
            threat,
            window_broken,
            window_patched,
            birds_vec,
            passengers: self.cached_passengers.clone(),
            extinguishers_active: Some(self.cached_ext_active),
            active_extinguisher_charges: self.cached_ext_charges.clone(),
        };

        SampleStep::Event(SourceEvent::Snapshot(snapshot))
    }

    fn run_tier_b(
        &mut self,
        station_by_addr: &HashMap<u64, StationKey>,
        local_pawn_ptr: Option<u64>,
    ) {
        // Tier-B lists are all-or-nothing: a single transient read/validation failure must not
        // shrink the passenger/crew list for this cycle. Dropping an unbuckled passenger (or a
        // crew member) here would make the checklist announce "ready for takeoff" or flip the
        // Solo/Multi session mode until the next cycle.
        let mut pax = Vec::with_capacity(self.passengers.len());
        let mut pax_complete = true;
        for &(pa, idx) in &self.passengers {
            match read_passenger(
                &self.mem,
                &self.pe,
                pa,
                Some(idx),
                self.gobjects.num_elements,
                &self.offsets,
                &self.expected,
            ) {
                Some(p) => pax.push(p),
                None => {
                    pax_complete = false;
                    break;
                }
            }
        }
        if pax_complete {
            pax.sort_by_key(|p| (p.seat_index, p.entity_id));
            self.cached_passengers = pax;
            self.pax_telemetry_available = true;
        } else {
            tracing::debug!(
                expected = self.passengers.len(),
                "incomplete passenger read; keeping previous Tier-B passenger cache"
            );
        }

        let mut ext_active = false;
        let mut ext_charges = Vec::new();
        let mut items_complete = true;
        for &(ia, idx) in &self.items {
            let Some(item) = read_item(
                &self.mem,
                &self.pe,
                ia,
                Some(idx),
                self.gobjects.num_elements,
                &self.offsets,
                &self.expected,
            ) else {
                items_complete = false;
                break;
            };
            if item.kind == ITEM_KIND_EXTINGUISHER && item.active {
                ext_active = true;
                ext_charges.push(item.charge);
            }
        }
        if items_complete {
            self.cached_ext_active = ext_active;
            self.cached_ext_charges = ext_charges;
        }

        let mut crews = Vec::with_capacity(self.crews.len());
        let mut crews_complete = true;
        for &(ca, idx) in &self.crews {
            let Some(c) = read_crew(
                &self.mem,
                &self.pe,
                ca,
                Some(idx),
                self.gobjects.num_elements,
                &self.offsets,
                &self.expected,
            ) else {
                crews_complete = false;
                break;
            };
            let seat = resolve_seat_ref(
                &self.mem,
                &self.pe,
                c.seat_ptr,
                station_by_addr,
                self.gobjects.num_elements,
                &self.offsets,
                &self.expected,
            );
            crews.push(CrewInfo {
                entity_id: c.entity_id,
                seat,
                is_local: local_pawn_ptr == Some(ca),
            });
        }
        if crews_complete {
            self.cached_crew_count = crews.len().min(u8::MAX as usize) as u8;
            self.cached_crews = crews;
        } else {
            tracing::debug!(
                expected = self.crews.len(),
                "incomplete crew read; keeping previous Tier-B crew cache"
            );
        }
    }

    /// Runs a Tier-C world rescan. Returns `Ok(Some(SourceEvent::WorldUnloaded))` if
    /// `TJGameState` just disappeared (Main Menu transition).
    pub fn run_tier_c(&mut self, now_ms: u64) -> Result<Option<SourceEvent>, String> {
        self.last_rescan_ms = now_ms;
        self.last_tier_c_ms = Some(now_ms);
        if !self.gobjects.refresh_header(&self.mem, self.pe.module_base) {
            self.gobj_fail_streak += 1;
            if self.gobj_fail_streak >= MAX_CONSECUTIVE_RPM_FAILURES {
                return Err("GUObjectArray header unreadable".into());
            }
            return Ok(None);
        }

        let mut filtered = std::mem::take(&mut self.filtered_scratch);
        let scan_result = self.gobjects.scan_filtered_reusing(
            &self.mem,
            &self.pe,
            &mut self.fname,
            &self.expected,
            &mut self.scan_items,
            &mut self.scan_headers,
            &mut self.scan_chunk_buf,
            &mut self.scan_block_buf,
            &mut filtered,
        );
        if let Err(e) = scan_result {
            self.filtered_scratch = filtered;
            self.gobj_fail_streak += 1;
            tracing::debug!(
                streak = self.gobj_fail_streak,
                error = %e,
                "incomplete Tier-C GUObjectArray scan; preserving previous world tables"
            );
            if self.gobj_fail_streak >= MAX_CONSECUTIVE_RPM_FAILURES {
                return Err(e.to_string());
            }
            return Ok(None);
        }
        self.gobj_fail_streak = 0;

        let new_gs = select_active_game_state(
            &self.mem,
            &self.pe,
            &filtered.game_states,
            self.gobjects.num_elements,
            &self.offsets,
            &self.expected,
        );

        let local_pc = {
            let mem_ref = &self.mem;
            let pe_ref = &self.pe;
            let fname_ref = &mut self.fname;
            select_local_player_controller(
                mem_ref,
                pe_ref,
                &filtered.player_controllers,
                self.gobjects.num_elements,
                &self.offsets,
                &self.expected,
                |cls_ptr| {
                    let mut hdr = [0u8; crate::gobjects::UOBJECT_HEADER_SIZE];
                    if !mem_ref.read_bytes(cls_ptr, &mut hdr) {
                        return None;
                    }
                    let nidx = u32::from_le_bytes(hdr[0x18..0x1C].try_into().ok()?);
                    let nnum = u32::from_le_bytes(hdr[0x1C..0x20].try_into().ok()?);
                    fname_ref.resolve(mem_ref, nidx, nnum)
                },
            )
        };

        let old_gs = self.active_gs;
        if old_gs.is_some() && new_gs.is_none() {
            // Require two consecutive empty Tier-C scans before declaring WorldUnloaded so a
            // single transient TJGameState read miss never wipes live flight state. Schedule an
            // urgent follow-up scan so genuine teardown confirms within ~250 ms.
            self.empty_gs_streak = self.empty_gs_streak.saturating_add(1);
            if self.empty_gs_streak < 2 {
                self.pending_urgent_rescan = true;
                self.filtered_scratch = filtered;
                tracing::debug!("single Tier-C scan missed TJGameState; preserving world state");
                return Ok(None);
            }
        }
        self.empty_gs_streak = 0;

        self.active_gs = new_gs;
        self.local_pc = local_pc;
        // Swap so the previous live Vec allocations become next scan's scratch capacity.
        std::mem::swap(&mut self.stations, &mut filtered.stations);
        std::mem::swap(&mut self.hazards, &mut filtered.hazards);
        std::mem::swap(&mut self.passengers, &mut filtered.passengers);
        std::mem::swap(&mut self.items, &mut filtered.items);
        std::mem::swap(&mut self.crews, &mut filtered.crews);
        self.filtered_scratch = filtered;

        match (old_gs, new_gs) {
            (Some(_), None) => {
                // World unloaded (player returned to Main Menu / level teardown).
                self.bump_world_epoch();
                self.clear_world_caches();
                Ok(Some(SourceEvent::WorldUnloaded {
                    world_epoch: self.world_epoch,
                    captured_at_ms: now_ms,
                }))
            }
            (None, Some(_)) => {
                self.bump_world_epoch();
                self.clear_world_caches();
                Ok(None)
            }
            (Some((old_addr, _)), Some((new_addr, _))) if old_addr != new_addr => {
                self.bump_world_epoch();
                self.clear_world_caches();
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    fn bump_world_epoch(&mut self) {
        self.world_epoch = self.world_epoch.wrapping_add(1);
        self.need_tier_b_immediate = true;
    }

    fn clear_world_caches(&mut self) {
        self.empty_gs_streak = 0;
        self.pending_urgent_rescan = false;
        self.last_plane_ptr = 0;
        self.last_phase = None;
        self.last_phase_start = None;
        self.last_contract_key = None;
        self.plane_miss_streak = 0;
        self.seat_miss_streak = 0;
        self.cached_cells.clear();
        self.cached_waypoints.clear();
        self.cached_passengers.clear();
        self.cached_crews.clear();
        self.cached_crew_count = 0;
        self.cached_ext_active = false;
        self.cached_ext_charges.clear();
        self.pax_telemetry_available = false;
        self.need_tier_b_immediate = true;
    }

    #[inline]
    fn can_rescan_after(&self, now_ms: u64, min_interval_ms: u64) -> bool {
        now_ms.saturating_sub(self.last_rescan_ms) >= min_interval_ms
    }
}

/// Performs the full attach + discovery + 15s health-gate check + reflection pipeline
/// on any [`MemoryAccess`] implementation.
pub fn try_attach_and_reflect<M: MemoryAccess>(
    mem: &M,
    cache: &mut ScanCache,
    cache_path: &std::path::Path,
) -> Result<(PeInfo, FNamePool, GObjects, ExpectedClassPtrs, ResolvedOffsets), ReaderError> {
    let pe = PeInfo::parse_from_memory(mem)?;

    let (cached_fname_rva, cached_gobj_rva) = if let Some(pid_ent) =
        cache.lookup_pid(mem.pid(), mem.creation_time(), mem.module_base())
    {
        (
            Some(pid_ent.fname_pool_blocks_rva),
            Some(pid_ent.gobjects_rva),
        )
    } else if let Some(build_ent) = cache.lookup_build(&pe.build_fingerprint) {
        (
            Some(build_ent.fname_pool_blocks_rva),
            Some(build_ent.gobjects_rva),
        )
    } else {
        (None, None)
    };

    let mut fname = FNamePool::discover(mem, &pe, cached_fname_rva)?;
    let gobjects = GObjects::discover(mem, &pe, cached_gobj_rva)?;

    let (health, headers, cls_names) = gobjects.evaluate_health_gate(mem, &pe, &mut fname)?;
    if !health.passed {
        return Err(ReaderError::BootNotReady {
            reason: format!(
                "num_elements={}, sampled={}, valid_rate={:.1}%, core_classes={}",
                health.num_elements,
                health.sampled_objects,
                health.valid_rate * 100.0,
                health.has_core_classes
            ),
        });
    }

    let bundle = resolve_all_offsets(mem, &pe, &mut fname, &headers, &cls_names)?;
    cache.record(
        mem.pid(),
        mem.creation_time(),
        mem.module_base(),
        pe.build_fingerprint.clone(),
        fname.blocks_rva,
        gobjects.gobjects_rva,
    );
    if let Err(e) = cache.save(cache_path) {
        tracing::warn!(error = %e, "failed to persist scan_cache.json");
    }
    Ok((
        pe,
        fname,
        gobjects,
        bundle.expected_classes,
        bundle.offsets,
    ))
}

#[cfg(windows)]
enum ReaderState {
    Searching {
        emit_pending: bool,
        /// Consecutive searches that found no game process (drives the poll backoff).
        miss_streak: u32,
    },
    Attaching {
        pid: u32,
        creation_time: u64,
        started_at: Instant,
        emitted: bool,
    },
    Ready(Box<LayeredSampler<crate::win32::Win32Process>>),
    AccessDenied { pid: u32, creation_time: u64 },
    UnsupportedVersion { pid: u32, creation_time: u64 },
    Disconnected { reason: String },
}

#[cfg(not(windows))]
enum ReaderState {
    Searching { emit_pending: bool },
}

/// Live Windows x64 UE 5.8 telemetry source implementing [`tj_core::SnapshotSource`].
pub struct LiveMemorySource {
    config: ReaderConfig,
    stop_flag: Arc<AtomicBool>,
    state: ReaderState,
    cache: ScanCache,
    world_epoch: u64,
    started_at: Instant,
    next_deadline: Instant,
}

impl LiveMemorySource {
    /// Creates a new `LiveMemorySource` storing `scan_cache.json` inside `cache_dir`.
    pub fn new(cache_dir: PathBuf, stop_flag: Arc<AtomicBool>) -> Self {
        Self::with_config(ReaderConfig::with_cache_dir(cache_dir), stop_flag)
    }

    /// Creates a new `LiveMemorySource` with explicit [`ReaderConfig`].
    pub fn with_config(config: ReaderConfig, stop_flag: Arc<AtomicBool>) -> Self {
        let cache = ScanCache::load(&config.cache_path);
        let now = Instant::now();
        Self {
            config,
            stop_flag,
            state: ReaderState::Searching {
                emit_pending: true,
                miss_streak: 0,
            },
            cache,
            world_epoch: 0,
            started_at: now,
            next_deadline: now,
        }
    }

    fn now_ms(&self) -> u64 {
        self.started_at.elapsed().as_millis() as u64
    }

    fn sleep_interruptible(&self, duration: Duration) -> bool {
        let target = Instant::now() + duration;
        loop {
            if self.stop_flag.load(Ordering::Relaxed) {
                return false;
            }
            let now = Instant::now();
            if now >= target {
                return true;
            }
            let slice = (target - now).min(Duration::from_millis(SLEEP_SLICE_MS));
            std::thread::sleep(slice);
        }
    }
}

#[cfg(windows)]
impl SnapshotSource for LiveMemorySource {
    fn next_event(&mut self) -> Option<SourceEvent> {
        loop {
            if self.stop_flag.load(Ordering::Relaxed) {
                return None;
            }

            let state = std::mem::replace(
                &mut self.state,
                ReaderState::Searching {
                    emit_pending: false,
                    miss_streak: 0,
                },
            );

            match state {
                ReaderState::Searching {
                    emit_pending,
                    miss_streak,
                } => {
                    if emit_pending {
                        self.state = ReaderState::Searching {
                            emit_pending: false,
                            miss_streak,
                        };
                        return Some(SourceEvent::AttachStatus(AttachStatus::Searching));
                    }
                    if let Some((pid, creation_time)) =
                        crate::process_select::find_best_target_pid(&self.config.target_exe)
                    {
                        self.state = ReaderState::Attaching {
                            pid,
                            creation_time,
                            started_at: Instant::now(),
                            emitted: false,
                        };
                        continue;
                    }
                    // Back off process enumeration while the game is not running
                    // (1 s → 2 s → 3 s → 5 s with the default 1000 ms poll interval).
                    let next_streak = miss_streak.saturating_add(1);
                    self.state = ReaderState::Searching {
                        emit_pending: false,
                        miss_streak: next_streak,
                    };
                    let delay = search_backoff_ms(self.config.search_poll_ms, miss_streak);
                    if !self.sleep_interruptible(Duration::from_millis(delay)) {
                        return None;
                    }
                }

                ReaderState::Attaching {
                    pid,
                    creation_time,
                    started_at,
                    emitted,
                } => {
                    if !emitted {
                        self.state = ReaderState::Attaching {
                            pid,
                            creation_time,
                            started_at,
                            emitted: true,
                        };
                        return Some(SourceEvent::AttachStatus(AttachStatus::Attaching { pid }));
                    }

                    let proc_handle = match crate::win32::Win32Process::open(
                        pid,
                        creation_time,
                        &self.config.target_exe,
                    ) {
                        Ok(p) => p,
                        Err(ReaderError::AccessDenied { pid, code }) => {
                            self.state = ReaderState::AccessDenied { pid, creation_time };
                            return Some(SourceEvent::AttachStatus(AttachStatus::AccessDenied {
                                pid,
                                reason: format!(
                                    "OpenProcess 返回 ERROR_ACCESS_DENIED ({code})：游戏以管理员身份运行，而本程序以普通权限（asInvoker）启动。请优先以普通权限重启游戏/Steam；若无法重启，也可右键以管理员身份运行 APBU First Officer。"
                                ),
                            }));
                        }
                        Err(e) => {
                            // A freshly launched UE title briefly fails module snapshots
                            // (e.g. ERROR_PARTIAL_COPY 299) while modules are still loading.
                            // Keep the boot-grace retry loop instead of emitting a premature
                            // "Disconnected" to the UI; only report failure when the process is
                            // gone or the boot grace has elapsed.
                            if !crate::win32::is_pid_same_process(pid, creation_time, &self.config.target_exe) {
                                self.state = ReaderState::Disconnected {
                                    reason: format!("process {pid} exited during attach"),
                                };
                                continue;
                            }
                            let elapsed_ms = started_at.elapsed().as_millis() as u64;
                            if elapsed_ms < self.config.boot_grace_ms {
                                tracing::debug!(
                                    pid,
                                    elapsed_ms,
                                    error = %e,
                                    "transient open/snapshot failure during boot; retrying"
                                );
                                self.state = ReaderState::Attaching {
                                    pid,
                                    creation_time,
                                    started_at,
                                    emitted: true,
                                };
                                if !self.sleep_interruptible(Duration::from_millis(500)) {
                                    return None;
                                }
                                continue;
                            } else {
                                tracing::warn!(pid, error = %e, "failed to open target process");
                                let fp = crate::win32::Win32Process::open(
                                    pid,
                                    creation_time,
                                    &self.config.target_exe,
                                )
                                .ok()
                                .and_then(|p| PeInfo::parse_from_memory(&p).ok())
                                .map(|p| p.build_fingerprint);
                                self.state = ReaderState::UnsupportedVersion {
                                    pid,
                                    creation_time,
                                };
                                return Some(SourceEvent::AttachStatus(
                                    AttachStatus::UnsupportedVersion {
                                        pid,
                                        build_fingerprint: fp,
                                        reason: format!("启动超时且无法打开目标进程: {e}"),
                                    },
                                ));
                            }
                        }
                    };
                    let active_creation_time = if proc_handle.creation_time() != 0 {
                        proc_handle.creation_time()
                    } else {
                        creation_time
                    };

                    if !proc_handle.is_process_alive() {
                        self.state = ReaderState::Disconnected {
                            reason: format!("process {pid} exited during attach"),
                        };
                        continue;
                    }

                    match try_attach_and_reflect(
                        &proc_handle,
                        &mut self.cache,
                        &self.config.cache_path,
                    ) {
                        Ok((pe, fname, gobjects, expected, offsets)) => {
                            let build_fingerprint = pe.build_fingerprint.clone();
                            let has_waypoints = offsets.way_layout.has_waypoints();
                            let way_probe_status = offsets.way_layout.display_status();
                            self.world_epoch = self.world_epoch.wrapping_add(1);
                            let sampler = LayeredSampler::new(
                                proc_handle,
                                pe,
                                fname,
                                gobjects,
                                expected,
                                offsets,
                                self.world_epoch,
                            );
                            self.next_deadline = Instant::now();
                            self.state = ReaderState::Ready(Box::new(sampler));
                            return Some(SourceEvent::AttachStatus(AttachStatus::Ready {
                                pid,
                                build_fingerprint,
                                has_waypoints,
                                way_probe_status,
                            }));
                        }
                        Err(ReaderError::BootNotReady { reason }) => {
                            let elapsed_ms = started_at.elapsed().as_millis() as u64;
                            if elapsed_ms < self.config.boot_grace_ms {
                                tracing::debug!(pid, elapsed_ms, %reason, "waiting for UE boot");
                                self.state = ReaderState::Attaching {
                                    pid,
                                    creation_time: active_creation_time,
                                    started_at,
                                    emitted: true,
                                };
                                if !self.sleep_interruptible(Duration::from_millis(400)) {
                                    return None;
                                }
                            } else {
                                let fp = PeInfo::parse_from_memory(&proc_handle)
                                    .ok()
                                    .map(|p| p.build_fingerprint);
                                self.state = ReaderState::UnsupportedVersion {
                                    pid,
                                    creation_time: active_creation_time,
                                };
                                return Some(SourceEvent::AttachStatus(
                                    AttachStatus::UnsupportedVersion {
                                        pid,
                                        build_fingerprint: fp,
                                        reason: format!("启动超时且健康检查未通过: {reason}"),
                                    },
                                ));
                            }
                        }
                        Err(ReaderError::UnsupportedVersion { reason }) => {
                            let elapsed_ms = started_at.elapsed().as_millis() as u64;
                            if elapsed_ms < 3_000 {
                                self.state = ReaderState::Attaching {
                                    pid,
                                    creation_time: active_creation_time,
                                    started_at,
                                    emitted: true,
                                };
                                if !self.sleep_interruptible(Duration::from_millis(400)) {
                                    return None;
                                }
                            } else {
                                let fp = PeInfo::parse_from_memory(&proc_handle)
                                    .ok()
                                    .map(|p| p.build_fingerprint);
                                self.state = ReaderState::UnsupportedVersion {
                                    pid,
                                    creation_time: active_creation_time,
                                };
                                return Some(SourceEvent::AttachStatus(
                                    AttachStatus::UnsupportedVersion {
                                        pid,
                                        build_fingerprint: fp,
                                        reason,
                                    },
                                ));
                            }
                        }
                        Err(e) => {
                            let elapsed_ms = started_at.elapsed().as_millis() as u64;
                            if elapsed_ms < self.config.boot_grace_ms {
                                tracing::debug!(pid, elapsed_ms, error = %e, "retrying discovery during boot");
                                self.state = ReaderState::Attaching {
                                    pid,
                                    creation_time: active_creation_time,
                                    started_at,
                                    emitted: true,
                                };
                                if !self.sleep_interruptible(Duration::from_millis(500)) {
                                    return None;
                                }
                            } else {
                                let fp = PeInfo::parse_from_memory(&proc_handle)
                                    .ok()
                                    .map(|p| p.build_fingerprint);
                                self.state = ReaderState::UnsupportedVersion {
                                    pid,
                                    creation_time: active_creation_time,
                                };
                                return Some(SourceEvent::AttachStatus(
                                    AttachStatus::UnsupportedVersion {
                                        pid,
                                        build_fingerprint: fp,
                                        reason: e.to_string(),
                                    },
                                ));
                            }
                        }
                    }
                }

                ReaderState::Ready(mut sampler) => {
                    let tick = Duration::from_millis(self.config.tick_ms);
                    let now = Instant::now();
                    if self.next_deadline > now
                        && !self.sleep_interruptible(self.next_deadline - now)
                    {
                        return None;
                    }
                    self.next_deadline = (self.next_deadline + tick).max(Instant::now());

                    let ts = self.now_ms();
                    match sampler.step(ts) {
                        SampleStep::Event(ev) => {
                            self.world_epoch = sampler.world_epoch;
                            self.state = ReaderState::Ready(sampler);
                            return Some(ev);
                        }
                        SampleStep::Idle => {
                            self.world_epoch = sampler.world_epoch;
                            self.state = ReaderState::Ready(sampler);
                        }
                        SampleStep::Disconnected { reason } => {
                            self.world_epoch = sampler.world_epoch;
                            self.state = ReaderState::Disconnected { reason };
                        }
                    }
                }

                ReaderState::AccessDenied { pid, creation_time } => {
                    // Periodically retry OpenProcess when creation_time == 0 so if an elevated
                    // game exits and a readable new game reuses the PID, we re-attach instead of
                    // staying stuck in AccessDenied forever.
                    if creation_time == 0 {
                        if let Ok(reopened) = crate::win32::Win32Process::open(
                            pid,
                            0,
                            &self.config.target_exe,
                        ) {
                            let new_ct = reopened.creation_time();
                            drop(reopened);
                            self.state = ReaderState::Attaching {
                                pid,
                                creation_time: new_ct,
                                started_at: Instant::now(),
                                emitted: false,
                            };
                            continue;
                        }
                    }
                    if !crate::win32::is_pid_same_process(pid, creation_time, &self.config.target_exe) {
                        self.state = ReaderState::Disconnected {
                            reason: format!("elevated process {pid} exited or was reused"),
                        };
                        continue;
                    }
                    self.state = ReaderState::AccessDenied { pid, creation_time };
                    if !self.sleep_interruptible(Duration::from_millis(1_000)) {
                        return None;
                    }
                }

                ReaderState::UnsupportedVersion { pid, creation_time } => {
                    if !crate::win32::is_pid_same_process(pid, creation_time, &self.config.target_exe) {
                        self.state = ReaderState::Disconnected {
                            reason: format!("unsupported process {pid} exited or was reused"),
                        };
                        continue;
                    }
                    self.state = ReaderState::UnsupportedVersion { pid, creation_time };
                    if !self.sleep_interruptible(Duration::from_millis(1_000)) {
                        return None;
                    }
                }

                ReaderState::Disconnected { reason } => {
                    self.state = ReaderState::Searching {
                        emit_pending: true,
                        miss_streak: 0,
                    };
                    return Some(SourceEvent::AttachStatus(AttachStatus::Disconnected {
                        reason,
                    }));
                }
            }
        }
    }
}

#[cfg(not(windows))]
impl SnapshotSource for LiveMemorySource {
    fn next_event(&mut self) -> Option<SourceEvent> {
        if self.stop_flag.load(Ordering::Relaxed) {
            return None;
        }
        if let ReaderState::Searching {
            emit_pending: true, ..
        } = self.state
        {
            self.state = ReaderState::Searching {
                emit_pending: false,
                miss_streak: 0,
            };
            return Some(SourceEvent::AttachStatus(AttachStatus::Searching));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_backoff_grows_then_caps() {
        assert_eq!(search_backoff_ms(1_000, 0), 1_000);
        assert_eq!(search_backoff_ms(1_000, 1), 2_000);
        assert_eq!(search_backoff_ms(1_000, 2), 3_000);
        assert_eq!(search_backoff_ms(1_000, 3), 5_000);
        assert_eq!(search_backoff_ms(1_000, 4), 5_000);
        assert_eq!(search_backoff_ms(1_000, 99), 5_000);
        assert_eq!(search_backoff_ms(500, 1), 1_000);
    }
}
