use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
use std::time::Instant;

use rand::seq::SliceRandom;
use rand::rngs::SmallRng;
use rand::SeedableRng;
use tj_core::{ClipId, Priority, VoiceRequest};

/// Hard upper bound on queued speech requests to prevent unbounded backlog during fault storms.
pub const MAX_QUEUE_LEN: usize = 16;

/// Preemption decision comparing currently playing item against an incoming request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreemptAction {
    /// Play immediately (nothing active).
    PlayNow,
    /// Immediately interrupt active audio (`sink.clear() + append() + play()`).
    PreemptNow,
    /// Queue for playback after the current item finishes.
    Enqueue,
    /// Discard duplicate P0 request matching the currently speaking clip.
    DropDuplicate,
}

/// Canonical preemption matrix (`spec_voice.md` §1.3C & `cross_audit.md` §3):
/// - `P0` immediately interrupts `P1`/`P2`/`P3`.
/// - `Crashed` interrupts any non-crash clip (including `DitchedWater`);
///   `DitchedWater` interrupts any non-terminal clip (never `Crashed` or duplicate `DitchedWater`).
/// - `P1` immediately interrupts `P3` (never `P0`/`P1`/`P2`).
/// - Same `P0` clip playing drops duplicates; different `P0` clip queues at head.
pub fn should_preempt(playing: Option<(Priority, ClipId)>, incoming: &VoiceRequest) -> PreemptAction {
    let Some((playing_prio, playing_clip)) = playing else {
        return PreemptAction::PlayNow;
    };

    if incoming.clip_id == ClipId::Crashed && playing_clip != ClipId::Crashed {
        return PreemptAction::PreemptNow;
    }
    if incoming.clip_id == ClipId::DitchedWater
        && !matches!(playing_clip, ClipId::Crashed | ClipId::DitchedWater)
    {
        return PreemptAction::PreemptNow;
    }

    match incoming.priority {
        Priority::P0Critical => {
            if playing_prio != Priority::P0Critical {
                PreemptAction::PreemptNow
            } else if incoming.clip_id == playing_clip {
                PreemptAction::DropDuplicate
            } else {
                PreemptAction::Enqueue
            }
        }
        Priority::P1High => {
            if playing_prio == Priority::P3Low {
                PreemptAction::PreemptNow
            } else {
                PreemptAction::Enqueue
            }
        }
        Priority::P2Normal | Priority::P3Low => PreemptAction::Enqueue,
    }
}

#[derive(Debug)]
struct QueuedRequest {
    req: VoiceRequest,
    enqueued_at: Instant,
    seq: u64,
}

impl QueuedRequest {
    fn is_expired(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.enqueued_at).as_millis() > self.req.ttl_ms as u128
    }

    fn matches_dedup(&self, other: &VoiceRequest) -> bool {
        if !self.req.event_key.is_empty() && !other.event_key.is_empty() {
            self.req.event_key == other.event_key
        } else {
            self.req.clip_id == other.clip_id
        }
    }
}

impl PartialEq for QueuedRequest {
    fn eq(&self, other: &Self) -> bool {
        self.seq == other.seq
    }
}

impl Eq for QueuedRequest {}

impl Ord for QueuedRequest {
    fn cmp(&self, other: &Self) -> Ordering {
        // BinaryHeap is a max-heap: higher urgency (smaller Priority discriminant) pops first;
        // ties break by smaller seq (strict FIFO).
        (other.req.priority as u8)
            .cmp(&(self.req.priority as u8))
            .then_with(|| other.seq.cmp(&self.seq))
    }
}

impl PartialOrd for QueuedRequest {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Bounded priority queue with strict FIFO ordering, deduplication, and TTL expiry pruning.
#[derive(Debug, Default)]
pub struct PriorityAudioQueue {
    heap: BinaryHeap<QueuedRequest>,
    next_seq: u64,
    dropped_ttl_total: u64,
    dropped_overflow_total: u64,
}

impl PriorityAudioQueue {
    pub fn new() -> Self {
        Self::default()
    }

