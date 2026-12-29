//! UE 5.8 `FNamePool` 3-tier discovery and bounds-checked name resolution.
//!
//! Key safety guarantees:
//! - Tier 0: build-fingerprint / PID cached RVA (`< 1 ms`)
//! - Tier 1: direct structural scan of PE64 `.data`/`.bss` RW sections (`< 30 ms`)
//! - Tier 2: chunked `MEM_PRIVATE` `memchr::memmem` scan with 32-byte overlap (`< 500 ms`),
//!   using `hits[0]` directly as `block0` (never assuming `block0 == region.base`).
//! - Never caches `0` block pointers (prevents permanently hiding newly allocated blocks).
//! - Never caches failed or garbage FNames; enforces strict `0x20000` (128 KB) block bounds.

use std::collections::{HashMap, HashSet};

use memchr::memmem;

use crate::error::ReaderError;
use crate::memory::{is_canonical_ptr, MemoryAccess, ReadableMap};
use crate::pe::PeInfo;

pub const FNAME_BLOCK_SIZE: usize = 0x20000; // 128 KB
pub const FNAME_MAX_LEN: usize = 256;
pub const FNAME_MAX_BLOCKS: u32 = 8192;

/// Anchored byte signature at offset 0 of `FNamePool::Blocks[0]`:
/// - `FNameEntryHeader` for `"None"` (len=4, ANSI): `0x011e` -> `[0x1e, 0x01]`
/// - Followed immediately by `"ByteProperty"` (len=12, ANSI): `0x0310` -> `[0x10, 0x03]`
pub const FNAME_BLOCK0_PATTERN: &[u8] = b"\x1e\x01None\x10\x03ByteProperty";

const SCAN_CHUNK_SIZE: usize = 4 * 1024 * 1024; // 4 MB
const SCAN_OVERLAP: usize = 32;

/// Runtime handle to UE 5.8's global `FNamePool`.
#[derive(Debug)]
pub struct FNamePool {
    /// Address of `FNamePool::Blocks[0]` pointer array in the target module.
    pub blocks_addr: u64,
    /// RVA of `Blocks` relative to `module_base`.
    pub blocks_rva: u64,
    /// Last observed `CurrentBlock` (stored at `blocks_addr - 8`).
    pub cur_block: u32,
    /// Last observed `CurrentByteCursor` (stored at `blocks_addr - 4`).
    pub cur_cursor: u32,
    /// Non-zero block base pointer cache (NEVER stores `0`).
    block_cache: HashMap<u32, u64>,
    /// Validated FNameEntryId -> decoded string cache (NEVER stores errors/garbage).
    name_cache: HashMap<u32, String>,
}

