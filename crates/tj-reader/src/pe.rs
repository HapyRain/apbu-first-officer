//! Live in-memory PE64 header and section parser.
//!
//! Eliminates hardcoded `.data`/`.bss` RVAs and provides:
//! - `.rdata` bounds for Layer-1 `UObject` vtable validation;
//! - Prioritized readable+writable non-discardable section list for structural scans;
//! - Deterministic, ASLR-independent `build_fingerprint` (including optional RSDS GUID).

use crate::error::ReaderError;
use crate::memory::MemoryAccess;

const IMAGE_DOS_SIGNATURE: u16 = 0x5A4D; // "MZ"
const IMAGE_NT_SIGNATURE: u32 = 0x0000_4550; // "PE\0\0"
const IMAGE_NT_OPTIONAL_HDR64_MAGIC: u16 = 0x020B;
const IMAGE_DEBUG_TYPE_CODEVIEW: u32 = 2;
const IMAGE_DIRECTORY_ENTRY_DEBUG: usize = 6;
const IMAGE_SECTION_HEADER_SIZE: usize = 40;

pub const IMAGE_SCN_MEM_DISCARDABLE: u32 = 0x0200_0000;
pub const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;
pub const IMAGE_SCN_MEM_READ: u32 = 0x4000_0000;
pub const IMAGE_SCN_MEM_WRITE: u32 = 0x8000_0000;

/// Virtual address range of a parsed PE64 section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionRange {
    pub name: String,
    pub rva: u32,
    pub start: u64,
    pub end: u64,
    pub characteristics: u32,
}

impl SectionRange {
    #[inline]
    pub fn size(&self) -> usize {
        self.end.saturating_sub(self.start) as usize
    }

    #[inline]
    pub fn contains(&self, addr: u64) -> bool {
        addr >= self.start && addr < self.end
    }
}

/// Parsed metadata for the target game's main PE64 module.
#[derive(Debug, Clone)]
pub struct PeInfo {
    pub module_base: u64,
    pub module_size: usize,
    pub timestamp: u32,
    pub size_of_image: u32,
    pub checksum: u32,
    pub rsds_guid: Option<String>,
    pub build_fingerprint: String,
    pub rdata: Option<SectionRange>,
    pub sections: Vec<SectionRange>,
    /// Readable, writable, non-discardable sections prioritized: `.data`, `.bss`, then others.
    pub rw_sections: Vec<SectionRange>,
}

impl PeInfo {
    /// Parses PE64 headers directly from the remote process's module image.
    /// Reads only the header page (`<= 4 KB`) and an optional tiny debug directory.
    pub fn parse_from_memory(mem: &dyn MemoryAccess) -> Result<Self, ReaderError> {
        let base = mem.module_base();
        let mod_size = mem.module_size();
        if base == 0 || mod_size < 0x200 {
            return Err(ReaderError::InvalidPe(format!(
                "invalid module bounds base=0x{base:x} size=0x{mod_size:x}"
            )));
        }

        let header_len = mod_size.min(0x1000);
        let mut hdr = vec![0u8; header_len];
        if !mem.read_bytes(base, &mut hdr) {
            return Err(ReaderError::MemoryReadFailed {
                addr: base,
                len: header_len,
            });
        }

        Self::parse_from_header_bytes(mem, base, mod_size, &hdr)
    }

