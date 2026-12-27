//! Live diagnostic CLI probe for `TrashJet-Win64-Shipping.exe`.
//!
//! Run with:
//! `cargo run -p tj-reader --example live_probe`

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tj_core::{SnapshotSource, SourceEvent};
use tj_reader::{LiveMemorySource, ReaderConfig};

fn main() {
    let stop = Arc::new(AtomicBool::new(false));
    let config = ReaderConfig::default();
    println!(
        "tj-reader live_probe starting (target={}, cache={})",
        config.target_exe,
        config.cache_path.display()
    );

    let mut source = LiveMemorySource::with_config(config, stop.clone());
    let mut printed_snaps = 0u64;

    while let Some(event) = source.next_event() {
        match event {
            SourceEvent::AttachStatus(status) => {
                println!("[status] {status:?}");
            }
            SourceEvent::WorldUnloaded {
                world_epoch,
                captured_at_ms,
            } => {
                println!("[world_unloaded] epoch={world_epoch} t={captured_at_ms}ms");
            }
            SourceEvent::Snapshot(snap) => {
                // Print at ~1 Hz to keep stdout readable.
                if snap.seq == 1 || snap.seq % 10 == 0 {
                    let alt = snap.flight.map(|f| f.alt).unwrap_or(0.0);
                    let spd = snap.flight.map(|f| f.speed).unwrap_or(0.0);
                    let rem = snap.flight.and_then(|f| f.rem_m()).unwrap_or(0.0) / 1000.0;
                    let wx = snap.flight.map(|f| format!("{:?}", f.weather)).unwrap_or_default();
                    let wp_n = snap.contract.as_ref().map(|c| c.waypoints.len()).unwrap_or(0);
                    println!(
                        "[snap #{}] ep={} ph={:?} seat={:?} crews={} alt={:.1}m spd={:.1}m/s rem={:.1}km wx={} wp={} hz={} pax={}",
                        snap.seq,
                        snap.world_epoch,
                        snap.phase,
                        snap.local_seat,
                        snap.crew_count,
                        alt,
                        spd,
                        rem,
                        wx,
                        wp_n,
                        snap.hazards.len(),
                        snap.passengers.len(),
                    );
                    printed_snaps += 1;
                    if printed_snaps >= 60 {
                        stop.store(true, Ordering::Relaxed);
                    }
                }
            }
        }
    }
}