impl FNamePool {
    /// Discovers `FNamePool` using the 3-tier pipeline:
    /// Tier 0 (`cached_rva`) -> Tier 1 (PE RW sections) -> Tier 2 (chunked `MEM_PRIVATE` `memmem`).
    pub fn discover(
        mem: &dyn MemoryAccess,
        pe: &PeInfo,
        cached_rva: Option<u64>,
    ) -> Result<Self, ReaderError> {
        let base = pe.module_base;

        // Tier 0: Cached RVA probe.
        if let Some(rva) = cached_rva {
            if rva < pe.module_size as u64 {
                let blocks_addr = base + rva;
                if let Some((cur_block, cur_cursor, block0)) = verify_pool_at(mem, blocks_addr) {
                    tracing::debug!(
                        rva = format_args!("0x{rva:x}"),
                        cur_block,
                        cur_cursor,
                        "FNamePool verified via Tier 0 cache"
                    );
                    return Ok(Self::new(blocks_addr, rva, cur_block, cur_cursor, block0));
                }
            }
        }

        let regions = mem.query_regions();
        let readable = ReadableMap::from_regions(&regions);

        // Tier 1: Structural scan across prioritized RW PE sections (.data, .bss, ...).
        if let Some(pool) = scan_rw_sections_tier1(mem, pe, &readable) {
            tracing::info!(
                rva = format_args!("0x{:x}", pool.blocks_rva),
                cur_block = pool.cur_block,
                cur_cursor = pool.cur_cursor,
                "FNamePool discovered via Tier 1 PE RW scan"
            );
            return Ok(pool);
        }

        // Tier 2: Chunked MEM_PRIVATE memmem fallback scan (4 MB reused buffer, 32 B overlap).
        // Continues checking later hits if an earlier signature copy has no matching Blocks[]
        // entry in PE RW sections.
        let finder = memmem::Finder::new(FNAME_BLOCK0_PATTERN);
        let mut buf = vec![0u8; SCAN_CHUNK_SIZE];
        let mut seen_hits: HashSet<u64> = HashSet::new();
        let mut rw_cache: Option<Vec<(u64, Vec<u8>)>> = None;
        let mut first_unmatched_hit: Option<u64> = None;
        let mut hit_count = 0usize;

        for r in regions.iter().filter(|r| r.is_readable() && r.is_private()) {
            if r.size < FNAME_BLOCK_SIZE as u64 {
                continue;
            }
            let mut offset = 0u64;
            while offset < r.size {
                let rem = r.size - offset;
                let chunk_len = (rem as usize).min(SCAN_CHUNK_SIZE);
                if mem.read_bytes(r.base + offset, &mut buf[..chunk_len]) {
                    for pos in finder.find_iter(&buf[..chunk_len]) {
                        // Crucial: NAME_None has offset 0, so Blocks[0] is the hit itself.
                        let block0 = r.base + offset + pos as u64;
                        if !seen_hits.insert(block0) {
                            continue;
                        }
                        hit_count += 1;
                        if first_unmatched_hit.is_none() {
                            first_unmatched_hit = Some(block0);
                        }
                        let rw_data = rw_cache.get_or_insert_with(|| {
                            pe.rw_sections
                                .iter()
                                .filter_map(|sec| {
                                    read_section_bytes(mem, sec.start, sec.size())
                                        .map(|d| (sec.start, d))
                                })
                                .collect()
                        });
                        let needle = block0.to_le_bytes();
                        let ptr_finder = memmem::Finder::new(&needle);
                        for (sec_start, sec_bytes) in rw_data.iter() {
                            let mut search_from = 0usize;
                            while let Some(rel) = ptr_finder.find(&sec_bytes[search_from..]) {
                                let ptr_pos = search_from + rel;
                                search_from = ptr_pos + 1;
                                if (ptr_pos & 7) != 0 {
                                    continue;
                                }
                                let blocks_addr = *sec_start + ptr_pos as u64;
                                if let Some((cur_block, cur_cursor, verified_b0)) =
                                    verify_pool_at(mem, blocks_addr)
                                {
                                    let rva = blocks_addr - base;
                                    tracing::info!(
                                        rva = format_args!("0x{rva:x}"),
                                        cur_block,
                                        cur_cursor,
                                        hit_count,
                                        "FNamePool discovered via Tier 2 MEM_PRIVATE scan"
                                    );
                                    return Ok(Self::new(
                                        blocks_addr,
                                        rva,
                                        cur_block,
                                        cur_cursor,
                                        verified_b0,
                                    ));
                                }
                            }
                        }
                    }
                }
                if chunk_len < SCAN_CHUNK_SIZE || rem <= SCAN_CHUNK_SIZE as u64 {
                    break;
                }
                offset += (SCAN_CHUNK_SIZE - SCAN_OVERLAP) as u64;
            }
        }

        match first_unmatched_hit {
            None => Err(ReaderError::FNamePoolNotFound(
                "block0 signature not found in MEM_PRIVATE".into(),
            )),
            Some(first) => Err(ReaderError::FNamePoolNotFound(format!(
                "checked {hit_count} block0 signature hit(s) (first at 0x{first:x}) but none matched a Blocks[] array in RW PE sections"
            ))),
        }
    }

    fn new(blocks_addr: u64, blocks_rva: u64, cur_block: u32, cur_cursor: u32, block0: u64) -> Self {
        let mut block_cache = HashMap::new();
        if block0 != 0 {
            block_cache.insert(0, block0);
        }
        Self {
            blocks_addr,
            blocks_rva,
            cur_block,
            cur_cursor,
            block_cache,
            name_cache: HashMap::new(),
        }
    }

