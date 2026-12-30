//! UE 5.8 `Unpacked57` `GUObjectArray` discovery, refresh, health gate, and
//! page-coalesced `ExpectedClassPtrs`-filtered scanning.

use std::collections::HashMap;

use crate::error::ReaderError;
use crate::fname::{is_valid_class_name, FNamePool};
use crate::memory::{is_canonical_ptr, MemoryAccess, ReadableMap};
use crate::offsets::ExpectedClassPtrs;
use crate::pe::PeInfo;

/// UE 5.8 `Unpacked57` `FUObjectItem` layout (`0x18` bytes):
/// - `+0x00`: `i64 FlagsAndRefCount`
/// - `+0x08`: `u64 Object` (`UObject*`)
/// - `+0x10`: `i32 SerialNumber`
/// - `+0x14`: `i32 ClusterRootIndex`
pub const FUOBJECT_ITEM_SIZE: usize = 0x18;
pub const FUOBJECT_ITEM_OBJECT_OFF: usize = 0x08;
pub const ITEMS_PER_CHUNK: usize = 0x10000;
pub const UOBJECT_HEADER_SIZE: usize = 0x28;

pub const MAX_CHUNKS: usize = 4096;
pub const MAX_ELEMENTS: i32 = 50_000_000;
pub const MIN_BOOT_ELEMENTS: i32 = 15_000;
pub const MAX_BOOT_ELEMENTS: i32 = 500_000;
pub const MIN_VALID_CLASS_RATE: f64 = 0.98;

/// Header-read coalescing granularity: try one RPM per 64 KB block, fall back to 4 KB pages,
/// then to individual `0x28`-byte reads.
const HEADER_BLOCK_SIZE: usize = 0x10000;
const HEADER_PAGE_SIZE: usize = 0x1000;

pub const RF_CLASS_DEFAULT_OBJECT: u32 = 0x0000_0010;
pub const RF_ARCHETYPE_OBJECT: u32 = 0x0000_0020;
pub const RF_BEGIN_DESTROYED: u32 = 0x0000_8000;
pub const RF_FINISH_DESTROYED: u32 = 0x0001_0000;
pub const FORBIDDEN_OBJ_FLAGS: u32 =
    RF_CLASS_DEFAULT_OBJECT | RF_ARCHETYPE_OBJECT | RF_BEGIN_DESTROYED | RF_FINISH_DESTROYED;

/// Minimal parsed `UObject` header (`0x28` bytes).
#[derive(Debug, Clone, Copy)]
pub struct RawObjHeader {
    pub addr: u64,
    pub index: u32,
    pub vtable: u64,
    pub flags: u32,
    pub internal_index: u32,
    pub class_private: u64,
    pub name_idx: u32,
    pub name_num: u32,
    pub outer: u64,
}

impl RawObjHeader {
    #[inline]
    pub fn from_bytes(addr: u64, index: u32, b: &[u8]) -> Option<Self> {
        if b.len() < UOBJECT_HEADER_SIZE {
            return None;
        }
        Some(Self {
            addr,
            index,
            vtable: u64::from_le_bytes(b[0x00..0x08].try_into().ok()?),
            flags: u32::from_le_bytes(b[0x08..0x0C].try_into().ok()?),
            internal_index: u32::from_le_bytes(b[0x0C..0x10].try_into().ok()?),
            class_private: u64::from_le_bytes(b[0x10..0x18].try_into().ok()?),
            name_idx: u32::from_le_bytes(b[0x18..0x1C].try_into().ok()?),
            name_num: u32::from_le_bytes(b[0x1C..0x20].try_into().ok()?),
            outer: u64::from_le_bytes(b[0x20..0x28].try_into().ok()?),
        })
    }
}

/// Live entity sets filtered by [`ExpectedClassPtrs`] during a 1 Hz Tier-C rescan.
#[derive(Debug, Default)]
pub struct FilteredWorldObjects {
    pub game_states: Vec<(u64, u32)>,
    pub planes: Vec<(u64, u32)>,
    pub player_controllers: Vec<(u64, u32)>,
    pub crews: Vec<(u64, u32)>,
    pub stations: Vec<(u64, u32)>,
    pub hazards: Vec<(u64, u32)>,
    pub passengers: Vec<(u64, u32)>,
    pub items: Vec<(u64, u32)>,
}

