//! Offline unit tests for `tj-reader` using synthetic UE 5.8 memory images (`MockMemory`).
//!
//! Covers:
//! 1. PE64 section parser, `.rdata` & RW priority order, `build_fingerprint` determinism.
//! 2. `FNamePool` discovery, ANSI/UTF-16LE/numbered names, zero-block cache regression,
//!    and 128 KB block-boundary garbage-name rejection.
//! 3. UE 5.8 `Unpacked57` `GUObjectArray` discovery, page-coalesced reads, and class filtering.
//! 4. Reflection (`TJFlight` 16 `FBoolProperty` bitmasks, `Weather` u8, `BeltStroke.bClose`,
//!    `TJContract::Way` prober across Vec2/Vec3/CustomStruct/ScalarY/Unknown, missing required field).
//! 5. Dual-layer anti-corruption (`Fire#0 lvl=0.00`, GC garbage slots/levels/NaN, `RF_BEGIN_DESTROYED`,
//!    `TJPassenger` `seat_index == -1` multi-entity preservation, `TJFlight` NaN/Weather=99 rejection).
//! 6. Listen-Server Host multi-PC local `TJPlayerController` selection.
//! 7. `ScanCache` PID-reuse guard (`process_creation_time`).
//! 8. Multi-PID ranking (`process_select`).
//! 9. `LayeredSampler` `WorldUnloaded` & `world_epoch` transitions.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tj_core::{
    FlightFlags, FlightPhase, HazardKind, PaxNeed, PaxState, SeatRef, SourceEvent, StationKind,
    WeatherKind,
};
use tj_reader::cache::ScanCache;
use tj_reader::error::ReaderError;
use tj_reader::fname::{FNamePool, FNAME_BLOCK0_PATTERN, FNAME_BLOCK_SIZE};
use tj_reader::gobjects::{
    GObjects, FUOBJECT_ITEM_OBJECT_OFF, FUOBJECT_ITEM_SIZE, RF_BEGIN_DESTROYED,
    UOBJECT_HEADER_SIZE,
};
use tj_reader::memory::{MemRegion, MemoryAccess, MEM_COMMIT, MEM_IMAGE, MEM_PRIVATE, PAGE_READONLY, PAGE_READWRITE};
use tj_reader::offsets::{
    BoolFieldOffset, ContractOffsets, CrewOffsets, ExpectedClassPtrs, FlightOffsets,
    GameStateOffsets, HazardOffsets, ItemOffsets, PassengerOffsets, PlaneOffsets,
    PlayerControllerOffsets, ResolvedOffsets, StationOffsets, WayLayout,
};
use tj_reader::pe::{
    PeInfo, IMAGE_SCN_MEM_DISCARDABLE, IMAGE_SCN_MEM_EXECUTE, IMAGE_SCN_MEM_READ,
    IMAGE_SCN_MEM_WRITE,
};
use tj_reader::process_select::{select_best_process, ProcessCandidate};
use tj_reader::reflect::{
    resolve_all_offsets, FBOOL_BYTE_MASK, FBOOL_BYTE_OFFSET, FBOOL_FIELD_SIZE, FFIELDCLASS_NAME,
    FF_CLASSPRIVATE, FF_NAME, FF_NEXT, FP_ARRAYDIM, FP_ELEMSIZE, FP_OFFSET, USTRUCT_CHILDPROPS,
    USTRUCT_SUPER,
};
const USTRUCT_PROPSIZE: usize = 0x58;
const FBOOL_FIELD_MASK: usize = 0x73;
use tj_reader::sampler::{LayeredSampler, SampleStep};
use tj_reader::validator::{
    read_hazard, read_passenger, read_plane, select_local_player_controller,
};

const MOD_BASE: u64 = 0x0001_4000_0000;
const MOD_SIZE: usize = 0x10_0000;
const RDATA_RVA: u32 = 0x2000;
const RDATA_SIZE: u32 = 0x4000;
const DATA_RVA: u32 = 0x6000;
const DATA_SIZE: u32 = 0x4000;
const BSS_RVA: u32 = 0xA000;
const BSS_SIZE: u32 = 0x2000;

const VTABLE_OBJ: u64 = MOD_BASE + RDATA_RVA as u64 + 0x100;
const VTABLE_FFIELD: u64 = MOD_BASE + RDATA_RVA as u64 + 0x200;

type RegionList = Arc<Mutex<Vec<(MemRegion, Vec<u8>)>>>;

#[derive(Clone)]
struct MockMemory {
    pid: u32,
    creation_time: u64,
    module_base: u64,
    module_size: usize,
    alive: bool,
    regions: RegionList,
}