    /// Returns the base address of `block_idx`, caching ONLY non-zero canonical pointers.
    pub fn block_addr(&mut self, mem: &dyn MemoryAccess, block_idx: u32) -> Option<u64> {
        if block_idx >= FNAME_MAX_BLOCKS {
            return None;
        }
        if let Some(&cached) = self.block_cache.get(&block_idx) {
            return Some(cached);
        }
        let ptr_addr = self.blocks_addr.checked_add((block_idx as u64) * 8)?;
        let addr = mem.read_u64(ptr_addr)?;
        // Crucial fix: NEVER cache 0 for unallocated blocks!
        if addr == 0 || !is_canonical_ptr(addr) {
            return None;
        }
        self.block_cache.insert(block_idx, addr);
        Some(addr)
    }

    /// Reads and validates an `FNameEntryId` without caching failures or garbage strings.
    pub fn read_entry(&mut self, mem: &dyn MemoryAccess, entry_id: u32) -> Option<String> {
        if let Some(cached) = self.name_cache.get(&entry_id) {
            return Some(cached.clone());
        }
        let blk = entry_id >> 16;
        let off = ((entry_id & 0xFFFF) as usize) << 1;
        if off + 2 > FNAME_BLOCK_SIZE {
            return None;
        }
        let block_base = self.block_addr(mem, blk)?;
        let h = mem.read_u16(block_base + off as u64)?;
        let is_wide = (h & 1) != 0;
        let len = (h >> 6) as usize;
        if len == 0 || len > FNAME_MAX_LEN {
            return None;
        }
        let nbytes = len.checked_mul(if is_wide { 2 } else { 1 })?;
        // Strict 128 KB block boundary check (prevents cross-block garbage reads).
        if off + 2 + nbytes > FNAME_BLOCK_SIZE {
            return None;
        }
        let raw = mem.read_vec(block_base + off as u64 + 2, nbytes)?;
        let decoded = if is_wide {
            decode_wide_strict(&raw)?
        } else {
            decode_ansi_strict(&raw)?
        };
        self.name_cache.insert(entry_id, decoded.clone());
        Some(decoded)
    }

    /// Resolves a full `FName { ComparisonIndex, Number }`.
    /// Appends `_{Number - 1}` when `number > 0`.
    pub fn resolve(&mut self, mem: &dyn MemoryAccess, entry_id: u32, number: u32) -> Option<String> {
        let base = self.read_entry(mem, entry_id)?;
        if number > 0 {
            Some(format!("{base}_{}", number - 1))
        } else {
            Some(base)
        }
    }

    /// Resolves an `FName` read directly as `(u32, u32)` from an 8-byte slice.
    #[inline]
    pub fn resolve_bytes(&mut self, mem: &dyn MemoryAccess, raw8: &[u8]) -> Option<String> {
        if raw8.len() < 8 {
            return None;
        }
        let idx = u32::from_le_bytes([raw8[0], raw8[1], raw8[2], raw8[3]]);
        let num = u32::from_le_bytes([raw8[4], raw8[5], raw8[6], raw8[7]]);
        self.resolve(mem, idx, num)
    }
}

/// Checks whether a class name returned by `GUObjectArray` / reflection looks valid
/// (used by the Startup Health Gate).
pub fn is_valid_class_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 64 || name == "?" || name.starts_with("<bad:") {
        return false;
    }
    name.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'/')
}

fn verify_pool_at(mem: &dyn MemoryAccess, blocks_addr: u64) -> Option<(u32, u32, u64)> {
    if blocks_addr < 8 {
        return None;
    }
    let mut hdr = [0u8; 16];
    if !mem.read_bytes(blocks_addr - 8, &mut hdr) {
        return None;
    }
    let cur_block = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
    let cur_cursor = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
    let block0 = u64::from_le_bytes(hdr[8..16].try_into().ok()?);

    if cur_block >= FNAME_MAX_BLOCKS
        || cur_cursor == 0
        || cur_cursor as usize > FNAME_BLOCK_SIZE
        || !is_canonical_ptr(block0)
    {
        return None;
    }
    let mut pat = [0u8; FNAME_BLOCK0_PATTERN.len()];
    if !mem.read_bytes(block0, &mut pat) {
        return None;
    }
    if pat != FNAME_BLOCK0_PATTERN {
        return None;
    }
    Some((cur_block, cur_cursor, block0))
}