/// Outcome of the 15s cold-boot health gate.
#[derive(Debug, Clone)]
pub struct HealthGateReport {
    pub num_elements: i32,
    pub sampled_objects: usize,
    pub valid_class_names: usize,
    pub valid_rate: f64,
    pub has_core_classes: bool,
    pub passed: bool,
}

/// Return tuple produced by [`GObjects::evaluate_health_gate`].
pub type HealthGateResult = (HealthGateReport, Vec<RawObjHeader>, HashMap<u64, String>);

/// Runtime handle to UE 5.8's `GUObjectArray` (`FUObjectArray`).
#[derive(Debug, Clone)]
pub struct GObjects {
    pub gobjects_rva: u64,
    pub chunk_table: u64,
    pub num_elements: u32,
    pub num_chunks: usize,
}

impl GObjects {
    /// Discovers `GUObjectArray` via optional cached RVA (Tier 0) or PE RW structural scan (Tier 1).
    pub fn discover(
        mem: &dyn MemoryAccess,
        pe: &PeInfo,
        cached_rva: Option<u64>,
    ) -> Result<Self, ReaderError> {
        let regions = mem.query_regions();
        let readable = ReadableMap::from_regions(&regions);

        // Tier 0: Cached RVA probe.
        if let Some(rva) = cached_rva {
            if rva < pe.module_size as u64 {
                let mut hdr = [0u8; 0x20];
                if mem.read_bytes(pe.module_base + rva, &mut hdr) {
                    if let Some(go) = validate_gobjects_candidate(mem, pe, &readable, rva, &hdr) {
                        tracing::debug!(
                            rva = format_args!("0x{rva:x}"),
                            num = go.num_elements,
                            chunks = go.num_chunks,
                            "GUObjectArray verified via Tier 0 cache"
                        );
                        return Ok(go);
                    }
                }
            }
        }

        // Tier 1: Scan prioritized RW PE sections (.data, .bss, ...).
        for sec in &pe.rw_sections {
            let size = sec.size().min(64 * 1024 * 1024);
            if size < 0x20 {
                continue;
            }
            let Some(data) = crate::fname::read_section_bytes(mem, sec.start, size) else {
                continue;
            };
            let mut off = 0usize;
            while off + 0x20 <= data.len() {
                let rva = (sec.start + off as u64) - pe.module_base;
                if let Some(go) =
                    validate_gobjects_candidate(mem, pe, &readable, rva, &data[off..off + 0x20])
                {
                    tracing::info!(
                        rva = format_args!("0x{rva:x}"),
                        num = go.num_elements,
                        chunks = go.num_chunks,
                        "GUObjectArray discovered via Tier 1 PE RW scan"
                    );
                    return Ok(go);
                }
                off += 8;
            }
        }

        Err(ReaderError::GObjectsNotFound(
            "no valid Unpacked57 FUObjectArray found in RW PE sections".into(),
        ))
    }

    /// Re-reads `chunk_table`, `NumElements`, and `NumChunks` from `GUObjectArray`.
    pub fn refresh_header(&mut self, mem: &dyn MemoryAccess, module_base: u64) -> bool {
        let mut hdr = [0u8; 0x20];
        if !mem.read_bytes(module_base + self.gobjects_rva, &mut hdr) {
            return false;
        }
        let table = u64::from_le_bytes(hdr[0..8].try_into().unwrap());
        let num = i32::from_le_bytes(hdr[8..12].try_into().unwrap());
        let max = i32::from_le_bytes(hdr[12..16].try_into().unwrap());
        let nch = i32::from_le_bytes(hdr[16..20].try_into().unwrap());
        let mch = i32::from_le_bytes(hdr[20..24].try_into().unwrap());

        if !is_canonical_ptr(table)
            || !(100..=MAX_ELEMENTS).contains(&num)
            || num > max
            || !(1..=MAX_CHUNKS as i32).contains(&nch)
            || nch > mch
            || mch > 65536
            || (nch as i64) * (ITEMS_PER_CHUNK as i64) < num as i64
        {
            return false;
        }
        self.chunk_table = table;
        self.num_elements = num as u32;
        self.num_chunks = nch as usize;
        true
    }

    /// Reads all non-null `(index, obj_addr)` pairs from `GUObjectArray`.
    pub fn read_all_items(&self, mem: &dyn MemoryAccess) -> Result<Vec<(u32, u64)>, ReaderError> {
        let mut items = Vec::new();
        let mut chunk_buf = Vec::new();
        self.read_items_into(mem, false, &mut items, &mut chunk_buf)?;
        Ok(items)
    }