impl MockMemory {
    fn new(pid: u32, creation_time: u64, module_base: u64, module_size: usize) -> Self {
        Self {
            pid,
            creation_time,
            module_base,
            module_size,
            alive: true,
            regions: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn map(&self, base: u64, size: usize, protect: u32, mem_type: u32) {
        let mut guard = self.regions.lock().unwrap();
        guard.push((
            MemRegion {
                base,
                size: size as u64,
                protect,
                mem_type,
                state: MEM_COMMIT,
            },
            vec![0u8; size],
        ));
    }

    fn write(&self, addr: u64, data: &[u8]) {
        let mut guard = self.regions.lock().unwrap();
        for (r, buf) in guard.iter_mut() {
            if r.contains(addr, data.len()) {
                let off = (addr - r.base) as usize;
                buf[off..off + data.len()].copy_from_slice(data);
                return;
            }
        }
        panic!("MockMemory write out of bounds: 0x{addr:x} ({} bytes)", data.len());
    }

    fn write_u8(&self, addr: u64, v: u8) {
        self.write(addr, &[v]);
    }
    fn write_u16(&self, addr: u64, v: u16) {
        self.write(addr, &v.to_le_bytes());
    }
    fn write_u32(&self, addr: u64, v: u32) {
        self.write(addr, &v.to_le_bytes());
    }
    fn write_i32(&self, addr: u64, v: i32) {
        self.write(addr, &v.to_le_bytes());
    }
    fn write_u64(&self, addr: u64, v: u64) {
        self.write(addr, &v.to_le_bytes());
    }
    fn write_f32(&self, addr: u64, v: f32) {
        self.write(addr, &v.to_le_bytes());
    }
}

impl MemoryAccess for MockMemory {
    fn pid(&self) -> u32 {
        self.pid
    }
    fn creation_time(&self) -> u64 {
        self.creation_time
    }
    fn module_base(&self) -> u64 {
        self.module_base
    }
    fn module_size(&self) -> usize {
        self.module_size
    }
    fn read_bytes(&self, addr: u64, buf: &mut [u8]) -> bool {
        let guard = self.regions.lock().unwrap();
        for (r, data) in guard.iter() {
            if r.is_readable() && r.contains(addr, buf.len()) {
                let off = (addr - r.base) as usize;
                buf.copy_from_slice(&data[off..off + buf.len()]);
                return true;
            }
        }
        false
    }
    fn query_regions(&self) -> Vec<MemRegion> {
        self.regions.lock().unwrap().iter().map(|(r, _)| *r).collect()
    }
    fn is_process_alive(&self) -> bool {
        self.alive
    }
}

fn build_synthetic_pe(mem: &MockMemory, timestamp: u32, checksum: u32) {
    mem.map(mem.module_base, mem.module_size, PAGE_READONLY, MEM_IMAGE);
    let b = mem.module_base;
    mem.write_u16(b, 0x5A4D); // MZ
    mem.write_u32(b + 0x3C, 0x80); // e_lfanew
    mem.write_u32(b + 0x80, 0x0000_4550); // PE\0\0

    let file_hdr = b + 0x84;
    mem.write_u16(file_hdr + 2, 5); // NumberOfSections
    mem.write_u32(file_hdr + 4, timestamp);
    mem.write_u16(file_hdr + 16, 0xF0); // SizeOfOptionalHeader (PE32+)

    let opt = file_hdr + 20;
    mem.write_u16(opt, 0x020B); // PE32+
    mem.write_u32(opt + 56, mem.module_size as u32);
    mem.write_u32(opt + 64, checksum);
    mem.write_u32(opt + 108, 16); // NumberOfRvaAndSizes

    let secs = opt + 0xF0;
    let defs: [(&[u8], u32, u32, u32); 5] = [
        (b".text", 0x1000, 0x1000, IMAGE_SCN_MEM_READ | IMAGE_SCN_MEM_EXECUTE),
        (b".rdata", RDATA_RVA, RDATA_SIZE, IMAGE_SCN_MEM_READ),
        (b".bss", BSS_RVA, BSS_SIZE, IMAGE_SCN_MEM_READ | IMAGE_SCN_MEM_WRITE),
        (b".data", DATA_RVA, DATA_SIZE, IMAGE_SCN_MEM_READ | IMAGE_SCN_MEM_WRITE),
        (
            b".reloc",
            0xC000,
            0x1000,
            IMAGE_SCN_MEM_READ | IMAGE_SCN_MEM_WRITE | IMAGE_SCN_MEM_DISCARDABLE,
        ),
    ];
    for (i, (name, rva, sz, chars)) in defs.iter().enumerate() {
        let s = secs + (i * 40) as u64;
        mem.write(s, name);
        mem.write_u32(s + 8, *sz);
        mem.write_u32(s + 12, *rva);
        mem.write_u32(s + 16, *sz);
        mem.write_u32(s + 36, *chars);
    }
}

struct FNameBuilder {
    base: u64,
    cursor: usize,
    ids: HashMap<String, u32>,
}

impl FNameBuilder {
    fn new(mem: &MockMemory, block0_base: u64) -> Self {
        mem.write(block0_base, FNAME_BLOCK0_PATTERN);
        let mut ids = HashMap::new();
        ids.insert("None".into(), 0);
        ids.insert("ByteProperty".into(), 3); // offset 6 >> 1
        Self {
            base: block0_base,
            cursor: FNAME_BLOCK0_PATTERN.len(),
            ids,
        }
    }

    fn intern(&mut self, mem: &MockMemory, s: &str) -> u32 {
        if let Some(&id) = self.ids.get(s) {
            return id;
        }
        // Align to 2-byte stride.
        if (self.cursor & 1) != 0 {
            self.cursor += 1;
        }
        let id = (self.cursor >> 1) as u32;
        let hdr = (s.len() as u16) << 6; // ANSI
        mem.write_u16(self.base + self.cursor as u64, hdr);
        mem.write(self.base + self.cursor as u64 + 2, s.as_bytes());
        self.cursor += 2 + s.len();
        if (self.cursor & 1) != 0 {
            self.cursor += 1;
        }
        self.ids.insert(s.to_string(), id);
        id
    }
}

fn write_uobject(mem: &MockMemory, addr: u64, flags: u32, idx: u32, cls: u64, name_idx: u32, outer: u64) {
    mem.write_u64(addr, VTABLE_OBJ);
    mem.write_u32(addr + 0x08, flags);
    mem.write_u32(addr + 0x0C, idx);
    mem.write_u64(addr + 0x10, cls);
    mem.write_u32(addr + 0x18, name_idx);
    mem.write_u32(addr + 0x1C, 0);
    mem.write_u64(addr + 0x20, outer);
}

#[test]
fn pe64_parser_and_fingerprint_determinism() {
    let mem = MockMemory::new(100, 12345, MOD_BASE, MOD_SIZE);
    build_synthetic_pe(&mem, 0x67A1_B2C3, 0x0012_3456);

    let pe = PeInfo::parse_from_memory(&mem).expect("valid PE64");
    assert_eq!(pe.build_fingerprint, "pe:67a1b2c3:00100000:00123456");
    let rdata = pe.rdata.as_ref().expect(".rdata found");
    assert_eq!(rdata.start, MOD_BASE + RDATA_RVA as u64);
    assert!(pe.is_vtable_valid(VTABLE_OBJ));
    assert!(!pe.is_vtable_valid(VTABLE_OBJ + 1)); // unaligned
    assert!(!pe.is_vtable_valid(MOD_BASE + DATA_RVA as u64)); // .data not .rdata

    // RW priority: .data before .bss, discardable .reloc excluded!
    let rw_names: Vec<&str> = pe.rw_sections.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(rw_names, vec![".data", ".bss"]);
}

#[test]
fn pe64_parser_rejects_corrupt_magic() {
    let mem = MockMemory::new(1, 1, MOD_BASE, MOD_SIZE);
    mem.map(MOD_BASE, MOD_SIZE, PAGE_READONLY, MEM_IMAGE);
    mem.write_u16(MOD_BASE, 0xDEAD);
    assert!(matches!(PeInfo::parse_from_memory(&mem), Err(ReaderError::InvalidPe(_))));
}

#[test]
fn fname_pool_zero_block_regression_and_bounds_guard() {
    let mem = MockMemory::new(1, 1, MOD_BASE, MOD_SIZE);
    build_synthetic_pe(&mem, 1, 1);

    let block0 = 0x2_0000_0000u64;
    let block1 = 0x2_0002_0000u64;
    let pool_struct = MOD_BASE + DATA_RVA as u64 + 0x100;
    let blocks_addr = pool_struct + 8;

    mem.map(block0, FNAME_BLOCK_SIZE, PAGE_READWRITE, MEM_PRIVATE);
    mem.map(block1, FNAME_BLOCK_SIZE, PAGE_READWRITE, MEM_PRIVATE);
    mem.write(block0, FNAME_BLOCK0_PATTERN);

    // Block 1 initially unallocated (0)!
    mem.write_u32(pool_struct, 0);
    mem.write_u32(pool_struct + 4, 0x40);
    mem.write_u64(blocks_addr, block0);
    mem.write_u64(blocks_addr + 8, 0);

    // Write UTF-16LE entry "飞机" at block1 offset 0.
    let wide_units: Vec<u16> = "飞机".encode_utf16().collect();
    let wide_hdr = ((wide_units.len() as u16) << 6) | 1; // wide bit set
    mem.write_u16(block1, wide_hdr);
    for (i, u) in wide_units.iter().enumerate() {
        mem.write_u16(block1 + 2 + (i * 2) as u64, *u);
    }

    // Write a corrupt entry right near the end of block0 that overflows 128 KB.
    let bad_off = FNAME_BLOCK_SIZE - 8;
    mem.write_u16(block0 + bad_off as u64, 20u16 << 6); // claims 20 bytes, only 6 left!
    let bad_id = (bad_off >> 1) as u32;

    let pe = PeInfo::parse_from_memory(&mem).unwrap();
    let mut pool = FNamePool::discover(&mem, &pe, None).expect("Tier 1 FNamePool discovery");

    assert_eq!(pool.resolve(&mem, 0, 0).as_deref(), Some("None"));
    assert_eq!(pool.resolve(&mem, 0, 5).as_deref(), Some("None_4"));
    assert_eq!(pool.resolve(&mem, 3, 0).as_deref(), Some("ByteProperty"));

    // Cross-block overflow entry must be rejected and NOT cached.
    assert_eq!(pool.resolve(&mem, bad_id, 0), None);

    // Unallocated block 1 returns None AND MUST NOT BE CACHED as 0.
    let block1_id = 1u32 << 16;
    assert_eq!(pool.resolve(&mem, block1_id, 0), None);

    // Now simulate UE allocating block 1!
    mem.write_u64(blocks_addr + 8, block1);
    assert_eq!(pool.resolve(&mem, block1_id, 0).as_deref(), Some("飞机"));
}

#[test]
fn gobjects_unpacked57_discovery_and_filtered_scan() {
    let mem = MockMemory::new(1, 1, MOD_BASE, MOD_SIZE);
    build_synthetic_pe(&mem, 1, 1);

    let block0 = 0x2_0000_0000u64;
    let pool_struct = MOD_BASE + DATA_RVA as u64 + 0x100;
    mem.map(block0, FNAME_BLOCK_SIZE, PAGE_READWRITE, MEM_PRIVATE);
    let mut fb = FNameBuilder::new(&mem, block0);
    mem.write_u32(pool_struct, 0);
    mem.write_u32(pool_struct + 4, 0x200);
    mem.write_u64(pool_struct + 8, block0);

    let chunk_tbl = 0x2_0100_0000u64;
    let chunk0 = 0x2_0200_0000u64;
    let obj_heap = 0x2_0300_0000u64;
    mem.map(chunk_tbl, 0x1000, PAGE_READWRITE, MEM_PRIVATE);
    mem.map(chunk0, 0x4000, PAGE_READWRITE, MEM_PRIVATE);
    mem.map(obj_heap, 0x8000, PAGE_READWRITE, MEM_PRIVATE);

    let cls_hazard = obj_heap + 0x100;
    let cls_other = obj_heap + 0x200;
    let pkg = obj_heap + 0x300;
    let nm_hz = fb.intern(&mem, "TJHazard_1");
    let nm_cdo = fb.intern(&mem, "Default__TJHazard");

    let count = 120u32;
    for i in 0..count {
        let obj = obj_heap + 0x400 + (i as u64) * 0x40;
        let cls = match i {
            10 | 11 => cls_hazard,
            _ => cls_other,
        };
        let flags = if i == 11 { RF_BEGIN_DESTROYED } else { 0 };
        let nm = if i == 10 { nm_hz } else { nm_cdo };
        write_uobject(&mem, obj, flags, i, cls, nm, pkg);

        // UE 5.8 Unpacked57: FlagsAndRefCount @ +0x00, Object @ +0x08
        let slot = chunk0 + (i as u64) * FUOBJECT_ITEM_SIZE as u64;
        mem.write_u64(slot + FUOBJECT_ITEM_OBJECT_OFF as u64, obj);
    }
    // Add one Default__ hazard at slot 12 with clean flags to verify name filter.
    let cdo_obj = obj_heap + 0x400 + 12 * 0x40;
    write_uobject(&mem, cdo_obj, 0, 12, cls_hazard, nm_cdo, pkg);

    mem.write_u64(chunk_tbl, chunk0);
    let gobj_addr = MOD_BASE + DATA_RVA as u64 + 0x400;
    mem.write_u64(gobj_addr, chunk_tbl);
    mem.write_i32(gobj_addr + 8, count as i32);
    mem.write_i32(gobj_addr + 12, 200);
    mem.write_i32(gobj_addr + 16, 1);
    mem.write_i32(gobj_addr + 20, 16);

    let pe = PeInfo::parse_from_memory(&mem).unwrap();
    let mut fname = FNamePool::discover(&mem, &pe, None).unwrap();
    let go = GObjects::discover(&mem, &pe, None).expect("Unpacked57 discovered");
    assert_eq!(go.num_elements, count);

    let expected = ExpectedClassPtrs {
        tj_game_state: 0x000D_EAD1,
        tj_plane: 0x000D_EAD2,
        tj_player_controller: 0x000D_EAD3,
        tj_crew: 0x000D_EAD4,
        tj_station: 0x000D_EAD5,
        tj_hazard: cls_hazard,
        tj_passenger: 0x000D_EAD7,
        tj_item: 0x000D_EAD8,
        tj_player_state: None,
        u_local_player: None,
        tj_local_player: None,
    };
    let filtered = go.scan_filtered(&mem, &pe, &mut fname, &expected).unwrap();
    // Only slot 10 survives (slot 11 is RF_BEGIN_DESTROYED, slot 12 is Default__TJHazard).
    assert_eq!(filtered.hazards, vec![(obj_heap + 0x400 + 10 * 0x40, 10)]);
}

#[test]
fn anti_corrupt_hazards_passengers_and_flight() {
    let mem = MockMemory::new(1, 1, MOD_BASE, MOD_SIZE);
    build_synthetic_pe(&mem, 1, 1);
    let pe = PeInfo::parse_from_memory(&mem).unwrap();

    let heap = 0x2_1000_0000u64;
    mem.map(heap, 0x10000, PAGE_READWRITE, MEM_PRIVATE);
    let pkg = heap + 0x100;

    let expected = ExpectedClassPtrs {
        tj_game_state: heap + 0x200,
        tj_plane: heap + 0x210,
        tj_player_controller: heap + 0x220,
        tj_crew: heap + 0x230,
        tj_station: heap + 0x240,
        tj_hazard: heap + 0x250,
        tj_passenger: heap + 0x260,
        tj_item: heap + 0x270,
        tj_player_state: None,
        u_local_player: Some(heap + 0x280),
        tj_local_player: None,
    };
    let offsets = default_cl58210709_offsets();

    // 1. Valid Fire hazard
    let hz_good = heap + 0x1000;
    write_uobject(&mem, hz_good, 0, 5, expected.tj_hazard, 0, pkg);
    mem.write_u8(hz_good + 0x2A8, 0); // Fire
    mem.write_f32(hz_good + 0x2AC, 0.72);
    mem.write_i32(hz_good + 0x2B0, 3);
    mem.write_f32(hz_good + 0x2B4, 0.10);
    let h = read_hazard(&mem, &pe, hz_good, Some(5), 1000, &offsets, &expected).unwrap();
    assert_eq!(h.kind, HazardKind::Fire);
    assert_eq!(h.slot, 3);

    // 2. Zeroed-memory Fire#0 lvl=0.00 ghost (even with valid header!) -> REJECTED!
    let hz_zero = heap + 0x1400;
    write_uobject(&mem, hz_zero, 0, 6, expected.tj_hazard, 0, pkg);
    mem.write_u8(hz_zero + 0x2A8, 0);
    mem.write_f32(hz_zero + 0x2AC, 0.0);
    mem.write_i32(hz_zero + 0x2B0, 0);
    mem.write_f32(hz_zero + 0x2B4, 0.0);
    assert!(read_hazard(&mem, &pe, hz_zero, Some(6), 1000, &offsets, &expected).is_none());

    // 3. GC garbage slots/levels/NaN from run5 -> REJECTED!
    for (bad_slot, bad_lvl, bad_prog) in [
        (1132462080i32, 0.5f32, 0.0f32),
        (-2000773120i32, 0.5f32, 0.0f32),
        (1090519040i32, 44.0f32, 8.0f32),
        (0i32, f32::NAN, 0.0f32),
        (0i32, 0.5f32, f32::INFINITY),
    ] {
        let hz_bad = heap + 0x1800;
        write_uobject(&mem, hz_bad, 0, 7, expected.tj_hazard, 0, pkg);
        mem.write_u8(hz_bad + 0x2A8, 0);
        mem.write_f32(hz_bad + 0x2AC, bad_lvl);
        mem.write_i32(hz_bad + 0x2B0, bad_slot);
        mem.write_f32(hz_bad + 0x2B4, bad_prog);
        assert!(read_hazard(&mem, &pe, hz_bad, Some(7), 1000, &offsets, &expected).is_none());
    }

    // 4. Destroyed actor with valid numbers -> REJECTED by Layer-1!
    let hz_dead = heap + 0x1C00;
    write_uobject(&mem, hz_dead, RF_BEGIN_DESTROYED, 8, expected.tj_hazard, 0, pkg);
    mem.write_u8(hz_dead + 0x2A8, 0);
    mem.write_f32(hz_dead + 0x2AC, 0.8);
    mem.write_i32(hz_dead + 0x2B0, 1);
    mem.write_f32(hz_dead + 0x2B4, 0.2);
    assert!(read_hazard(&mem, &pe, hz_dead, Some(8), 1000, &offsets, &expected).is_none());

    // 5. Three unseated passengers (seat_index == -1) keep distinct entity_ids!
    let mut pax = Vec::new();
    for i in 0..3u64 {
        let pa = heap + 0x2000 + i * 0x1000;
        write_uobject(&mem, pa, 0, 20 + i as u32, expected.tj_passenger, 0, pkg);
        mem.write_u8(pa + 0x940, PaxState::Boarding as u8);
        mem.write_i32(pa + 0x990, -1);
        mem.write_f32(pa + 0x994, 85.0);
        mem.write_u8(pa + 0x9F8, if i == 1 { 1 } else { 0 });
        mem.write_u8(pa + 0xA71, PaxNeed::Coffee as u8);
        mem.write_u8(pa + 0xA8C, 0);
        pax.push(read_passenger(&mem, &pe, pa, Some(20 + i as u32), 1000, &offsets, &expected).unwrap());
    }
    assert_eq!(pax.len(), 3);
    assert_ne!(pax[0].entity_id, pax[1].entity_id);
    assert_ne!(pax[1].entity_id, pax[2].entity_id);
    assert!(pax[1].buckled);
    assert_eq!(pax[0].need, Some(PaxNeed::Coffee));

    // 6. TJPlane Weather u8 @0x54 with garbage 0xFF in padding bytes 0x55..0x57!
    let plane = heap + 0x6000;
    write_uobject(&mem, plane, 0, 30, expected.tj_plane, 0, pkg);
    let fbase = plane + 0x2CC;
    mem.write_f32(fbase + 0x08, 1200.0); // Alt
    mem.write_f32(fbase + 0x20, 120.0); // Speed
    mem.write_f32(fbase + 0x30, 95.0); // Hull
    mem.write_f32(fbase + 0x50, 45_000.0); // DestX
    mem.write_u8(fbase + 0x54, WeatherKind::Storm as u8);
    // Inject IEEE-754 quiet NaN pattern in padding bytes 0x55..0x57!
    mem.write(fbase + 0x55, &[0xFF, 0xFF, 0x7F]);
    mem.write_f32(fbase + 0x58, 0.8); // WeatherPower
    mem.write_f32(fbase + 0x60, -100.0); // APTripAt
    mem.write_u8(fbase + 0x64, 0b0101_0001); // AIRBORNE | BELT | ENG0
    mem.write_u8(fbase + 0x65, 0b1000_0000); // GPWS
    let vp = read_plane(&mem, &pe, plane, Some(30), 1000, &offsets, &expected).unwrap();
    assert_eq!(vp.flight.weather, WeatherKind::Storm);
    assert!(vp.flight.flags.contains(FlightFlags::AIRBORNE | FlightFlags::BELT | FlightFlags::ENG0 | FlightFlags::GPWS));
    assert!(!vp.flight.flags.contains(FlightFlags::GEAR));

    // Corrupt Alt = NaN drops the entire plane snapshot.
    mem.write_f32(fbase + 0x08, f32::NAN);
    assert!(read_plane(&mem, &pe, plane, Some(30), 1000, &offsets, &expected).is_none());
    // Fix Alt, corrupt Weather = 99 -> drops snapshot.
    mem.write_f32(fbase + 0x08, 1200.0);
    mem.write_u8(fbase + 0x54, 99);
    assert!(read_plane(&mem, &pe, plane, Some(30), 1000, &offsets, &expected).is_none());
}

#[test]
fn listen_server_host_local_pc_selection() {
    let mem = MockMemory::new(1, 1, MOD_BASE, MOD_SIZE);
    build_synthetic_pe(&mem, 1, 1);
    let pe = PeInfo::parse_from_memory(&mem).unwrap();
    let heap = 0x2_2000_0000u64;
    mem.map(heap, 0x10000, PAGE_READWRITE, MEM_PRIVATE);
    let pkg = heap + 0x100;

    let cls_pc = heap + 0x200;
    let cls_local = heap + 0x210;
    let cls_net = heap + 0x220;

    let expected = ExpectedClassPtrs {
        tj_game_state: heap + 0x300,
        tj_plane: heap + 0x310,
        tj_player_controller: cls_pc,
        tj_crew: heap + 0x320,
        tj_station: heap + 0x330,
        tj_hazard: heap + 0x340,
        tj_passenger: heap + 0x350,
        tj_item: heap + 0x360,
        tj_player_state: None,
        u_local_player: Some(cls_local),
        tj_local_player: None,
    };
    let mut offsets = default_cl58210709_offsets();
    offsets.player_controller.player = Some(0x300);
    offsets.player_controller.net_connection = Some(0x308);

    // PC0 & PC1 are remote clients (Player -> SteamSocketsNetConnection, non-null NetConnection).
    // PC2 is the local Listen-Server Host (Player -> LocalPlayer, null NetConnection).
    let pc0 = heap + 0x1000;
    let pc1 = heap + 0x1400;
    let pc2 = heap + 0x1800;
    let p_net0 = heap + 0x2000;
    let p_net1 = heap + 0x2100;
    let p_local = heap + 0x2200;

    write_uobject(&mem, p_net0, 0, 50, cls_net, 0, pkg);
    write_uobject(&mem, p_net1, 0, 51, cls_net, 0, pkg);
    write_uobject(&mem, p_local, 0, 52, cls_local, 0, pkg);

    write_uobject(&mem, pc0, 0, 10, cls_pc, 0, pkg);
    mem.write_u64(pc0 + 0x300, p_net0);
    mem.write_u64(pc0 + 0x308, p_net0);

    write_uobject(&mem, pc1, 0, 11, cls_pc, 0, pkg);
    mem.write_u64(pc1 + 0x300, p_net1);
    mem.write_u64(pc1 + 0x308, p_net1);

    write_uobject(&mem, pc2, 0, 12, cls_pc, 0, pkg);
    mem.write_u64(pc2 + 0x300, p_local);
    mem.write_u64(pc2 + 0x308, 0);

    let pcs = vec![(pc0, 10), (pc1, 11), (pc2, 12)];
    let picked = select_local_player_controller(&mem, &pe, &pcs, 1000, &offsets, &expected, |_| None);
    assert_eq!(picked, Some((pc2, 12)));

    // Secondary NetConnection == 0 tiebreaker when Player ptr is unreflected.
    let mut off_nc = offsets.clone();
    off_nc.player_controller.player = None;
    let picked_nc = select_local_player_controller(&mem, &pe, &pcs, 1000, &off_nc, &expected, |_| None);
    assert_eq!(picked_nc, Some((pc2, 12)));

    // Final fallback: lowest InternalIndex.
    let mut off_fb = offsets.clone();
    off_fb.player_controller.player = None;
    off_fb.player_controller.net_connection = None;
    let picked_fb = select_local_player_controller(&mem, &pe, &pcs, 1000, &off_fb, &expected, |_| None);
    assert_eq!(picked_fb, Some((pc0, 10)));
}

#[test]
fn scan_cache_pid_reuse_guard() {
    let mut cache = ScanCache::default();
    cache.record(
        4242,
        133_800_000_000_000,
        0x0001_4000_0000,
        "pe:11112222:00100000:00000000".into(),
        0x097E_A100,
        0x0980_0200,
    );

    // Matching (pid, creation_time, module_base) -> HIT.
    assert!(cache
        .lookup_pid(4242, 133_800_000_000_000, 0x0001_4000_0000)
        .is_some());
    // Same PID, DIFFERENT creation_time (OS PID reuse!) -> MISS -> falls back to by_build.
    assert!(cache
        .lookup_pid(4242, 133_999_999_999_999, 0x0001_4000_0000)
        .is_none());
    assert!(cache.lookup_pid(4242, 0, 0x0001_4000_0000).is_none());
    assert!(cache.lookup_build("pe:11112222:00100000:00000000").is_some());
}

#[test]
fn multi_pid_selection_ranking() {
    let cands = vec![
        ProcessCandidate {
            pid: 9999,
            creation_time: 900,
            has_visible_main_window: false,
            is_foreground: false,
            client_area: 0,
        },
        ProcessCandidate {
            pid: 1000,
            creation_time: 500,
            has_visible_main_window: true,
            is_foreground: false,
            client_area: 1920 * 1080,
        },
        ProcessCandidate {
            pid: 1001,
            creation_time: 600,
            has_visible_main_window: true,
            is_foreground: false,
            client_area: 1920 * 1080,
        },
    ];
    assert_eq!(select_best_process(&cands).unwrap().pid, 1001);
}

#[test]
fn reflection_full_and_missing_field_and_way_unknown() {
    let mem = MockMemory::new(1, 1, MOD_BASE, MOD_SIZE);
    build_synthetic_pe(&mem, 1, 1);

    let block0 = 0x2_0000_0000u64;
    let pool_struct = MOD_BASE + DATA_RVA as u64 + 0x100;
    mem.map(block0, FNAME_BLOCK_SIZE, PAGE_READWRITE, MEM_PRIVATE);
    let mut fb = FNameBuilder::new(&mem, block0);
    mem.write_u32(pool_struct, 0);
    mem.write_u32(pool_struct + 4, 0x2000);
    mem.write_u64(pool_struct + 8, block0);

    let heap = 0x2_3000_0000u64;
    mem.map(heap, 0x40000, PAGE_READWRITE, MEM_PRIVATE);
    let mut next_addr = heap + 0x1000;
    let mut alloc = |sz: usize| -> u64 {
        let a = next_addr;
        next_addr += ((sz + 0xF) & !0xF) as u64;
        a
    };

    // Build FFieldClass descriptors.
    let mut fcls = HashMap::new();
    for name in [
        "ByteProperty",
        "EnumProperty",
        "BoolProperty",
        "IntProperty",
        "Int16Property",
        "FloatProperty",
        "DoubleProperty",
        "ObjectProperty",
        "StructProperty",
        "ArrayProperty",
    ] {
        let a = alloc(0x18);
        // UE 5.8 真机：FFieldClass 开头 8 字节为指针，FName Name 在 +0x08。
        mem.write_u64(a, 0);
        mem.write_u32(a + FFIELDCLASS_NAME as u64, fb.intern(&mem, name));
        fcls.insert(name, a);
    }

    let make_prop = |alloc_fn: &mut dyn FnMut(usize) -> u64,
                     fb: &mut FNameBuilder,
                     name: &str,
                     cls: &str,
                     elem_sz: i32,
                     off: i32,
                     extra: u64,
                     bool_meta: Option<(u8, u8, u8, u8)>|
     -> u64 {
        let p = alloc_fn(0x80);
        mem.write_u64(p, VTABLE_FFIELD);
        mem.write_u64(p + FF_CLASSPRIVATE as u64, fcls[cls]);
        mem.write_u32(p + FF_NAME as u64, fb.intern(&mem, name));
        mem.write_i32(p + FP_ARRAYDIM as u64, 1);
        mem.write_i32(p + FP_ELEMSIZE as u64, elem_sz);
        mem.write_i32(p + FP_OFFSET as u64, off);
        mem.write_u64(p + 0x70, extra);
        if let Some((fsz, boff, bmask, fmask)) = bool_meta {
            mem.write_u8(p + FBOOL_FIELD_SIZE as u64, fsz);
            mem.write_u8(p + FBOOL_BYTE_OFFSET as u64, boff);
            mem.write_u8(p + FBOOL_BYTE_MASK as u64, bmask);
            mem.write_u8(p + FBOOL_FIELD_MASK as u64, fmask);
        }
        p
    };

    let link_props = |struct_addr: u64, props: &[u64]| {
        if let Some(&first) = props.first() {
            mem.write_u64(struct_addr + USTRUCT_CHILDPROPS as u64, first);
            for w in props.windows(2) {
                mem.write_u64(w[0] + FF_NEXT as u64, w[1]);
            }
        }
        mem.write_u64(struct_addr + USTRUCT_SUPER as u64, 0);
        mem.write_i32(struct_addr + USTRUCT_PROPSIZE as u64, 0x1000);
    };

    let cls_class = alloc(0x80);
    let cls_sstruct = alloc(0x80);
    let pkg = alloc(0x40);
    let make_uobj_meta = |addr: u64, meta_cls: u64, fb: &mut FNameBuilder, name: &str| {
        write_uobject(&mem, addr, 0, 1, meta_cls, fb.intern(&mem, name), pkg);
    };
    make_uobj_meta(cls_class, cls_class, &mut fb, "Class");
    make_uobj_meta(cls_sstruct, cls_class, &mut fb, "ScriptStruct");

    // Inner struct for unknown Way element type -> non-fatal!
    let st_mystery_way = alloc(0x80);
    make_uobj_meta(st_mystery_way, cls_sstruct, &mut fb, "MysteryWayElem");
    let st_contract = alloc(0x80);
    make_uobj_meta(st_contract, cls_sstruct, &mut fb, "TJContract");
    let way_inner = make_prop(&mut alloc, &mut fb, "Way", "StructProperty", 12, 0, st_mystery_way, None);
    link_props(
        st_contract,
        &[
            make_prop(&mut alloc, &mut fb, "Biome", "ByteProperty", 1, 0x00, 0, None),
            make_prop(&mut alloc, &mut fb, "DistanceKm", "FloatProperty", 4, 0x04, 0, None),
            make_prop(&mut alloc, &mut fb, "Danger", "ByteProperty", 1, 0x08, 0, None),
            make_prop(&mut alloc, &mut fb, "Seed", "IntProperty", 4, 0x10, 0, None),
            make_prop(&mut alloc, &mut fb, "Way", "ArrayProperty", 16, 0x38, way_inner, None),
        ],
    );

    let st_flight = alloc(0x80);
    make_uobj_meta(st_flight, cls_sstruct, &mut fb, "TJFlight");
    let mut fprops = Vec::new();
    let ffloats: &[(&str, i32)] = &[
        ("X", 0x00), ("Y", 0x04), ("Alt", 0x08), ("Heading", 0x0C), ("APHeading", 0x10),
        ("APAltitude", 0x14), ("Pitch", 0x18), ("Roll", 0x1C), ("Speed", 0x20), ("VS", 0x24),
        ("Throttle", 0x28), ("Fuel", 0x2C), ("Hull", 0x30), ("Turb", 0x34), ("IceL", 0x40),
        ("IceR", 0x44), ("DestX", 0x50), ("WeatherPower", 0x58), ("OffRoute", 0x5C),
        ("APTripAt", 0x60),
    ];
    for &(n, o) in ffloats {
        fprops.push(make_prop(&mut alloc, &mut fb, n, "FloatProperty", 4, o, 0, None));
    }
    fprops.push(make_prop(&mut alloc, &mut fb, "Weather", "EnumProperty", 1, 0x54, 0, None));
    for (i, n) in [
        "bAirborne", "bGear", "bFlaps", "bAP", "bBelt", "bPower", "bEng0", "bEng1",
    ]
    .iter()
    .enumerate()
    {
        let mask = 1u8 << i;
        fprops.push(make_prop(&mut alloc, &mut fb, n, "BoolProperty", 1, 0x64, 0, Some((1, 0, mask, mask))));
    }
    for (i, n) in [
        "bStall", "bCrashed", "bLanded", "bSmooth", "bDoorOpen", "bDitched", "bBoost", "bGpws",
    ]
    .iter()
    .enumerate()
    {
        let mask = 1u8 << i;
        fprops.push(make_prop(&mut alloc, &mut fb, n, "BoolProperty", 1, 0x65, 0, Some((1, 0, mask, mask))));
    }
    link_props(st_flight, &fprops);

    let st_belt = alloc(0x80);
    make_uobj_meta(st_belt, cls_sstruct, &mut fb, "BeltStroke");
    link_props(
        st_belt,
        &[make_prop(&mut alloc, &mut fb, "bClose", "BoolProperty", 1, 0x18, 0, Some((1, 0, 0xFF, 0xFF)))],
    );

    let c_gs = alloc(0x80);
    make_uobj_meta(c_gs, cls_class, &mut fb, "TJGameState");
    link_props(
        c_gs,
        &[
            make_prop(&mut alloc, &mut fb, "Phase", "EnumProperty", 1, 0x311, 0, None),
            make_prop(&mut alloc, &mut fb, "PhaseStart", "FloatProperty", 4, 0x314, 0, None),
            make_prop(&mut alloc, &mut fb, "Money", "IntProperty", 4, 0x318, 0, None),
            make_prop(&mut alloc, &mut fb, "FlightsLeft", "IntProperty", 4, 0x328, 0, None),
            make_prop(&mut alloc, &mut fb, "Active", "StructProperty", 0x48, 0x358, st_contract, None),
            make_prop(&mut alloc, &mut fb, "SeatsTaken", "IntProperty", 4, 0x3E0, 0, None),
            make_prop(&mut alloc, &mut fb, "Plane", "ObjectProperty", 8, 0x400, 0, None),
        ],
    );

    let c_plane = alloc(0x80);
    make_uobj_meta(c_plane, cls_class, &mut fb, "TJPlane");
    let threat_kind_prop = make_prop(&mut alloc, &mut fb, "ThreatKind", "ByteProperty", 1, 0x350, 0, None);
    link_props(
        c_plane,
        &[
            make_prop(&mut alloc, &mut fb, "F", "StructProperty", 0x68, 0x2CC, st_flight, None),
            make_prop(&mut alloc, &mut fb, "WindowBroken", "Int16Property", 2, 0x334, 0, None),
            make_prop(&mut alloc, &mut fb, "WindowPatched", "Int16Property", 2, 0x336, 0, None),
            threat_kind_prop,
            make_prop(&mut alloc, &mut fb, "ThreatPos", "StructProperty", 24, 0x358, 0, None),
            make_prop(&mut alloc, &mut fb, "ThreatVel", "StructProperty", 24, 0x370, 0, None),
            make_prop(&mut alloc, &mut fb, "ThreatBorn", "FloatProperty", 4, 0x388, 0, None),
            make_prop(&mut alloc, &mut fb, "ThreatStart", "FloatProperty", 4, 0x38C, 0, None),
            make_prop(&mut alloc, &mut fb, "ThreatYaw", "FloatProperty", 4, 0x390, 0, None),
        ],
    );

    let c_pc = alloc(0x80);
    make_uobj_meta(c_pc, cls_class, &mut fb, "TJPlayerController");
    link_props(
        c_pc,
        &[
            make_prop(&mut alloc, &mut fb, "Pawn", "ObjectProperty", 8, 0x2E8, 0, None),
            make_prop(&mut alloc, &mut fb, "Player", "ObjectProperty", 8, 0x300, 0, None),
        ],
    );

    let c_crew = alloc(0x80);
    make_uobj_meta(c_crew, cls_class, &mut fb, "TJCrew");
    link_props(c_crew, &[make_prop(&mut alloc, &mut fb, "Seat", "ObjectProperty", 8, 0xE18, 0, None)]);

    let c_station = alloc(0x80);
    make_uobj_meta(c_station, cls_class, &mut fb, "TJStation");
    link_props(
        c_station,
        &[
            make_prop(&mut alloc, &mut fb, "Kind", "EnumProperty", 1, 0x300, 0, None),
            make_prop(&mut alloc, &mut fb, "Index", "IntProperty", 4, 0x304, 0, None),
            make_prop(&mut alloc, &mut fb, "State", "ByteProperty", 1, 0x308, 0, None),
            make_prop(&mut alloc, &mut fb, "Timer", "FloatProperty", 4, 0x30C, 0, None),
            make_prop(&mut alloc, &mut fb, "Progress", "FloatProperty", 4, 0x310, 0, None),
            make_prop(&mut alloc, &mut fb, "Occupant", "ObjectProperty", 8, 0x318, 0, None),
        ],
    );

    let c_hazard = alloc(0x80);
    make_uobj_meta(c_hazard, cls_class, &mut fb, "TJHazard");
    link_props(
        c_hazard,
        &[
            make_prop(&mut alloc, &mut fb, "Kind", "EnumProperty", 1, 0x2A8, 0, None),
            make_prop(&mut alloc, &mut fb, "Level", "FloatProperty", 4, 0x2AC, 0, None),
            make_prop(&mut alloc, &mut fb, "Slot", "IntProperty", 4, 0x2B0, 0, None),
            make_prop(&mut alloc, &mut fb, "Progress", "FloatProperty", 4, 0x2B4, 0, None),
        ],
    );

    let c_pax = alloc(0x80);
    make_uobj_meta(c_pax, cls_class, &mut fb, "TJPassenger");
    link_props(
        c_pax,
        &[
            make_prop(&mut alloc, &mut fb, "PState", "EnumProperty", 1, 0x940, 0, None),
            make_prop(&mut alloc, &mut fb, "SeatIndex", "IntProperty", 4, 0x990, 0, None),
            make_prop(&mut alloc, &mut fb, "BeltStroke", "StructProperty", 32, 0x9E0, st_belt, None),
        ],
    );

    let c_item = alloc(0x80);
    make_uobj_meta(c_item, cls_class, &mut fb, "TJItem");
    link_props(
        c_item,
        &[
            make_prop(&mut alloc, &mut fb, "Kind", "EnumProperty", 1, 0x2C8, 0, None),
            make_prop(&mut alloc, &mut fb, "Charge", "FloatProperty", 4, 0x2E0, 0, None),
            make_prop(&mut alloc, &mut fb, "bActive", "BoolProperty", 1, 0x2E4, 0, Some((1, 0, 0xFF, 0xFF))),
            make_prop(&mut alloc, &mut fb, "Holder", "ObjectProperty", 8, 0x2E8, 0, None),
        ],
    );

    let pe = PeInfo::parse_from_memory(&mem).unwrap();
    let mut fname = FNamePool::discover(&mem, &pe, None).unwrap();
    let mut cls_names = HashMap::new();
    cls_names.insert(cls_class, "Class".into());
    cls_names.insert(cls_sstruct, "ScriptStruct".into());

    let headers: Vec<tj_reader::gobjects::RawObjHeader> = [c_gs, c_plane, c_pc, c_crew, c_station, c_hazard, c_pax, c_item]
        .iter()
        .enumerate()
        .map(|(i, &addr)| {
            let mut b = [0u8; UOBJECT_HEADER_SIZE];
            mem.read_bytes(addr, &mut b);
            tj_reader::gobjects::RawObjHeader::from_bytes(addr, i as u32, &b).unwrap()
        })
        .collect();

    let bundle = resolve_all_offsets(&mem, &pe, &mut fname, &headers, &cls_names)
        .expect("reflection succeeds even with unknown Way struct");
    assert_eq!(bundle.offsets.passenger.belt_close.byte_offset, 0x9F8);
    assert!(matches!(bundle.offsets.way_layout, WayLayout::Unknown { .. }));
    assert!(!bundle.offsets.way_layout.has_waypoints());

    // Now break required TJPlane::ThreatKind name -> must fail with UnsupportedVersion naming it!
    let bad_name = fb.intern(&mem, "ThreatKind_RENAMED");
    mem.write_u32(threat_kind_prop + FF_NAME as u64, bad_name);
    let err = resolve_all_offsets(&mem, &pe, &mut fname, &headers, &cls_names).unwrap_err();
    match err {
        ReaderError::UnsupportedVersion { reason } => {
            assert!(reason.contains("TJPlane::ThreatKind"), "got: {reason}");
        }
        other => panic!("expected UnsupportedVersion, got {other:?}"),
    }
}

#[test]
fn layered_sampler_world_unloaded_and_epoch_bump() {
    let mem = MockMemory::new(1, 1, MOD_BASE, MOD_SIZE);
    build_synthetic_pe(&mem, 1, 1);

    let block0 = 0x2_0000_0000u64;
    let pool_struct = MOD_BASE + DATA_RVA as u64 + 0x100;
    mem.map(block0, FNAME_BLOCK_SIZE, PAGE_READWRITE, MEM_PRIVATE);
    let mut fb = FNameBuilder::new(&mem, block0);
    mem.write_u32(pool_struct, 0);
    mem.write_u32(pool_struct + 4, 0x200);
    mem.write_u64(pool_struct + 8, block0);

    let chunk_tbl = 0x2_0100_0000u64;
    let chunk0 = 0x2_0200_0000u64;
    let heap = 0x2_0300_0000u64;
    mem.map(chunk_tbl, 0x1000, PAGE_READWRITE, MEM_PRIVATE);
    mem.map(chunk0, 0x4000, PAGE_READWRITE, MEM_PRIVATE);
    mem.map(heap, 0x10000, PAGE_READWRITE, MEM_PRIVATE);

    let pkg = heap + 0x100;
    let cls_gs = heap + 0x200;
    let cls_plane = heap + 0x210;
    let cls_pc = heap + 0x220;
    let cls_crew = heap + 0x230;
    let cls_st = heap + 0x240;

    let gs_addr = heap + 0x1000;
    let plane_addr = heap + 0x1800;
    let pc_addr = heap + 0x2000;
    let crew_addr = heap + 0x2800;
    let st_addr = heap + 0x3800;

    let nm_gs = fb.intern(&mem, "TJGameState_0");
    let nm_plane = fb.intern(&mem, "TJPlane_0");
    let nm_pc = fb.intern(&mem, "TJPlayerController_0");
    let nm_crew = fb.intern(&mem, "TJCrew_0");
    let nm_st = fb.intern(&mem, "TJStation_0");

    write_uobject(&mem, gs_addr, 0, 0, cls_gs, nm_gs, pkg);
    mem.write_u8(gs_addr + 0x311, FlightPhase::Cruise as u8);
    mem.write_f32(gs_addr + 0x314, 100.0);
    mem.write_i32(gs_addr + 0x318, 500);
    mem.write_i32(gs_addr + 0x328, 3);
    mem.write_f32(gs_addr + 0x358 + 0x04, 45.0);
    mem.write_i32(gs_addr + 0x3E0, 6);
    mem.write_u64(gs_addr + 0x400, plane_addr);

    write_uobject(&mem, plane_addr, 0, 1, cls_plane, nm_plane, pkg);
    mem.write_f32(plane_addr + 0x2CC + 0x08, 1500.0);
    mem.write_f32(plane_addr + 0x2CC + 0x20, 110.0);
    mem.write_f32(plane_addr + 0x2CC + 0x30, 100.0);
    mem.write_f32(plane_addr + 0x2CC + 0x50, 45_000.0);
    mem.write_u8(plane_addr + 0x2CC + 0x54, WeatherKind::Clear as u8);
    mem.write_f32(plane_addr + 0x2CC + 0x60, -100.0);
    mem.write_u8(plane_addr + 0x2CC + 0x64, 0x01); // AIRBORNE

    write_uobject(&mem, pc_addr, 0, 2, cls_pc, nm_pc, pkg);
    mem.write_u64(pc_addr + 0x2E8, crew_addr);

    write_uobject(&mem, crew_addr, 0, 3, cls_crew, nm_crew, pkg);
    mem.write_u64(crew_addr + 0xE18, st_addr);

    write_uobject(&mem, st_addr, 0, 4, cls_st, nm_st, pkg);
    mem.write_u8(st_addr + 0x300, StationKind::PilotSeat as u8);
    mem.write_i32(st_addr + 0x304, 0);
    mem.write_u64(st_addr + 0x318, crew_addr);

    for (i, a) in [gs_addr, plane_addr, pc_addr, crew_addr, st_addr]
        .iter()
        .enumerate()
    {
        mem.write_u64(chunk0 + (i * FUOBJECT_ITEM_SIZE + FUOBJECT_ITEM_OBJECT_OFF) as u64, *a);
    }
    mem.write_u64(chunk_tbl, chunk0);
    let gobj_addr = MOD_BASE + DATA_RVA as u64 + 0x400;
    mem.write_u64(gobj_addr, chunk_tbl);
    mem.write_i32(gobj_addr + 8, 120);
    mem.write_i32(gobj_addr + 12, 200);
    mem.write_i32(gobj_addr + 16, 1);
    mem.write_i32(gobj_addr + 20, 16);

    let pe = PeInfo::parse_from_memory(&mem).unwrap();
    let fname = FNamePool::discover(&mem, &pe, None).unwrap();
    let go = GObjects::discover(&mem, &pe, None).unwrap();
    let expected = ExpectedClassPtrs {
        tj_game_state: cls_gs,
        tj_plane: cls_plane,
        tj_player_controller: cls_pc,
        tj_crew: cls_crew,
        tj_station: cls_st,
        tj_hazard: heap + 0x250,
        tj_passenger: heap + 0x260,
        tj_item: heap + 0x270,
        tj_player_state: None,
        u_local_player: None,
        tj_local_player: None,
    };

    let mut sampler = LayeredSampler::new(
        mem.clone(),
        pe,
        fname,
        go,
        expected,
        default_cl58210709_offsets(),
        1,
    );

    // Tick 0: enters world, emits Snapshot with PilotSeat.
    match sampler.step(0) {
        SampleStep::Event(SourceEvent::Snapshot(snap)) => {
            assert_eq!(snap.phase, FlightPhase::Cruise);
            assert_eq!(snap.local_seat, SeatRef::PilotSeat);
            assert_eq!(snap.crew_count, 1);
            assert_eq!(snap.world_epoch, 2);
            assert_eq!(snap.money, Some(500));
            assert!(snap.pax_telemetry_available);
        }
        other => panic!("expected Snapshot, got {other:?}"),
    }

    // Remove TJGameState (simulate player returning to Main Menu).
    mem.write_u64(chunk0 + FUOBJECT_ITEM_OBJECT_OFF as u64, 0);
    // While a world is active the scheduled Tier-C rescan runs every 2 s: the 1 s tick keeps
    // reading the still-cached TJGameState, and the 2 s tick notices it is gone.
    for t in 1..10 {
        let _ = sampler.step(t * 100);
    }
    assert!(
        !matches!(
            sampler.step(1000),
            SampleStep::Event(SourceEvent::WorldUnloaded { .. })
        ),
        "steady-state Tier-C cadence is 2 s once a world is active"
    );
    for t in 11..20 {
        let _ = sampler.step(t * 100);
    }
    // First empty Tier-C scan preserves world state and schedules an urgent confirmation scan.
    assert!(
        !matches!(
            sampler.step(2000),
            SampleStep::Event(SourceEvent::WorldUnloaded { .. })
        ),
        "single empty Tier-C scan must not emit premature WorldUnloaded"
    );
    // Second consecutive empty Tier-C scan confirms teardown quickly (~300 ms later).
    let mut unloaded_epoch = None;
    for t in 21..41 {
        if let SampleStep::Event(SourceEvent::WorldUnloaded { world_epoch, .. }) =
            sampler.step(t * 100)
        {
            unloaded_epoch = Some(world_epoch);
            break;
        }
    }
    assert_eq!(unloaded_epoch, Some(3), "expected WorldUnloaded on confirming scan");
}

#[test]
fn reflection_shifted_array_inner_at_0x78_resolves_way_and_cells() {
    let mem = MockMemory::new(1, 1, MOD_BASE, MOD_SIZE);
    build_synthetic_pe(&mem, 1, 1);

    let block0 = 0x2_0000_0000u64;
    let pool_struct = MOD_BASE + DATA_RVA as u64 + 0x100;
    mem.map(block0, FNAME_BLOCK_SIZE, PAGE_READWRITE, MEM_PRIVATE);
    let mut fb = FNameBuilder::new(&mem, block0);
    mem.write_u32(pool_struct, 0);
    mem.write_u32(pool_struct + 4, 0x2000);
    mem.write_u64(pool_struct + 8, block0);

    let heap = 0x2_4000_0000u64;
    mem.map(heap, 0x40000, PAGE_READWRITE, MEM_PRIVATE);
    let mut next_addr = heap + 0x1000;
    let mut alloc = |sz: usize| -> u64 {
        let a = next_addr;
        next_addr += ((sz + 0xF) & !0xF) as u64;
        a
    };

    let mut fcls = HashMap::new();
    for name in [
        "ByteProperty",
        "EnumProperty",
        "BoolProperty",
        "IntProperty",
        "Int16Property",
        "FloatProperty",
        "StructProperty",
        "ArrayProperty",
        "ObjectProperty",
    ] {
        let a = alloc(0x18);
        mem.write_u64(a, 0);
        mem.write_u32(a + FFIELDCLASS_NAME as u64, fb.intern(&mem, name));
        fcls.insert(name, a);
    }

    let make_prop = |alloc_fn: &mut dyn FnMut(usize) -> u64,
                     fb: &mut FNameBuilder,
                     name: &str,
                     cls: &str,
                     elem_sz: i32,
                     off: i32,
                     extra_off: usize,
                     extra: u64,
                     bool_meta: Option<(u8, u8, u8, u8)>|
     -> u64 {
        let p = alloc_fn(0x90);
        mem.write_u64(p, VTABLE_FFIELD);
        mem.write_u64(p + FF_CLASSPRIVATE as u64, fcls[cls]);
        mem.write_u32(p + FF_NAME as u64, fb.intern(&mem, name));
        mem.write_i32(p + FP_ARRAYDIM as u64, 1);
        mem.write_i32(p + FP_ELEMSIZE as u64, elem_sz);
        mem.write_i32(p + FP_OFFSET as u64, off);
        if extra_off != 0x70 {
            // Simulate EArrayPropertyFlags sitting at +0x70 shifting Inner to +0x78.
            mem.write_u64(p + 0x70, 1);
        }
        mem.write_u64(p + extra_off as u64, extra);
        if let Some((fsz, boff, bmask, fmask)) = bool_meta {
            mem.write_u8(p + FBOOL_FIELD_SIZE as u64, fsz);
            mem.write_u8(p + FBOOL_BYTE_OFFSET as u64, boff);
            mem.write_u8(p + FBOOL_BYTE_MASK as u64, bmask);
            mem.write_u8(p + FBOOL_FIELD_MASK as u64, fmask);
        }
        p
    };

    let link_props = |struct_addr: u64, props: &[u64]| {
        if let Some(&first) = props.first() {
            mem.write_u64(struct_addr + USTRUCT_CHILDPROPS as u64, first);
            for w in props.windows(2) {
                mem.write_u64(w[0] + FF_NEXT as u64, w[1]);
            }
        }
        mem.write_u64(struct_addr + USTRUCT_SUPER as u64, 0);
        mem.write_i32(struct_addr + USTRUCT_PROPSIZE as u64, 0x1000);
    };

    let cls_class = alloc(0x80);
    let cls_sstruct = alloc(0x80);
    let pkg = alloc(0x40);
    let make_uobj_meta = |addr: u64, meta_cls: u64, fb: &mut FNameBuilder, name: &str| {
        write_uobject(&mem, addr, 0, 1, meta_cls, fb.intern(&mem, name), pkg);
    };
    make_uobj_meta(cls_class, cls_class, &mut fb, "Class");
    make_uobj_meta(cls_sstruct, cls_class, &mut fb, "ScriptStruct");

    let st_vec2 = alloc(0x80);
    make_uobj_meta(st_vec2, cls_sstruct, &mut fb, "Vector2D");
    let st_cell = alloc(0x80);
    make_uobj_meta(st_cell, cls_sstruct, &mut fb, "TJWeatherCell");
    link_props(
        st_cell,
        &[
            make_prop(&mut alloc, &mut fb, "X", "FloatProperty", 4, 0x00, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "Y", "FloatProperty", 4, 0x04, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "R", "FloatProperty", 4, 0x08, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "Type", "ByteProperty", 1, 0x0C, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "Power", "FloatProperty", 4, 0x10, 0x70, 0, None),
        ],
    );

    let way_inner = make_prop(&mut alloc, &mut fb, "Way", "StructProperty", 16, 0, 0x70, st_vec2, None);
    let cells_inner = make_prop(&mut alloc, &mut fb, "Cells", "StructProperty", 24, 0, 0x70, st_cell, None);
    let way_prop = make_prop(&mut alloc, &mut fb, "Way", "ArrayProperty", 16, 0x38, 0x78, way_inner, None);
    let cells_prop = make_prop(&mut alloc, &mut fb, "Cells", "ArrayProperty", 16, 0x28, 0x78, cells_inner, None);

    let st_contract = alloc(0x80);
    make_uobj_meta(st_contract, cls_sstruct, &mut fb, "TJContract");
    link_props(
        st_contract,
        &[
            make_prop(&mut alloc, &mut fb, "Biome", "ByteProperty", 1, 0x00, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "DistanceKm", "FloatProperty", 4, 0x04, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "Danger", "ByteProperty", 1, 0x08, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "Seed", "IntProperty", 4, 0x10, 0x70, 0, None),
            cells_prop,
            way_prop,
        ],
    );

    let st_flight = alloc(0x80);
    make_uobj_meta(st_flight, cls_sstruct, &mut fb, "TJFlight");
    let mut fprops = Vec::new();
    let ffloats: &[(&str, i32)] = &[
        ("X", 0x00), ("Y", 0x04), ("Alt", 0x08), ("Heading", 0x0C), ("APHeading", 0x10),
        ("APAltitude", 0x14), ("Pitch", 0x18), ("Roll", 0x1C), ("Speed", 0x20), ("VS", 0x24),
        ("Throttle", 0x28), ("Fuel", 0x2C), ("Hull", 0x30), ("Turb", 0x34), ("IceL", 0x40),
        ("IceR", 0x44), ("DestX", 0x50), ("WeatherPower", 0x58), ("OffRoute", 0x5C),
        ("APTripAt", 0x60),
    ];
    for &(n, o) in ffloats {
        fprops.push(make_prop(&mut alloc, &mut fb, n, "FloatProperty", 4, o, 0x70, 0, None));
    }
    fprops.push(make_prop(&mut alloc, &mut fb, "Weather", "EnumProperty", 1, 0x54, 0x70, 0, None));
    for (i, n) in [
        "bAirborne", "bGear", "bFlaps", "bAP", "bBelt", "bPower", "bEng0", "bEng1",
    ]
    .iter()
    .enumerate()
    {
        let mask = 1u8 << i;
        fprops.push(make_prop(&mut alloc, &mut fb, n, "BoolProperty", 1, 0x64, 0x70, 0, Some((1, 0, mask, mask))));
    }
    for (i, n) in [
        "bStall", "bCrashed", "bLanded", "bSmooth", "bDoorOpen", "bDitched", "bBoost", "bGpws",
    ]
    .iter()
    .enumerate()
    {
        let mask = 1u8 << i;
        fprops.push(make_prop(&mut alloc, &mut fb, n, "BoolProperty", 1, 0x65, 0x70, 0, Some((1, 0, mask, mask))));
    }
    link_props(st_flight, &fprops);

    let st_belt = alloc(0x80);
    make_uobj_meta(st_belt, cls_sstruct, &mut fb, "BeltStroke");
    link_props(
        st_belt,
        &[make_prop(&mut alloc, &mut fb, "bClose", "BoolProperty", 1, 0x18, 0x70, 0, Some((1, 0, 0xFF, 0xFF)))],
    );

    let c_gs = alloc(0x80);
    make_uobj_meta(c_gs, cls_class, &mut fb, "TJGameState");
    link_props(
        c_gs,
        &[
            make_prop(&mut alloc, &mut fb, "Phase", "EnumProperty", 1, 0x311, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "PhaseStart", "FloatProperty", 4, 0x314, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "Money", "IntProperty", 4, 0x318, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "FlightsLeft", "IntProperty", 4, 0x328, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "Active", "StructProperty", 0x48, 0x358, 0x70, st_contract, None),
            make_prop(&mut alloc, &mut fb, "SeatsTaken", "IntProperty", 4, 0x3E0, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "Plane", "ObjectProperty", 8, 0x400, 0x70, 0, None),
        ],
    );

    let c_plane = alloc(0x80);
    make_uobj_meta(c_plane, cls_class, &mut fb, "TJPlane");
    link_props(
        c_plane,
        &[
            make_prop(&mut alloc, &mut fb, "F", "StructProperty", 0x68, 0x2CC, 0x70, st_flight, None),
            make_prop(&mut alloc, &mut fb, "WindowBroken", "Int16Property", 2, 0x334, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "WindowPatched", "Int16Property", 2, 0x336, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "ThreatKind", "ByteProperty", 1, 0x350, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "ThreatPos", "StructProperty", 24, 0x358, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "ThreatVel", "StructProperty", 24, 0x370, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "ThreatBorn", "FloatProperty", 4, 0x388, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "ThreatStart", "FloatProperty", 4, 0x38C, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "ThreatYaw", "FloatProperty", 4, 0x390, 0x70, 0, None),
        ],
    );

    let c_pc = alloc(0x80);
    make_uobj_meta(c_pc, cls_class, &mut fb, "TJPlayerController");
    link_props(
        c_pc,
        &[
            make_prop(&mut alloc, &mut fb, "Pawn", "ObjectProperty", 8, 0x2E8, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "Player", "ObjectProperty", 8, 0x300, 0x70, 0, None),
        ],
    );

    let c_crew = alloc(0x80);
    make_uobj_meta(c_crew, cls_class, &mut fb, "TJCrew");
    link_props(c_crew, &[make_prop(&mut alloc, &mut fb, "Seat", "ObjectProperty", 8, 0xE18, 0x70, 0, None)]);

    let c_station = alloc(0x80);
    make_uobj_meta(c_station, cls_class, &mut fb, "TJStation");
    link_props(
        c_station,
        &[
            make_prop(&mut alloc, &mut fb, "Kind", "EnumProperty", 1, 0x300, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "Index", "IntProperty", 4, 0x304, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "State", "ByteProperty", 1, 0x308, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "Timer", "FloatProperty", 4, 0x30C, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "Progress", "FloatProperty", 4, 0x310, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "Occupant", "ObjectProperty", 8, 0x318, 0x70, 0, None),
        ],
    );

    let c_hazard = alloc(0x80);
    make_uobj_meta(c_hazard, cls_class, &mut fb, "TJHazard");
    link_props(
        c_hazard,
        &[
            make_prop(&mut alloc, &mut fb, "Kind", "EnumProperty", 1, 0x2A8, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "Level", "FloatProperty", 4, 0x2AC, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "Slot", "IntProperty", 4, 0x2B0, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "Progress", "FloatProperty", 4, 0x2B4, 0x70, 0, None),
        ],
    );

    let c_pax = alloc(0x80);
    make_uobj_meta(c_pax, cls_class, &mut fb, "TJPassenger");
    link_props(
        c_pax,
        &[
            make_prop(&mut alloc, &mut fb, "PState", "EnumProperty", 1, 0x940, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "SeatIndex", "IntProperty", 4, 0x990, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "BeltStroke", "StructProperty", 32, 0x9E0, 0x70, st_belt, None),
        ],
    );

    let c_item = alloc(0x80);
    make_uobj_meta(c_item, cls_class, &mut fb, "TJItem");
    link_props(
        c_item,
        &[
            make_prop(&mut alloc, &mut fb, "Kind", "EnumProperty", 1, 0x2C8, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "Charge", "FloatProperty", 4, 0x2E0, 0x70, 0, None),
            make_prop(&mut alloc, &mut fb, "bActive", "BoolProperty", 1, 0x2E4, 0x70, 0, Some((1, 0, 0xFF, 0xFF))),
            make_prop(&mut alloc, &mut fb, "Holder", "ObjectProperty", 8, 0x2E8, 0x70, 0, None),
        ],
    );

    let pe = PeInfo::parse_from_memory(&mem).unwrap();
    let mut fname = FNamePool::discover(&mem, &pe, None).unwrap();
    let mut cls_names = HashMap::new();
    cls_names.insert(cls_class, "Class".into());
    cls_names.insert(cls_sstruct, "ScriptStruct".into());

    let headers: Vec<tj_reader::gobjects::RawObjHeader> = [c_gs, c_plane, c_pc, c_crew, c_station, c_hazard, c_pax, c_item]
        .iter()
        .enumerate()
        .map(|(i, &addr)| {
            let mut b = [0u8; UOBJECT_HEADER_SIZE];
            mem.read_bytes(addr, &mut b);
            tj_reader::gobjects::RawObjHeader::from_bytes(addr, i as u32, &b).unwrap()
        })
        .collect();

    let bundle = resolve_all_offsets(&mem, &pe, &mut fname, &headers, &cls_names)
        .expect("reflection resolves shifted FArrayProperty::Inner at +0x78");
    assert_eq!(bundle.offsets.way_layout, WayLayout::Vec2F64 { stride: 16 });
    let wc = bundle
        .offsets
        .weather_cell
        .expect("TJContract::Cells resolves cleanly at +0x78");
    assert_eq!(wc.elem_size, 24);
    assert_eq!(wc.x, 0x00);
    assert_eq!(wc.y, 0x04);
    assert_eq!(wc.r, 0x08);
    assert_eq!(wc.cell_type, 0x0C);
    assert_eq!(wc.power, 0x10);

    // Clear +0x78 so no candidate validates -> diagnostic hex dump covers +0x70..+0x88.
    mem.write_u64(way_prop + 0x78, 0);
    let diag_bundle = resolve_all_offsets(&mem, &pe, &mut fname, &headers, &cls_names)
        .expect("invalid Way Inner remains non-fatal");
    match diag_bundle.offsets.way_layout {
        WayLayout::Unknown { diagnostic } => {
            for slot in ["+0x70=", "+0x78=", "+0x80=", "+0x88="] {
                assert!(diagnostic.contains(slot), "missing {slot} in diagnostic: {diagnostic}");
            }
        }
        other => panic!("expected Unknown diagnostic, got {other:?}"),
    }
}

#[test]
fn gobjects_chunk_read_failure_returns_err() {
    let mem = MockMemory::new(1, 1, MOD_BASE, MOD_SIZE);
    let chunk_tbl = 0x2_0100_0000u64;
    let unmapped_chunk = 0x2_0999_0000u64;
    mem.map(chunk_tbl, 0x1000, PAGE_READWRITE, MEM_PRIVATE);
    mem.write_u64(chunk_tbl, unmapped_chunk);

    let go = GObjects {
        gobjects_rva: 0,
        chunk_table: chunk_tbl,
        num_elements: 120,
        num_chunks: 1,
    };
    assert!(matches!(
        go.read_all_items(&mem),
        Err(ReaderError::MemoryReadFailed { addr, .. }) if addr == unmapped_chunk
    ));
}

#[test]
fn request_rescan_propagates_world_unloaded_and_direct_gs_switch() {
    let mem = MockMemory::new(1, 1, MOD_BASE, MOD_SIZE);
    build_synthetic_pe(&mem, 1, 1);

    let block0 = 0x2_0000_0000u64;
    let pool_struct = MOD_BASE + DATA_RVA as u64 + 0x100;
    mem.map(block0, FNAME_BLOCK_SIZE, PAGE_READWRITE, MEM_PRIVATE);
    let mut fb = FNameBuilder::new(&mem, block0);
    mem.write_u32(pool_struct, 0);
    mem.write_u32(pool_struct + 4, 0x200);
    mem.write_u64(pool_struct + 8, block0);

    let chunk_tbl = 0x2_0100_0000u64;
    let chunk0 = 0x2_0200_0000u64;
    let heap = 0x2_0300_0000u64;
    mem.map(chunk_tbl, 0x1000, PAGE_READWRITE, MEM_PRIVATE);
    mem.map(chunk0, 0x4000, PAGE_READWRITE, MEM_PRIVATE);
    mem.map(heap, 0x10000, PAGE_READWRITE, MEM_PRIVATE);

    let pkg = heap + 0x100;
    let cls_gs = heap + 0x200;
    let cls_plane = heap + 0x210;
    let gs1 = heap + 0x1000;
    let gs2 = heap + 0x1800;
    let plane_addr = heap + 0x2000;
    let nm_gs = fb.intern(&mem, "TJGameState_0");
    let nm_plane = fb.intern(&mem, "TJPlane_0");

    for (gs_a, idx) in [(gs1, 0u32), (gs2, 1u32)] {
        write_uobject(&mem, gs_a, 0, idx, cls_gs, nm_gs, pkg);
        mem.write_u8(gs_a + 0x311, FlightPhase::Cruise as u8);
        mem.write_f32(gs_a + 0x314, 100.0);
        mem.write_i32(gs_a + 0x318, 500);
        mem.write_i32(gs_a + 0x328, 3);
        mem.write_f32(gs_a + 0x358 + 0x04, 45.0);
        mem.write_i32(gs_a + 0x3E0, 6);
        mem.write_u64(gs_a + 0x400, plane_addr);
    }
    write_uobject(&mem, plane_addr, 0, 2, cls_plane, nm_plane, pkg);
    mem.write_f32(plane_addr + 0x2CC + 0x08, 1500.0);
    mem.write_f32(plane_addr + 0x2CC + 0x20, 110.0);
    mem.write_f32(plane_addr + 0x2CC + 0x30, 100.0);
    mem.write_f32(plane_addr + 0x2CC + 0x50, 45_000.0);
    mem.write_u8(plane_addr + 0x2CC + 0x54, WeatherKind::Clear as u8);
    mem.write_f32(plane_addr + 0x2CC + 0x60, -100.0);
    mem.write_u8(plane_addr + 0x2CC + 0x64, 0x01);

    mem.write_u64(chunk0 + FUOBJECT_ITEM_OBJECT_OFF as u64, gs1);
    mem.write_u64(chunk0 + (2 * FUOBJECT_ITEM_SIZE + FUOBJECT_ITEM_OBJECT_OFF) as u64, plane_addr);
    mem.write_u64(chunk_tbl, chunk0);
    let gobj_addr = MOD_BASE + DATA_RVA as u64 + 0x400;
    mem.write_u64(gobj_addr, chunk_tbl);
    mem.write_i32(gobj_addr + 8, 120);
    mem.write_i32(gobj_addr + 12, 200);
    mem.write_i32(gobj_addr + 16, 1);
    mem.write_i32(gobj_addr + 20, 16);

    let pe = PeInfo::parse_from_memory(&mem).unwrap();
    let fname = FNamePool::discover(&mem, &pe, None).unwrap();
    let go = GObjects::discover(&mem, &pe, None).unwrap();
    let expected = ExpectedClassPtrs {
        tj_game_state: cls_gs,
        tj_plane: cls_plane,
        tj_player_controller: heap + 0x220,
        tj_crew: heap + 0x230,
        tj_station: heap + 0x240,
        tj_hazard: heap + 0x250,
        tj_passenger: heap + 0x260,
        tj_item: heap + 0x270,
        tj_player_state: None,
        u_local_player: None,
        tj_local_player: None,
    };

    let mut sampler = LayeredSampler::new(
        mem.clone(),
        pe,
        fname,
        go,
        expected,
        default_cl58210709_offsets(),
        1,
    );

    // Tick 0 enters gs1.
    assert!(matches!(sampler.step(0), SampleStep::Event(SourceEvent::Snapshot(_))));
    let epoch_gs1 = sampler.world_epoch;

    // Simulate phase change + direct GameState replacement (gs1 -> gs2) before tick 10.
    mem.write_u8(gs1 + 0x311, FlightPhase::Approach as u8);
    mem.write_u64(chunk0 + FUOBJECT_ITEM_OBJECT_OFF as u64, 0);
    mem.write_u64(chunk0 + (FUOBJECT_ITEM_SIZE + FUOBJECT_ITEM_OBJECT_OFF) as u64, gs2);
    assert!(matches!(sampler.step(300), SampleStep::Idle));
    assert_eq!(sampler.world_epoch, epoch_gs1 + 1);

    // Next tick reads gs2 cleanly (populating last_phase = Cruise).
    assert!(matches!(sampler.step(400), SampleStep::Event(SourceEvent::Snapshot(_))));

    // Simulate phase change + TJGameState vanishing before tick 10:
    // first miss preserves world state, urgent follow-up scan confirms WorldUnloaded.
    mem.write_u8(gs2 + 0x311, FlightPhase::Landed as u8);
    mem.write_u64(chunk0 + (FUOBJECT_ITEM_SIZE + FUOBJECT_ITEM_OBJECT_OFF) as u64, 0);
    assert!(
        !matches!(
            sampler.step(600),
            SampleStep::Event(SourceEvent::WorldUnloaded { .. })
        ),
        "single empty Tier-C scan must not emit premature WorldUnloaded"
    );
    let mut unloaded_epoch = None;
    for t in 7..27 {
        if let SampleStep::Event(SourceEvent::WorldUnloaded { world_epoch, .. }) =
            sampler.step(t * 100)
        {
            unloaded_epoch = Some(world_epoch);
            break;
        }
    }
    assert_eq!(
        unloaded_epoch,
        Some(epoch_gs1 + 2),
        "expected WorldUnloaded on confirming scan"
    );
}

#[test]
fn read_items_into_rejects_partial_chunk_failure_when_strict() {
    let mem = MockMemory::new(1, 1, MOD_BASE, MOD_SIZE);
    // Build a 2-chunk GUObjectArray where chunk 0 is mapped and chunk 1 points to unmapped memory.
    let tbl = 0x2_0000_0000u64;
    let c0 = 0x2_0001_0000u64;
    let c1_missing = 0x2_0099_0000u64;
    let chunk0_bytes = 65_536 * FUOBJECT_ITEM_SIZE;
    mem.map(tbl, 0x1000, PAGE_READWRITE, MEM_PRIVATE);
    mem.map(c0, chunk0_bytes, PAGE_READWRITE, MEM_PRIVATE);
    mem.write_u64(tbl, c0);
    mem.write_u64(tbl + 8, c1_missing);

    let gobj = GObjects {
        gobjects_rva: 0,
        chunk_table: tbl,
        num_elements: 65_537,
        num_chunks: 2,
    };
    let mut items = Vec::new();
    let mut chunk_buf = Vec::new();
    let err = gobj.read_items_into(&mem, false, &mut items, &mut chunk_buf);
    assert!(
        matches!(err, Err(ReaderError::MemoryReadFailed { addr, .. }) if addr == c1_missing),
        "strict chunk scan must return Err instead of partial world objects, got {err:?}"
    );
}

fn default_cl58210709_offsets() -> ResolvedOffsets {
    let b = |off: usize, mask: u8| BoolFieldOffset {
        byte_offset: off,
        byte_mask: mask,
    };
    ResolvedOffsets {
        game_state: GameStateOffsets {
            phase: 0x311,
            phase_start: 0x314,
            money: 0x318,
            quota: Some(0x320),
            quota_earned: Some(0x324),
            flights_left: 0x328,
            active_contract: 0x358,
            active_contract_size: 0x48,
            seats_taken: 0x3E0,
            b_gate_open: Some(b(0x3E4, 0xFF)),
            plane: 0x400,
            max_read_end: 0x408,
        },
        contract: ContractOffsets {
            biome: 0x00,
            distance_km: 0x04,
            danger: 0x08,
            pay_mul: Some(0x0C),
            seed: 0x10,
            ridge_x: Some(0x14),
            ridge_alt: Some(0x18),
            b_tame: Some(b(0x1C, 0xFF)),
            b_night: Some(b(0x1D, 0xFF)),
            hour: Some(0x1E),
            sky: Some(0x1F),
            cells: Some(0x28),
            way: Some(0x38),
            struct_size: 0x48,
        },
        weather_cell: None,
        way_layout: WayLayout::Unknown {
            diagnostic: "test".into(),
        },
        plane: PlaneOffsets {
            flight: 0x2CC,
            window_broken: 0x334,
            window_patched: 0x336,
            birds: Some(0x338),
            threat_kind: 0x350,
            threat_pos: 0x358,
            threat_vel: 0x370,
            threat_born: 0x388,
            threat_start: 0x38C,
            threat_yaw: 0x390,
            max_read_end: 0x394,
        },
        flight: FlightOffsets {
            struct_size: 0x68,
            x: 0x00,
            y: 0x04,
            alt: 0x08,
            heading: 0x0C,
            ap_heading: 0x10,
            ap_altitude: 0x14,
            pitch: 0x18,
            roll: 0x1C,
            speed: 0x20,
            vs: 0x24,
            throttle: 0x28,
            fuel: 0x2C,
            hull: 0x30,
            turb: 0x34,
            g_load: Some(0x38),
            g_feel: Some(0x3C),
            ice_l: 0x40,
            ice_r: 0x44,
            yoke_x: Some(0x48),
            yoke_y: Some(0x4C),
            dest_x: 0x50,
            weather: 0x54,
            weather_power: 0x58,
            off_route: 0x5C,
            ap_trip_at: 0x60,
            b_airborne: b(0x64, 0x01),
            b_gear: b(0x64, 0x02),
            b_flaps: b(0x64, 0x04),
            b_ap: b(0x64, 0x08),
            b_belt: b(0x64, 0x10),
            b_power: b(0x64, 0x20),
            b_eng0: b(0x64, 0x40),
            b_eng1: b(0x64, 0x80),
            b_stall: b(0x65, 0x01),
            b_crashed: b(0x65, 0x02),
            b_landed: b(0x65, 0x04),
            b_smooth: b(0x65, 0x08),
            b_door_open: b(0x65, 0x10),
            b_ditched: b(0x65, 0x20),
            b_boost: b(0x65, 0x40),
            b_gpws: b(0x65, 0x80),
        },
        player_controller: PlayerControllerOffsets {
            pawn: 0x2E8,
            acknowledged_pawn: Some(0x350),
            player_state: Some(0x2B0),
            player: Some(0x300),
            net_connection: Some(0x308),
        },
        crew: CrewOffsets {
            seat: 0xE18,
            held: Some(0xE10),
            payload_start: 0xE10,
            payload_end: 0xE20,
        },
        station: StationOffsets {
            kind: 0x300,
            index: 0x304,
            state: 0x308,
            timer: 0x30C,
            progress: 0x310,
            occupant: 0x318,
            max_read_end: 0x320,
        },
        hazard: HazardOffsets {
            kind: 0x2A8,
            level: 0x2AC,
            slot: 0x2B0,
            progress: 0x2B4,
            max_read_end: 0x2B8,
        },
        passenger: PassengerOffsets {
            p_state: 0x940,
            seat_index: 0x990,
            satisfaction: Some(0x994),
            belt_close: b(0x9F8, 0xFF),
            need: Some(0xA71),
            b_asleep: Some(b(0xA8C, 0xFF)),
            payload_start: 0x940,
            payload_end: 0xA90,
        },
        item: ItemOffsets {
            kind: 0x2C8,
            charge: 0x2E0,
            b_active: b(0x2E4, 0xFF),
            holder: 0x2E8,
            max_read_end: 0x2F0,
        },
    }
}