fn scan_rw_sections_tier1(
    mem: &dyn MemoryAccess,
    pe: &PeInfo,
    readable: &ReadableMap,
) -> Option<FNamePool> {
    for sec in &pe.rw_sections {
        let Some(data) = read_section_bytes(mem, sec.start, sec.size()) else {
            continue;
        };
        if data.len() < 16 {
            continue;
        }
        // Scan 8-byte aligned candidate slots where `pos` is `Blocks[0]` and `pos - 8` is header.
        let mut pos = 8usize;
        while pos + 8 <= data.len() {
            let block0 = u64::from_le_bytes([
                data[pos],
                data[pos + 1],
                data[pos + 2],
                data[pos + 3],
                data[pos + 4],
                data[pos + 5],
                data[pos + 6],
                data[pos + 7],
            ]);
            if is_canonical_ptr(block0) && readable.is_readable(block0, FNAME_BLOCK0_PATTERN.len())
            {
                let cur_block = u32::from_le_bytes([
                    data[pos - 8],
                    data[pos - 7],
                    data[pos - 6],
                    data[pos - 5],
                ]);
                let cur_cursor = u32::from_le_bytes([
                    data[pos - 4],
                    data[pos - 3],
                    data[pos - 2],
                    data[pos - 1],
                ]);
                if cur_block < FNAME_MAX_BLOCKS
                    && cur_cursor > 0
                    && cur_cursor as usize <= FNAME_BLOCK_SIZE
                {
                    let b1_ok = if cur_block >= 1 && pos + 16 <= data.len() {
                        let b1 = u64::from_le_bytes([
                            data[pos + 8],
                            data[pos + 9],
                            data[pos + 10],
                            data[pos + 11],
                            data[pos + 12],
                            data[pos + 13],
                            data[pos + 14],
                            data[pos + 15],
                        ]);
                        is_canonical_ptr(b1) && b1 != block0
                    } else {
                        true
                    };
                    if b1_ok {
                        let mut pat = [0u8; FNAME_BLOCK0_PATTERN.len()];
                        if mem.read_bytes(block0, &mut pat) && pat == FNAME_BLOCK0_PATTERN {
                            let blocks_addr = sec.start + pos as u64;
                            let rva = blocks_addr - pe.module_base;
                            return Some(FNamePool::new(
                                blocks_addr,
                                rva,
                                cur_block,
                                cur_cursor,
                                block0,
                            ));
                        }
                    }
                }
            }
            pos += 8;
        }
    }
    None
}

pub(crate) fn read_section_bytes(mem: &dyn MemoryAccess, start: u64, size: usize) -> Option<Vec<u8>> {
    // Cap absurd section sizes to prevent runaway allocation on malformed headers.
    let clamped = size.min(64 * 1024 * 1024);
    let mut out = vec![0u8; clamped];
    if mem.read_bytes(start, &mut out) {
        return Some(out);
    }
    // Partial fallback: read page-by-page skipping unreadable tail pages (and bail quickly on
    // unreadable leading pages so malformed sections never issue thousands of failed RPM calls).
    let mut good_end = 0usize;
    let mut leading_misses = 0u32;
    let mut off = 0usize;
    while off < clamped {
        let len = (clamped - off).min(0x1000);
        if mem.read_bytes(start + off as u64, &mut out[off..off + len]) {
            good_end = off + len;
        } else if good_end > 0 {
            break;
        } else {
            leading_misses += 1;
            if leading_misses >= 8 {
                break;
            }
        }
        off += len;
    }
    if good_end >= 16 {
        out.truncate(good_end);
        Some(out)
    } else {
        None
    }
}

fn decode_ansi_strict(raw: &[u8]) -> Option<String> {
    if raw.iter().any(|&b| b == 0 || b < 0x20 || b == 0x7F) {
        return None;
    }
    // UE ANSI FNames are almost universally printable ASCII / Latin-1.
    Some(raw.iter().map(|&b| b as char).collect())
}

fn decode_wide_strict(raw: &[u8]) -> Option<String> {
    if raw.len() % 2 != 0 {
        return None;
    }
    let units: Vec<u16> = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    if units.iter().any(|&u| u == 0 || u < 0x20 || u == 0x7F) {
        return None;
    }
    let s = String::from_utf16(&units).ok()?;
    if s.contains('\u{FFFD}') {
        return None;
    }
    Some(s)
}