    /// Fills `out` (cleared first; capacity and `chunk_buf` are reused across 1 Hz rescans) with
    /// every non-null `(index, obj_addr)` pair from `GUObjectArray`.
    pub fn read_items_into(
        &self,
        mem: &dyn MemoryAccess,
        allow_partial: bool,
        out: &mut Vec<(u32, u64)>,
        chunk_buf: &mut Vec<u8>,
    ) -> Result<(), ReaderError> {
        out.clear();
        let tbl_bytes = self.num_chunks * 8;
        let tbl = mem
            .read_vec(self.chunk_table, tbl_bytes)
            .ok_or(ReaderError::MemoryReadFailed {
                addr: self.chunk_table,
                len: tbl_bytes,
            })?;

        let mut chunks_read = 0usize;
        for ci in 0..self.num_chunks {
            let start_idx = ci * ITEMS_PER_CHUNK;
            if start_idx >= self.num_elements as usize {
                break;
            }
            let cbase = u64::from_le_bytes(tbl[ci * 8..ci * 8 + 8].try_into().unwrap());
            if !is_canonical_ptr(cbase) {
                if !allow_partial || ci == 0 {
                    return Err(ReaderError::MemoryReadFailed {
                        addr: cbase,
                        len: 8,
                    });
                }
                continue;
            }
            let items_in_chunk =
                (self.num_elements as usize - start_idx).min(ITEMS_PER_CHUNK);
            let read_len = items_in_chunk * FUOBJECT_ITEM_SIZE;
            if !mem.read_into(cbase, read_len, chunk_buf) {
                if !allow_partial || ci == 0 {
                    return Err(ReaderError::MemoryReadFailed {
                        addr: cbase,
                        len: read_len,
                    });
                }
                tracing::debug!(
                    chunk_index = ci,
                    addr = format_args!("0x{cbase:x}"),
                    len = read_len,
                    "skipping unreadable non-critical GUObjectArray chunk"
                );
                continue;
            }
            chunks_read += 1;
            for j in 0..items_in_chunk {
                let off = j * FUOBJECT_ITEM_SIZE + FUOBJECT_ITEM_OBJECT_OFF;
                let obj = u64::from_le_bytes(chunk_buf[off..off + 8].try_into().unwrap());
                if is_canonical_ptr(obj) {
                    out.push(((start_idx + j) as u32, obj));
                }
            }
        }
        if chunks_read == 0 {
            return Err(ReaderError::MemoryReadFailed {
                addr: self.chunk_table,
                len: tbl_bytes,
            });
        }
        Ok(())
    }

    /// Reads `UObject` headers using 64 KB block-coalesced RPM batches, falling back to 4 KB page
    /// batches (and finally individual `0x28`-byte reads) whenever a larger read fails — heap
    /// regions often have guard/unmapped holes, so a 64 KB span is not always fully readable.
    pub fn read_headers_coalesced(
        &self,
        mem: &dyn MemoryAccess,
        mut items: Vec<(u32, u64)>,
    ) -> Vec<RawObjHeader> {
        let mut out = Vec::with_capacity(items.len());
        let mut block_buf = Vec::new();
        self.read_headers_coalesced_into(mem, &mut items, &mut out, &mut block_buf);
        out
    }

    /// Allocation-reusing variant of [`Self::read_headers_coalesced`]: `items` is sorted in place,
    /// `out` is cleared and refilled, and `block_buf` is grown once to 64 KB and reused.
    pub fn read_headers_coalesced_into(
        &self,
        mem: &dyn MemoryAccess,
        items: &mut [(u32, u64)],
        out: &mut Vec<RawObjHeader>,
        block_buf: &mut Vec<u8>,
    ) {
        out.clear();
        items.sort_unstable_by_key(|&(_, addr)| addr);
        if block_buf.len() < HEADER_BLOCK_SIZE {
            block_buf.resize(HEADER_BLOCK_SIZE, 0);
        }

        let mut i = 0usize;
        while i < items.len() {
            let block_base = items[i].1 & !(HEADER_BLOCK_SIZE as u64 - 1);
            let mut j = i + 1;
            while j < items.len() && (items[j].1 & !(HEADER_BLOCK_SIZE as u64 - 1)) == block_base {
                j += 1;
            }
            let group = &items[i..j];

            if group.len() >= 2 && mem.read_into(block_base, HEADER_BLOCK_SIZE, block_buf) {
                parse_headers_from_span(mem, group, block_base, &block_buf[..HEADER_BLOCK_SIZE], out);
            } else {
                read_headers_page_fallback(mem, group, block_buf, out);
            }
            i = j;
        }
    }

