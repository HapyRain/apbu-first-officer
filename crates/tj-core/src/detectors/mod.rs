pub mod approach;
pub mod checklist;
pub mod hazards;
pub mod kitchen_fire;
pub mod systems;

pub use approach::ApproachCoach;
pub use checklist::ChecklistTracker;
pub use hazards::{is_valid_hazard, HazardTracker};
pub use kitchen_fire::KitchenFireDetector;
pub use systems::{FuelMonitor, SystemsTracker};

use crate::snapshot::{StationKind, StationKey, StationMap};

/// Extreme vertical plunge threshold (m/s) shared between `ApproachCoach` backup GPWS
/// and `SystemsTracker` final-approach suppression so `< 120 m` extreme dives always warn.
pub(crate) const BACKUP_GPWS_EXTREME_VS_MPS: f32 = -48.0;

/// Convenience helper returning `state` for `(kind, index)` if present in `stations`.
#[inline]
pub(crate) fn station_state(stations: &StationMap, kind: StationKind, index: i32) -> Option<u8> {
    stations
        .get(&StationKey { kind, index })
        .map(|s| s.state)
}
