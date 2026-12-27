//! Dynamically resolved UE 5.8 reflection offsets and class pointer tables.

/// Byte offset + single-bit mask resolved dynamically from UE `FBoolProperty`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoolFieldOffset {
    /// `Offset_Internal + FBoolProperty::ByteOffset`
    pub byte_offset: usize,
    /// `FBoolProperty::ByteMask` (`0x01..=0x80` for bitfields, `0xFF` for native C++ `bool`).
    pub byte_mask: u8,
}

impl BoolFieldOffset {
    #[inline]
    pub fn read_from(&self, buf: &[u8]) -> Option<bool> {
        let b = *buf.get(self.byte_offset)?;
        if self.byte_mask == 0xFF {
            Some(b != 0)
        } else {
            Some((b & self.byte_mask) != 0)
        }
    }

    /// Strict read that rejects non-boolean values (`> 1`) for native C++ `bool` fields.
    #[inline]
    pub fn read_strict(&self, buf: &[u8]) -> Option<bool> {
        let b = *buf.get(self.byte_offset)?;
        if self.byte_mask == 0xFF {
            if b > 1 {
                None
            } else {
                Some(b != 0)
            }
        } else {
            Some((b & self.byte_mask) != 0)
        }
    }
}

/// All `UClass*` pointers resolved once at attach time from `GUObjectArray`.
/// Used for O(1) class filtering during 1 Hz rescans and Layer-1 `UObject` header validation.
#[derive(Debug, Clone, Copy)]
pub struct ExpectedClassPtrs {
    pub tj_game_state: u64,
    pub tj_plane: u64,
    pub tj_player_controller: u64,
    pub tj_crew: u64,
    pub tj_station: u64,
    pub tj_hazard: u64,
    pub tj_passenger: u64,
    pub tj_item: u64,
    pub tj_player_state: Option<u64>,
    /// Optional `LocalPlayer` / `TJLocalPlayer` `UClass*` pointers used to identify
    /// the local host player's `TJPlayerController` on a Listen-Server Host.
    pub u_local_player: Option<u64>,
    pub tj_local_player: Option<u64>,
}

impl ExpectedClassPtrs {
    #[inline]
    pub fn matches_any(&self, cls: u64) -> bool {
        cls == self.tj_game_state
            || cls == self.tj_plane
            || cls == self.tj_player_controller
            || cls == self.tj_crew
            || cls == self.tj_station
            || cls == self.tj_hazard
            || cls == self.tj_passenger
            || cls == self.tj_item
    }

    #[inline]
    pub fn is_local_player_class(&self, cls: u64) -> bool {
        self.tj_local_player == Some(cls) || self.u_local_player == Some(cls)
    }
}

#[derive(Debug, Clone)]
pub struct ResolvedOffsets {
    pub game_state: GameStateOffsets,
    pub contract: ContractOffsets,
    pub weather_cell: Option<WeatherCellOffsets>,
    pub way_layout: WayLayout,
    pub plane: PlaneOffsets,
    pub flight: FlightOffsets,
    pub player_controller: PlayerControllerOffsets,
    pub crew: CrewOffsets,
    pub station: StationOffsets,
    pub hazard: HazardOffsets,
    pub passenger: PassengerOffsets,
    pub item: ItemOffsets,
}

#[derive(Debug, Clone, Copy)]
pub struct GameStateOffsets {
    pub phase: usize,
    pub phase_start: usize,
    pub money: usize,
    pub quota: Option<usize>,
    pub quota_earned: Option<usize>,
    pub flights_left: usize,
    pub active_contract: usize,
    pub active_contract_size: usize,
    pub seats_taken: usize,
    pub b_gate_open: Option<BoolFieldOffset>,
    pub plane: usize,
    pub max_read_end: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct ContractOffsets {
    pub biome: usize,
    pub distance_km: usize,
    pub danger: usize,
    pub pay_mul: Option<usize>,
    pub seed: usize,
    pub ridge_x: Option<usize>,
    pub ridge_alt: Option<usize>,
    pub b_tame: Option<BoolFieldOffset>,
    pub b_night: Option<BoolFieldOffset>,
    pub hour: Option<usize>,
    pub sky: Option<usize>,
    pub cells: Option<usize>,
    pub way: Option<usize>,
    pub struct_size: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct WeatherCellOffsets {
    pub x: usize,
    pub y: usize,
    pub r: usize,
    pub cell_type: usize,
    pub power: usize,
    pub elem_size: usize,
}

/// Safely probed element layout of `TJContract::Way` (never causes attach failure).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WayLayout {
    Vec2F32 {
        stride: usize,
    },
    Vec2F64 {
        stride: usize,
    },
    Vec3F32 {
        stride: usize,
    },
    Vec3F64 {
        stride: usize,
    },
    CustomStruct {
        stride: usize,
        x_off: usize,
        y_off: usize,
        z_off: Option<usize>,
        is_f64: bool,
    },
    ScalarY {
        stride: usize,
        is_f64: bool,
    },
    Unknown {
        diagnostic: String,
    },
}

impl WayLayout {
    #[inline]
    pub fn has_waypoints(&self) -> bool {
        !matches!(self, Self::Unknown { .. })
    }