    /// Evaluates the cold-boot Startup Health Gate:
    /// - `num_elements ∈ [15_000, 500_000]`
    /// - valid class-name rate `>= 98%` (counting `'?'`, `<bad:...>`, empty, etc. as invalid)
    /// - core `Class` and `ScriptStruct` objects present
    pub fn evaluate_health_gate(
        &self,
        mem: &dyn MemoryAccess,
        pe: &PeInfo,
        fname: &mut FNamePool,
    ) -> Result<HealthGateResult, ReaderError> {
        let count_ok =
            (MIN_BOOT_ELEMENTS..=MAX_BOOT_ELEMENTS).contains(&(self.num_elements as i32));
        if !count_ok {
            let report = HealthGateReport {
                num_elements: self.num_elements as i32,
                sampled_objects: 0,
                valid_class_names: 0,
                valid_rate: 0.0,
                has_core_classes: false,
                passed: false,
            };
            return Ok((report, Vec::new(), HashMap::new()));
        }

        let items = self.read_all_items(mem)?;
        let total_items = items.len();
        let headers = self.read_headers_coalesced(mem, items);

        let mut cls_names: HashMap<u64, String> = HashMap::new();
        let mut valid = 0usize;
        let mut has_class = false;
        let mut has_script_struct = false;
        let mut cls_hdr_buf = [0u8; UOBJECT_HEADER_SIZE];

        for h in &headers {
            if !pe.is_vtable_valid(h.vtable) {
                continue;
            }
            let cname = match cls_names.get(&h.class_private) {
                Some(s) => s.as_str(),
                None => {
                    let resolved = if is_canonical_ptr(h.class_private)
                        && mem.read_bytes(h.class_private, &mut cls_hdr_buf)
                    {
                        let nidx = u32::from_le_bytes(cls_hdr_buf[0x18..0x1C].try_into().unwrap());
                        let nnum = u32::from_le_bytes(cls_hdr_buf[0x1C..0x20].try_into().unwrap());
                        fname
                            .resolve(mem, nidx, nnum)
                            .unwrap_or_else(|| "?".to_string())
                    } else {
                        "?".to_string()
                    };
                    cls_names.insert(h.class_private, resolved);
                    cls_names.get(&h.class_private).unwrap().as_str()
                }
            };
            if is_valid_class_name(cname) {
                valid += 1;
                if cname == "Class" {
                    has_class = true;
                } else if cname == "ScriptStruct" {
                    has_script_struct = true;
                }
            }
        }

        let valid_rate = if total_items == 0 {
            0.0
        } else {
            valid as f64 / total_items as f64
        };
        let passed = valid_rate >= MIN_VALID_CLASS_RATE && has_class && has_script_struct;

        let report = HealthGateReport {
            num_elements: self.num_elements as i32,
            sampled_objects: total_items,
            valid_class_names: valid,
            valid_rate,
            has_core_classes: has_class && has_script_struct,
            passed,
        };
        Ok((report, headers, cls_names))
    }

    /// Fast Tier-C rescan filtered strictly by `ExpectedClassPtrs` (zero FName lookups
    /// for the 99%+ non-`TJ*` objects!). Only resolves `NamePrivate` on retained `TJ*` hits
    /// to reject `Default__*` CDOs.
    ///
    /// Convenience wrapper that allocates fresh scratch buffers; the 1 Hz sampler path calls
    /// [`Self::scan_filtered_reusing`] instead so those buffers survive across rescans.
    pub fn scan_filtered(
        &self,
        mem: &dyn MemoryAccess,
        pe: &PeInfo,
        fname: &mut FNamePool,
        expected: &ExpectedClassPtrs,
    ) -> Result<FilteredWorldObjects, ReaderError> {
        let mut items = Vec::new();
        let mut headers = Vec::new();
        let mut chunk_buf = Vec::new();
        let mut block_buf = Vec::new();
        let mut out = FilteredWorldObjects::default();
        self.scan_filtered_reusing(
            mem,
            pe,
            fname,
            expected,
            &mut items,
            &mut headers,
            &mut chunk_buf,
            &mut block_buf,
            &mut out,
        )?;
        Ok(out)
    }