    /// Push a request into the queue.
    ///
    /// Returns `true` if inserted as a new entry, `false` if coalesced into an existing duplicate
    /// or dropped because the bounded queue is full of equal-or-higher priority items.
    pub fn push(&mut self, req: VoiceRequest, now: Instant) -> bool {
        // Prune expired entries before deduplicating so expired items are never resurrected.
        let mut items = self.heap.drain().collect::<Vec<_>>();
        let before = items.len();
        items.retain(|item| !item.is_expired(now));
        self.dropped_ttl_total += (before - items.len()) as u64;

        // Coalesce duplicates by refreshing timestamp (replacing on equal or higher urgency).
        if let Some(item) = items.iter_mut().find(|item| item.matches_dedup(&req)) {
            item.enqueued_at = now;
            if (req.priority as u8) <= (item.req.priority as u8) {
                item.req = req;
            } else {
                item.req.ttl_ms = item.req.ttl_ms.max(req.ttl_ms);
            }
            self.heap = items.into_iter().collect();
            return false;
        }

        if items.len() >= MAX_QUEUE_LEN {
            // Find the lowest-priority, oldest entry (evict candidate).
            let worst_idx = items
                .iter()
                .enumerate()
                .max_by(|(_, a), (_, b)| {
                    (a.req.priority as u8)
                        .cmp(&(b.req.priority as u8))
                        .then_with(|| b.seq.cmp(&a.seq))
                })
                .map(|(i, _)| i);

            if let Some(idx) = worst_idx {
                let worst = &items[idx];
                let incoming_is_higher = (req.priority as u8) < (worst.req.priority as u8);
                if incoming_is_higher {
                    items.swap_remove(idx);
                    self.dropped_overflow_total += 1;
                } else {
                    self.dropped_overflow_total += 1;
                    self.heap = items.into_iter().collect();
                    return false;
                }
            }
        }

        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);
        items.push(QueuedRequest {
            req,
            enqueued_at: now,
            seq,
        });
        self.heap = items.into_iter().collect();
        true
    }

    /// Pop the highest-priority unexpired request in FIFO order.
    pub fn pop_next_valid(&mut self, now: Instant) -> Option<VoiceRequest> {
        while let Some(item) = self.heap.pop() {
            if item.is_expired(now) {
                self.dropped_ttl_total += 1;
                continue;
            }
            return Some(item.req);
        }
        None
    }

    /// Discard all expired entries and return how many were dropped.
    pub fn prune_expired(&mut self, now: Instant) -> u64 {
        let mut items = self.heap.drain().collect::<Vec<_>>();
        let before = items.len();
        items.retain(|item| !item.is_expired(now));
        let dropped = (before - items.len()) as u64;
        self.dropped_ttl_total += dropped;
        self.heap = items.into_iter().collect();
        dropped
    }

    /// Clear every queued request (e.g., mute, crash, world unload).
    pub fn clear_all(&mut self) {
        self.heap.clear();
    }

    /// Retains only requests matching `is_en` and refreshes their enqueue timestamp so a
    /// brief cross-language pack load never expires P0/P1 alerts emitted for the new language.
    pub fn retain_language_and_refresh(&mut self, is_en: bool, now: Instant) {
        let kept: Vec<QueuedRequest> = self
            .heap
            .drain()
            .filter_map(|mut item| {
                if item.req.language.is_en() == is_en {
                    item.enqueued_at = now;
                    Some(item)
                } else {
                    None
                }
            })
            .collect();
        self.heap = kept.into_iter().collect();
    }

    pub fn len(&self) -> usize {
        self.heap.len()
    }

    pub fn is_empty(&self) -> bool {
        self.heap.is_empty()
    }

    pub fn dropped_ttl_total(&self) -> u64 {
        self.dropped_ttl_total
    }

    pub fn dropped_overflow_total(&self) -> u64 {
        self.dropped_overflow_total
    }
}

#[derive(Debug, Default)]
struct ShuffleBag {
    remaining: Vec<usize>,
    last_played: Option<usize>,
    variant_count: usize,
}

/// Anti-repeat shuffle-bag selector guaranteeing consecutive triggers differ whenever `count >= 2`.
pub struct VariantSelector {
    bags: HashMap<ClipId, ShuffleBag>,
    rng: SmallRng,
}

impl Default for VariantSelector {
    fn default() -> Self {
        Self::new()
    }
}