    fn parse_from_header_bytes(
        mem: &dyn MemoryAccess,
        base: u64,
        mod_size: usize,
        hdr: &[u8],
    ) -> Result<Self, ReaderError> {
        if hdr.len() < 0x40 {
            return Err(ReaderError::InvalidPe("DOS header truncated".into()));
        }
        let mz = read_u16_le(hdr, 0x00)?;
        if mz != IMAGE_DOS_SIGNATURE {
            return Err(ReaderError::InvalidPe(format!("bad DOS magic 0x{mz:04x}")));
        }
        let e_lfanew = read_u32_le(hdr, 0x3C)? as usize;
        if !(0x40..=0x0F00).contains(&e_lfanew) || e_lfanew.saturating_add(24) > mod_size {
            return Err(ReaderError::InvalidPe(format!(
                "invalid e_lfanew 0x{e_lfanew:x}"
            )));
        }

        let buf: &[u8] = hdr;

        let pe_sig = read_u32_le(buf, e_lfanew)?;
        if pe_sig != IMAGE_NT_SIGNATURE {
            return Err(ReaderError::InvalidPe(format!(
                "bad NT signature 0x{pe_sig:08x}"
            )));
        }

        let file_hdr = e_lfanew + 4;
        let num_sections = read_u16_le(buf, file_hdr + 2)? as usize;
        let timestamp = read_u32_le(buf, file_hdr + 4)?;
        let size_of_opt = read_u16_le(buf, file_hdr + 16)? as usize;
        if num_sections == 0 || num_sections > 128 {
            return Err(ReaderError::InvalidPe(format!(
                "implausible section count {num_sections}"
            )));
        }

        let opt_off = file_hdr + 20;
        let sec_off = opt_off
            .checked_add(size_of_opt)
            .ok_or_else(|| ReaderError::InvalidPe("section table offset overflow".into()))?;
        let sec_table_end = sec_off
            .checked_add(num_sections * IMAGE_SECTION_HEADER_SIZE)
            .ok_or_else(|| ReaderError::InvalidPe("section table end overflow".into()))?;

        let owned_full;
        let full: &[u8] = if sec_table_end > buf.len() {
            if sec_table_end > mod_size || sec_table_end > 0x10000 {
                return Err(ReaderError::InvalidPe(format!(
                    "section table exceeds bounds (0x{sec_table_end:x})"
                )));
            }
            owned_full =
                mem.read_vec(base, sec_table_end)
                    .ok_or(ReaderError::MemoryReadFailed {
                        addr: base,
                        len: sec_table_end,
                    })?;
            &owned_full
        } else {
            buf
        };

        if size_of_opt < 0x70 {
            return Err(ReaderError::InvalidPe(format!(
                "optional header too small ({size_of_opt})"
            )));
        }
        let magic = read_u16_le(full, opt_off)?;
        if magic != IMAGE_NT_OPTIONAL_HDR64_MAGIC {
            return Err(ReaderError::InvalidPe(format!(
                "expected PE32+ (0x020b), got 0x{magic:04x}"
            )));
        }
        let size_of_image = read_u32_le(full, opt_off + 56)?;
        let checksum = read_u32_le(full, opt_off + 64)?;
        let num_rva_and_sizes = read_u32_le(full, opt_off + 108)? as usize;

        let mut sections = Vec::with_capacity(num_sections);
        for i in 0..num_sections {
            let s = sec_off + i * IMAGE_SECTION_HEADER_SIZE;
            let raw_name = &full[s..s + 8];
            let name_end = raw_name.iter().position(|&b| b == 0).unwrap_or(8);
            let name = String::from_utf8_lossy(&raw_name[..name_end]).into_owned();
            let virtual_size = read_u32_le(full, s + 8)?;
            let virtual_addr = read_u32_le(full, s + 12)?;
            let raw_size = read_u32_le(full, s + 16)?;
            let characteristics = read_u32_le(full, s + 36)?;

            let effective_size = virtual_size.max(raw_size) as u64;
            if effective_size == 0 || virtual_addr as u64 >= mod_size as u64 {
                continue;
            }
            let start = base.saturating_add(virtual_addr as u64);
            let max_end = base.saturating_add(mod_size as u64);
            let end = start.saturating_add(effective_size).min(max_end);
            if end <= start {
                continue;
            }
            sections.push(SectionRange {
                name,
                rva: virtual_addr,
                start,
                end,
                characteristics,
            });
        }

        let rdata = sections
            .iter()
            .find(|s| s.name == ".rdata")
            .cloned()
            .or_else(|| {
                sections
                    .iter()
                    .find(|s| {
                        (s.characteristics & IMAGE_SCN_MEM_READ) != 0
                            && (s.characteristics & IMAGE_SCN_MEM_WRITE) == 0
                            && (s.characteristics & IMAGE_SCN_MEM_EXECUTE) == 0
                            && (s.characteristics & IMAGE_SCN_MEM_DISCARDABLE) == 0
                    })
                    .cloned()
            });

        let mut rw_sections: Vec<SectionRange> = sections
            .iter()
            .filter(|s| {
                (s.characteristics & IMAGE_SCN_MEM_READ) != 0
                    && (s.characteristics & IMAGE_SCN_MEM_WRITE) != 0
                    && (s.characteristics & IMAGE_SCN_MEM_DISCARDABLE) == 0
            })
            .cloned()
            .collect();
        rw_sections.sort_by_key(|s| match s.name.as_str() {
            ".data" => 0,
            ".bss" => 1,
            _ => 2,
        });

        let rsds_guid = try_read_rsds_guid(mem, base, mod_size, full, opt_off, num_rva_and_sizes);
        let build_fingerprint = match &rsds_guid {
            Some(guid) => format!("pe:{timestamp:08x}:{size_of_image:08x}:{checksum:08x}:rsds:{guid}"),
            None => format!("pe:{timestamp:08x}:{size_of_image:08x}:{checksum:08x}"),
        };

        Ok(Self {
            module_base: base,
            module_size: mod_size,
            timestamp,
            size_of_image,
            checksum,
            rsds_guid,
            build_fingerprint,
            rdata,
            sections,
            rw_sections,
        })
    }