    /// Allocation-reusing variant of [`Self::scan_filtered`]. `out` is cleared first; the caller
    /// owns all scratch buffers and can keep them for the next rescan.
    #[allow(clippy::too_many_arguments)]
    pub fn scan_filtered_reusing(
        &self,
        mem: &dyn MemoryAccess,
        pe: &PeInfo,
        fname: &mut FNamePool,
        expected: &ExpectedClassPtrs,
        items: &mut Vec<(u32, u64)>,
        headers: &mut Vec<RawObjHeader>,
        chunk_buf: &mut Vec<u8>,
        block_buf: &mut Vec<u8>,
        out: &mut FilteredWorldObjects,
    ) -> Result<(), ReaderError> {
        out.clear();
        // Never allow partial chunk scans to overwrite live entity tables or fake WorldUnloaded.
        self.read_items_into(mem, false, items, chunk_buf)?;
        self.read_headers_coalesced_into(mem, items.as_mut_slice(), headers, block_buf);

        // `drain(..)` keeps the headers Vec capacity for the next scan.
        for h in headers.drain(..) {
            if !expected.matches_any(h.class_private) {
                continue;
            }
            if !pe.is_vtable_valid(h.vtable)
                || (h.flags & FORBIDDEN_OBJ_FLAGS) != 0
                || h.internal_index != h.index
                || !is_canonical_ptr(h.outer)
            {
                continue;
            }
            // Belt-and-suspenders CDO rejection only on the tiny retained TJ* subset.
            if let Some(name) = fname.resolve(mem, h.name_idx, h.name_num) {
                if name.starts_with("Default__") {
                    continue;
                }
            }
            let pair = (h.addr, h.internal_index);
            if h.class_private == expected.tj_game_state {
                out.game_states.push(pair);
            } else if h.class_private == expected.tj_plane {
                out.planes.push(pair);
            } else if h.class_private == expected.tj_player_controller {
                out.player_controllers.push(pair);
            } else if h.class_private == expected.tj_crew {
                out.crews.push(pair);
            } else if h.class_private == expected.tj_station {
                out.stations.push(pair);
            } else if h.class_private == expected.tj_hazard {
                out.hazards.push(pair);
            } else if h.class_private == expected.tj_passenger {
                out.passengers.push(pair);
            } else if h.class_private == expected.tj_item {
                out.items.push(pair);
            }
        }
        Ok(())
    }
}

impl FilteredWorldObjects {
    /// Clears all entity sets while keeping their allocated capacity for the next rescan.
    pub fn clear(&mut self) {
        self.game_states.clear();
        self.planes.clear();
        self.player_controllers.clear();
        self.crews.clear();
        self.stations.clear();
        self.hazards.clear();
        self.passengers.clear();
        self.items.clear();
    }
}

/// Parses headers in `group` (all addresses inside the span `[span_base, span_base + span.len())`).
/// Entries whose header crosses the span end are re-read directly with a `0x28`-byte RPM.
fn parse_headers_from_span(
    mem: &dyn MemoryAccess,
    group: &[(u32, u64)],
    span_base: u64,
    span: &[u8],
    out: &mut Vec<RawObjHeader>,
) {
    for &(idx, addr) in group {
        let rel = addr.saturating_sub(span_base) as usize;
        if rel + UOBJECT_HEADER_SIZE <= span.len() {
            if let Some(h) =
                RawObjHeader::from_bytes(addr, idx, &span[rel..rel + UOBJECT_HEADER_SIZE])
            {
                out.push(h);
            }
        } else {
            read_one_header(mem, idx, addr, out);
        }
    }
}

fn read_one_header(
    mem: &dyn MemoryAccess,
    idx: u32,
    addr: u64,
    out: &mut Vec<RawObjHeader>,
) {
    let mut one = [0u8; UOBJECT_HEADER_SIZE];
    if mem.read_bytes(addr, &mut one) {
        if let Some(h) = RawObjHeader::from_bytes(addr, idx, &one) {
            out.push(h);
        }
    }
}