impl VariantSelector {
    pub fn new() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        Self {
            bags: HashMap::new(),
            rng: SmallRng::seed_from_u64(nanos ^ (std::process::id() as u64)),
        }
    }

    pub fn with_seed(seed: u64) -> Self {
        Self {
            bags: HashMap::new(),
            rng: SmallRng::seed_from_u64(seed),
        }
    }

    pub fn next_index(&mut self, clip: ClipId, variant_count: usize) -> usize {
        if variant_count <= 1 {
            return 0;
        }
        let bag = self.bags.entry(clip).or_default();
        // Reset bag if empty or if pack switched to a different variant count.
        if bag.remaining.is_empty() || bag.variant_count != variant_count {
            bag.variant_count = variant_count;
            bag.remaining = (0..variant_count).collect();
            bag.remaining.shuffle(&mut self.rng);
            if let Some(last) = bag.last_played {
                if bag.remaining.last() == Some(&last) {
                    let len = bag.remaining.len();
                    bag.remaining.swap(0, len - 1);
                }
            }
        }
        let chosen = bag.remaining.pop().unwrap_or(0);
        bag.last_played = Some(chosen);
        chosen
    }

    pub fn reset(&mut self) {
        self.bags.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::borrow::Cow;
    use std::collections::HashSet;
    use std::time::Duration;

    use tj_core::GuidanceCategory;

    fn req(clip_id: ClipId, priority: Priority, event_key: &'static str, ttl_ms: u32) -> VoiceRequest {
        VoiceRequest {
            clip_id,
            priority,
            ttl_ms,
            caption: String::new(),
            category: GuidanceCategory::Hazards,
            event_key: Cow::Borrowed(event_key),
            created_at_ms: 0,
            spoken_tokens: Vec::new(),
            language: tj_core::UiLanguage::ZhCn,
        }
    }

    #[test]
    fn queue_orders_by_priority_then_fifo() {
        let mut q = PriorityAudioQueue::new();
        let now = Instant::now();
        q.push(req(ClipId::NavRem50km, Priority::P3Low, "a", 5000), now);
        q.push(req(ClipId::PostTakeoffGearUp, Priority::P2Normal, "b", 5000), now);
        q.push(req(ClipId::ThreatBirdsAhead, Priority::P1High, "c", 5000), now);
        q.push(req(ClipId::PostTakeoffFlapsUp, Priority::P2Normal, "d", 5000), now);
        q.push(req(ClipId::StallRecover, Priority::P0Critical, "e", 5000), now);
        q.push(req(ClipId::GpwsPullUp, Priority::P0Critical, "f", 5000), now);

        let order: Vec<ClipId> = std::iter::from_fn(|| q.pop_next_valid(now))
            .map(|r| r.clip_id)
            .collect();
        assert_eq!(
            order,
            vec![
                ClipId::StallRecover,
                ClipId::GpwsPullUp,
                ClipId::ThreatBirdsAhead,
                ClipId::PostTakeoffGearUp,
                ClipId::PostTakeoffFlapsUp,
                ClipId::NavRem50km,
            ]
        );
    }

    #[test]
    fn queue_deduplicates_and_prunes_ttl() {
        let mut q = PriorityAudioQueue::new();
        let t0 = Instant::now();
        assert!(q.push(req(ClipId::PostTakeoffGearUp, Priority::P2Normal, "gear", 100), t0));
        assert!(!q.push(req(ClipId::PostTakeoffGearUp, Priority::P2Normal, "gear", 100), t0 + Duration::from_millis(50)));
        assert!(!q.push(req(ClipId::NavOffRouteGeneric, Priority::P2Normal, "gear", 100), t0 + Duration::from_millis(60)));
        assert_eq!(q.len(), 1);

        // Fresh at t0 + 140 ms because timestamp refreshed at t0 + 60 ms.
        assert!(q.pop_next_valid(t0 + Duration::from_millis(140)).is_some());

        // Expired entry counted properly.
        q.push(req(ClipId::NavRem20km, Priority::P3Low, "rem20", 100), t0);
        assert!(q.pop_next_valid(t0 + Duration::from_millis(150)).is_none());
        assert_eq!(q.dropped_ttl_total(), 1);
    }

    #[test]
    fn queue_push_prunes_expired_before_dedup_and_replaces_equal_priority() {
        let mut q = PriorityAudioQueue::new();
        let t0 = Instant::now();

        let mut old = req(ClipId::PostTakeoffGearUp, Priority::P2Normal, "gear", 100);
        old.caption = "old".to_string();
        assert!(q.push(old, t0));

        // After TTL expires, pushing the same clip must drop the stale entry and insert fresh.
        let mut fresh = req(ClipId::PostTakeoffGearUp, Priority::P2Normal, "gear", 100);
        fresh.caption = "fresh".to_string();
        let t1 = t0 + Duration::from_millis(150);
        assert!(q.push(fresh, t1));
        assert_eq!(q.dropped_ttl_total(), 1);
        assert_eq!(q.len(), 1);

        // Equal-priority unexpired duplicate replaces the stored request payload.
        let mut updated = req(ClipId::PostTakeoffGearUp, Priority::P2Normal, "gear", 120);
        updated.caption = "updated".to_string();
        assert!(!q.push(updated, t1 + Duration::from_millis(50)));
        assert_eq!(q.len(), 1);
        let popped = q.pop_next_valid(t1 + Duration::from_millis(60)).unwrap();
        assert_eq!(popped.caption, "updated");
    }

    #[test]
    fn queue_enforces_max_capacity_evicting_lowest_priority() {
        let mut q = PriorityAudioQueue::new();
        let now = Instant::now();
        for i in 0..MAX_QUEUE_LEN {
            let clip = ClipId::ALL[i];
            let key: &'static str = Box::leak(format!("k{i}").into_boxed_str());
            q.push(req(clip, Priority::P3Low, key, 5000), now);
        }
        assert_eq!(q.len(), MAX_QUEUE_LEN);

        // Incoming P3 is dropped at cap.
        assert!(!q.push(req(ClipId::WeatherClear, Priority::P3Low, "low_extra", 5000), now));
        // Incoming P0 evicts one P3 and gets accepted.
        assert!(q.push(req(ClipId::GpwsPullUp, Priority::P0Critical, "gpws", 5000), now));
        assert_eq!(q.len(), MAX_QUEUE_LEN);
        assert_eq!(q.pop_next_valid(now).unwrap().clip_id, ClipId::GpwsPullUp);
        assert_eq!(q.dropped_overflow_total(), 2);
    }

    #[test]
    fn preemption_matrix_matches_contract() {
        let p0 = req(ClipId::StallRecover, Priority::P0Critical, "s", 2000);
        let p0_gpws = req(ClipId::GpwsPullUp, Priority::P0Critical, "g", 2000);
        let p0_crash = req(ClipId::Crashed, Priority::P0Critical, "c", 2000);
        let p0_ditched = req(ClipId::DitchedWater, Priority::P0Critical, "d", 2000);
        let p1 = req(ClipId::ThreatBirdsAhead, Priority::P1High, "b", 2500);
        let p2 = req(ClipId::PostTakeoffGearUp, Priority::P2Normal, "gear", 4000);
        let p3 = req(ClipId::NavRem30km, Priority::P3Low, "r30", 5000);

        assert_eq!(should_preempt(None, &p3), PreemptAction::PlayNow);
        assert_eq!(should_preempt(Some((Priority::P3Low, ClipId::NavRem30km)), &p0), PreemptAction::PreemptNow);
        assert_eq!(should_preempt(Some((Priority::P2Normal, ClipId::PostTakeoffGearUp)), &p0), PreemptAction::PreemptNow);
        assert_eq!(should_preempt(Some((Priority::P1High, ClipId::ThreatBirdsAhead)), &p0), PreemptAction::PreemptNow);
        assert_eq!(should_preempt(Some((Priority::P0Critical, ClipId::StallRecover)), &p0), PreemptAction::DropDuplicate);
        assert_eq!(should_preempt(Some((Priority::P0Critical, ClipId::StallRecover)), &p0_gpws), PreemptAction::Enqueue);
        assert_eq!(should_preempt(Some((Priority::P0Critical, ClipId::StallRecover)), &p0_crash), PreemptAction::PreemptNow);
        assert_eq!(should_preempt(Some((Priority::P0Critical, ClipId::StallRecover)), &p0_ditched), PreemptAction::PreemptNow);
        assert_eq!(should_preempt(Some((Priority::P0Critical, ClipId::DitchedWater)), &p0_crash), PreemptAction::PreemptNow);
        assert_eq!(should_preempt(Some((Priority::P0Critical, ClipId::Crashed)), &p0_ditched), PreemptAction::Enqueue);
        assert_eq!(should_preempt(Some((Priority::P0Critical, ClipId::DitchedWater)), &p0_ditched), PreemptAction::DropDuplicate);

        // P1 preempts P3 only (never P0/P1/P2).
        assert_eq!(should_preempt(Some((Priority::P3Low, ClipId::NavRem30km)), &p1), PreemptAction::PreemptNow);
        assert_eq!(should_preempt(Some((Priority::P2Normal, ClipId::PostTakeoffGearUp)), &p1), PreemptAction::Enqueue);
        assert_eq!(should_preempt(Some((Priority::P1High, ClipId::PowerTripSolo)), &p1), PreemptAction::Enqueue);
        assert_eq!(should_preempt(Some((Priority::P0Critical, ClipId::StallRecover)), &p1), PreemptAction::Enqueue);

        // P2/P3 never preempt.
        assert_eq!(should_preempt(Some((Priority::P3Low, ClipId::NavRem30km)), &p2), PreemptAction::Enqueue);
        assert_eq!(should_preempt(Some((Priority::P3Low, ClipId::NavRem30km)), &p3), PreemptAction::Enqueue);
    }

    #[test]
    fn shuffle_bag_never_repeats_consecutively() {
        let mut selector = VariantSelector::with_seed(42);
        for count in [2usize, 3, 5] {
            let mut prev = None;
            let mut seen_first_cycle = HashSet::new();
            for step in 0..100 {
                let idx = selector.next_index(ClipId::PostTakeoffGearUp, count);
                assert!(idx < count);
                if let Some(p) = prev {
                    assert_ne!(idx, p, "count={count} repeated {idx} at step {step}");
                }
                if step < count {
                    seen_first_cycle.insert(idx);
                }
                prev = Some(idx);
            }
            assert_eq!(seen_first_cycle.len(), count);
        }
        assert_eq!(selector.next_index(ClipId::Crashed, 1), 0);
        assert_eq!(selector.next_index(ClipId::Crashed, 0), 0);
    }
}