    pub fn display_status(&self) -> String {
        match self {
            Self::Vec2F32 { .. } => "反射校验通过 (Way: Vec2F32)".into(),
            Self::Vec2F64 { .. } => "反射校验通过 (Way: Vec2F64)".into(),
            Self::Vec3F32 { .. } => "反射校验通过 (Way: Vec3F32)".into(),
            Self::Vec3F64 { .. } => "反射校验通过 (Way: Vec3F64)".into(),
            Self::CustomStruct { stride, is_f64, .. } => format!(
                "反射校验通过 (Way: CustomStruct {}B {})",
                stride,
                if *is_f64 { "f64" } else { "f32" }
            ),
            Self::ScalarY { is_f64, .. } => format!(
                "反射校验通过 (Way: ScalarY {})",
                if *is_f64 { "f64" } else { "f32" }
            ),
            Self::Unknown { diagnostic } => {
                format!("反射校验通过 (Way 未知，启用备用导航: {diagnostic})")
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct PlaneOffsets {
    pub flight: usize,
    pub window_broken: usize,
    pub window_patched: usize,
    pub birds: Option<usize>,
    pub threat_kind: usize,
    pub threat_pos: usize,
    pub threat_vel: usize,
    pub threat_born: usize,
    pub threat_start: usize,
    pub threat_yaw: usize,
    pub max_read_end: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct FlightOffsets {
    pub struct_size: usize,
    pub x: usize,
    pub y: usize,
    pub alt: usize,
    pub heading: usize,
    pub ap_heading: usize,
    pub ap_altitude: usize,
    pub pitch: usize,
    pub roll: usize,
    pub speed: usize,
    pub vs: usize,
    pub throttle: usize,
    pub fuel: usize,
    pub hull: usize,
    pub turb: usize,
    pub g_load: Option<usize>,
    pub g_feel: Option<usize>,
    pub ice_l: usize,
    pub ice_r: usize,
    pub yoke_x: Option<usize>,
    pub yoke_y: Option<usize>,
    pub dest_x: usize,
    /// Strictly `u8` (`ElementSize == 1` verified during reflection).
    pub weather: usize,
    pub weather_power: usize,
    pub off_route: usize,
    pub ap_trip_at: usize,
    // 16 dynamically resolved FBoolProperty bitfields
    pub b_airborne: BoolFieldOffset,
    pub b_gear: BoolFieldOffset,
    pub b_flaps: BoolFieldOffset,
    pub b_ap: BoolFieldOffset,
    pub b_belt: BoolFieldOffset,
    pub b_power: BoolFieldOffset,
    pub b_eng0: BoolFieldOffset,
    pub b_eng1: BoolFieldOffset,
    pub b_stall: BoolFieldOffset,
    pub b_crashed: BoolFieldOffset,
    pub b_landed: BoolFieldOffset,
    pub b_smooth: BoolFieldOffset,
    pub b_door_open: BoolFieldOffset,
    pub b_ditched: BoolFieldOffset,
    pub b_boost: BoolFieldOffset,
    pub b_gpws: BoolFieldOffset,
}

#[derive(Debug, Clone, Copy)]
pub struct PlayerControllerOffsets {
    pub pawn: usize,
    pub acknowledged_pawn: Option<usize>,
    pub player_state: Option<usize>,
    /// `UPlayer*` on `APlayerController` (primary Listen-Server Host local PC check).
    pub player: Option<usize>,
    /// `UNetConnection*` on `APlayerController` (secondary tiebreaker: `null` for local PC).
    pub net_connection: Option<usize>,
}

#[derive(Debug, Clone, Copy)]
pub struct CrewOffsets {
    pub seat: usize,
    pub held: Option<usize>,
    pub payload_start: usize,
    pub payload_end: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct StationOffsets {
    pub kind: usize,
    pub index: usize,
    pub state: usize,
    pub timer: usize,
    pub progress: usize,
    pub occupant: usize,
    pub max_read_end: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct HazardOffsets {
    pub kind: usize,
    pub level: usize,
    pub slot: usize,
    pub progress: usize,
    pub max_read_end: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct PassengerOffsets {
    pub p_state: usize,
    pub seat_index: usize,
    pub satisfaction: Option<usize>,
    /// Strictly resolved from `TJPassenger::BeltStroke` -> `bClose` (`0x9F8`).
    /// Non-reflected `0x924` is intentionally banned.
    pub belt_close: BoolFieldOffset,
    pub need: Option<usize>,
    pub b_asleep: Option<BoolFieldOffset>,
    pub payload_start: usize,
    pub payload_end: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct ItemOffsets {
    pub kind: usize,
    pub charge: usize,
    pub b_active: BoolFieldOffset,
    pub holder: usize,
    pub max_read_end: usize,
}