/// Fallback when a 64 KB block read fails (unmapped guard pages / region boundary inside the
/// block): retry in 4 KB page groups and finally as individual `0x28`-byte reads.
fn read_headers_page_fallback(
    mem: &dyn MemoryAccess,
    group: &[(u32, u64)],
    buf: &mut Vec<u8>,
    out: &mut Vec<RawObjHeader>,
) {
    let mut i = 0usize;
    while i < group.len() {
        let page_base = group[i].1 & !(HEADER_PAGE_SIZE as u64 - 1);
        let mut j = i + 1;
        while j < group.len() && (group[j].1 & !(HEADER_PAGE_SIZE as u64 - 1)) == page_base {
            j += 1;
        }
        let sub = &group[i..j];
        if sub.len() >= 2 && mem.read_into(page_base, HEADER_PAGE_SIZE, buf) {
            parse_headers_from_span(mem, sub, page_base, &buf[..HEADER_PAGE_SIZE], out);
        } else {
            for &(idx, addr) in sub {
                read_one_header(mem, idx, addr, out);
            }
        }
        i = j;
    }
}

fn validate_gobjects_candidate(
    mem: &dyn MemoryAccess,
    pe: &PeInfo,
    readable: &ReadableMap,
    rva: u64,
    hdr: &[u8],
) -> Option<GObjects> {
    if hdr.len() < 0x20 {
        return None;
    }
    let chunk_table = u64::from_le_bytes(hdr[0x00..0x08].try_into().ok()?);
    let num = i32::from_le_bytes(hdr[0x08..0x0C].try_into().ok()?);
    let max = i32::from_le_bytes(hdr[0x0C..0x10].try_into().ok()?);
    let nch = i32::from_le_bytes(hdr[0x10..0x14].try_into().ok()?);
    let mch = i32::from_le_bytes(hdr[0x14..0x18].try_into().ok()?);

    if !is_canonical_ptr(chunk_table)
        || !(100..=MAX_ELEMENTS).contains(&num)
        || num > max
        || !(1..=MAX_CHUNKS as i32).contains(&nch)
        || nch > mch
        || mch > 65536
        || (nch as i64) * (ITEMS_PER_CHUNK as i64) < num as i64
        || !readable.is_readable(chunk_table, (nch as usize) * 8)
    {
        return None;
    }

    let c0 = mem.read_u64(chunk_table)?;
    let sample_n = (num as usize).min(64);
    if !is_canonical_ptr(c0) || !readable.is_readable(c0, sample_n * FUOBJECT_ITEM_SIZE) {
        return None;
    }

    // Structural check: verify at least 4 non-null items in the first 64 (or all if fewer)
    // match UE 5.8 Unpacked57 layout (Object@+0x08, vtable in .rdata, InternalIndex == idx).
    let items_buf = mem.read_vec(c0, sample_n * FUOBJECT_ITEM_SIZE)?;
    let mut valid_count = 0usize;
    let mut non_null = 0usize;
    let mut obj_hdr = [0u8; UOBJECT_HEADER_SIZE];
    for idx in 0..sample_n {
        let off = idx * FUOBJECT_ITEM_SIZE + FUOBJECT_ITEM_OBJECT_OFF;
        let obj = u64::from_le_bytes(items_buf[off..off + 8].try_into().ok()?);
        if obj == 0 {
            continue;
        }
        non_null += 1;
        if !is_canonical_ptr(obj) || !readable.is_readable(obj, UOBJECT_HEADER_SIZE) {
            continue;
        }
        if !mem.read_bytes(obj, &mut obj_hdr) {
            continue;
        }
        let vt = u64::from_le_bytes(obj_hdr[0x00..0x08].try_into().ok()?);
        let iidx = u32::from_le_bytes(obj_hdr[0x0C..0x10].try_into().ok()?);
        let cls = u64::from_le_bytes(obj_hdr[0x10..0x18].try_into().ok()?);
        if pe.is_vtable_valid(vt) && iidx == idx as u32 && is_canonical_ptr(cls) {
            valid_count += 1;
            if valid_count >= 4 {
                return Some(GObjects {
                    gobjects_rva: rva,
                    chunk_table,
                    num_elements: num as u32,
                    num_chunks: nch as usize,
                });
            }
        }
    }

    if non_null > 0 && valid_count == non_null && valid_count >= 2 {
        Some(GObjects {
            gobjects_rva: rva,
            chunk_table,
            num_elements: num as u32,
            num_chunks: nch as usize,
        })
    } else {
        None
    }
}