    /// Returns `true` if `addr` is an 8-byte-aligned vtable pointer inside `.rdata`
    /// (falling back to the full module image if `.rdata` was not present).
    #[inline]
    pub fn is_vtable_valid(&self, addr: u64) -> bool {
        if (addr & 7) != 0 {
            return false;
        }
        if let Some(ref rdata) = self.rdata {
            rdata.contains(addr)
        } else {
            self.is_in_module(addr)
        }
    }

    /// Returns `true` if `addr` lies anywhere inside `[module_base, module_base + module_size)`.
    #[inline]
    pub fn is_in_module(&self, addr: u64) -> bool {
        let end = self.module_base.saturating_add(self.module_size as u64);
        addr >= self.module_base && addr < end
    }
}

fn try_read_rsds_guid(
    mem: &dyn MemoryAccess,
    base: u64,
    mod_size: usize,
    full: &[u8],
    opt_off: usize,
    num_rva_and_sizes: usize,
) -> Option<String> {
    if num_rva_and_sizes <= IMAGE_DIRECTORY_ENTRY_DEBUG {
        return None;
    }
    let dir_off = opt_off + 112 + IMAGE_DIRECTORY_ENTRY_DEBUG * 8;
    if dir_off + 8 > full.len() {
        return None;
    }
    let debug_rva = read_u32_le(full, dir_off).ok()? as usize;
    let debug_size = read_u32_le(full, dir_off + 4).ok()? as usize;
    if debug_rva == 0
        || !(28..=4096).contains(&debug_size)
        || debug_rva + debug_size > mod_size
    {
        return None;
    }
    let dir = mem.read_vec(base + debug_rva as u64, debug_size)?;
    let count = debug_size / 28;
    for i in 0..count {
        let off = i * 28;
        let dbg_type = read_u32_le(&dir, off + 12).ok()?;
        if dbg_type != IMAGE_DEBUG_TYPE_CODEVIEW {
            continue;
        }
        let size_of_data = read_u32_le(&dir, off + 16).ok()? as usize;
        let addr_of_raw = read_u32_le(&dir, off + 20).ok()? as usize;
        if addr_of_raw == 0 || size_of_data < 24 || addr_of_raw + 24 > mod_size {
            continue;
        }
        let cv = mem.read_vec(base + addr_of_raw as u64, 24)?;
        if &cv[0..4] != b"RSDS" {
            continue;
        }
        let d1 = u32::from_le_bytes(cv[4..8].try_into().ok()?);
        let d2 = u16::from_le_bytes(cv[8..10].try_into().ok()?);
        let d3 = u16::from_le_bytes(cv[10..12].try_into().ok()?);
        let age = u32::from_le_bytes(cv[20..24].try_into().ok()?);
        let mut d4 = String::with_capacity(16);
        for b in &cv[12..20] {
            d4.push_str(&format!("{b:02x}"));
        }
        return Some(format!("{d1:08x}{d2:04x}{d3:04x}{d4}-{age}"));
    }
    None
}

#[inline]
fn read_u16_le(buf: &[u8], off: usize) -> Result<u16, ReaderError> {
    let slice = buf
        .get(off..off + 2)
        .ok_or_else(|| ReaderError::InvalidPe(format!("truncated u16 at 0x{off:x}")))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

#[inline]
fn read_u32_le(buf: &[u8], off: usize) -> Result<u32, ReaderError> {
    let slice = buf
        .get(off..off + 4)
        .ok_or_else(|| ReaderError::InvalidPe(format!("truncated u32 at 0x{off:x}")))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}
