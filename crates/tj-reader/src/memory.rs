//! Safe, platform-independent memory abstraction for `tj-reader`.
//!
//! Implementing [`MemoryAccess`] allows the entire PE64, `FNamePool`, `GUObjectArray`,
//! reflection, validation, and layered sampling pipeline to be unit-tested offline
//! against synthetic memory fixtures.

pub const MEM_COMMIT: u32 = 0x1000;
pub const MEM_PRIVATE: u32 = 0x20000;
pub const MEM_IMAGE: u32 = 0x0100_0000;

pub const PAGE_READONLY: u32 = 0x02;
pub const PAGE_READWRITE: u32 = 0x04;
pub const PAGE_WRITECOPY: u32 = 0x08;
pub const PAGE_EXECUTE_READ: u32 = 0x20;
pub const PAGE_EXECUTE_READWRITE: u32 = 0x40;
pub const PAGE_EXECUTE_WRITECOPY: u32 = 0x80;
pub const PAGE_GUARD: u32 = 0x100;

/// Returns `true` if `addr` is a canonical, 8-byte-aligned x64 user-mode pointer.
#[inline]
pub const fn is_canonical_ptr(addr: u64) -> bool {
    addr >= 0x10000 && addr <= 0x7FFF_FFFF_FFFF && (addr & 7) == 0
}

/// Returns `true` if `addr` is a canonical, 4-byte-aligned x64 user-mode pointer.
#[inline]
pub const fn is_canonical_ptr_4(addr: u64) -> bool {
    addr >= 0x10000 && addr <= 0x7FFF_FFFF_FFFF && (addr & 3) == 0
}

/// Descriptor for a single virtual memory region returned by [`MemoryAccess::query_regions`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemRegion {
    pub base: u64,
    pub size: u64,
    pub protect: u32,
    pub mem_type: u32,
    pub state: u32,
}

impl MemRegion {
    #[inline]
    pub fn end(&self) -> u64 {
        self.base.saturating_add(self.size)
    }

    #[inline]
    pub fn is_readable(&self) -> bool {
        if self.state != MEM_COMMIT || (self.protect & PAGE_GUARD) != 0 {
            return false;
        }
        matches!(
            self.protect & 0xFF,
            PAGE_READONLY
                | PAGE_READWRITE
                | PAGE_WRITECOPY
                | PAGE_EXECUTE_READ
                | PAGE_EXECUTE_READWRITE
                | PAGE_EXECUTE_WRITECOPY
        )
    }

    #[inline]
    pub fn is_private(&self) -> bool {
        self.mem_type == MEM_PRIVATE
    }

    #[inline]
    pub fn contains(&self, addr: u64, len: usize) -> bool {
        if addr < self.base {
            return false;
        }
        match addr.checked_add(len as u64) {
            Some(end) => end <= self.end(),
            None => false,
        }
    }
}

/// Sorted list of readable memory ranges for O(log N) readability checks.
#[derive(Debug, Clone, Default)]
pub struct ReadableMap {
    ranges: Vec<(u64, u64)>,
}

impl ReadableMap {
    pub fn from_regions(regions: &[MemRegion]) -> Self {
        let mut ranges: Vec<(u64, u64)> = regions
            .iter()
            .filter(|r| r.is_readable() && r.size > 0)
            .map(|r| (r.base, r.end()))
            .collect();
        ranges.sort_unstable_by_key(|r| r.0);

        // Coalesce contiguous or overlapping readable ranges for fewer binary search steps.
        let mut merged: Vec<(u64, u64)> = Vec::with_capacity(ranges.len());
        for (start, end) in ranges {
            if let Some(last) = merged.last_mut() {
                if start <= last.1 {
                    last.1 = last.1.max(end);
                    continue;
                }
            }
            merged.push((start, end));
        }
        Self { ranges: merged }
    }

    #[inline]
    pub fn is_readable(&self, addr: u64, len: usize) -> bool {
        let Some(end) = addr.checked_add(len as u64) else {
            return false;
        };
        let idx = self.ranges.partition_point(|r| r.0 <= addr);
        if idx == 0 {
            return false;
        }
        let (_, r_end) = self.ranges[idx - 1];
        end <= r_end
    }
}

/// Memory access interface implemented by `Win32Process` and test mocks.
pub trait MemoryAccess: Send {
    fn pid(&self) -> u32;
    fn creation_time(&self) -> u64;
    fn module_base(&self) -> u64;
    fn module_size(&self) -> usize;
    fn read_bytes(&self, addr: u64, buf: &mut [u8]) -> bool;
    fn query_regions(&self) -> Vec<MemRegion>;
    fn is_process_alive(&self) -> bool;

    #[inline]
    fn read_u8(&self, addr: u64) -> Option<u8> {
        let mut b = [0u8; 1];
        self.read_bytes(addr, &mut b).then_some(b[0])
    }

    #[inline]
    fn read_u16(&self, addr: u64) -> Option<u16> {
        let mut b = [0u8; 2];
        self.read_bytes(addr, &mut b)
            .then(|| u16::from_le_bytes(b))
    }

    #[inline]
    fn read_i16(&self, addr: u64) -> Option<i16> {
        let mut b = [0u8; 2];
        self.read_bytes(addr, &mut b)
            .then(|| i16::from_le_bytes(b))
    }

    #[inline]
    fn read_u32(&self, addr: u64) -> Option<u32> {
        let mut b = [0u8; 4];
        self.read_bytes(addr, &mut b)
            .then(|| u32::from_le_bytes(b))
    }

    #[inline]
    fn read_i32(&self, addr: u64) -> Option<i32> {
        let mut b = [0u8; 4];
        self.read_bytes(addr, &mut b)
            .then(|| i32::from_le_bytes(b))
    }

    #[inline]
    fn read_u64(&self, addr: u64) -> Option<u64> {
        let mut b = [0u8; 8];
        self.read_bytes(addr, &mut b)
            .then(|| u64::from_le_bytes(b))
    }

    #[inline]
    fn read_i64(&self, addr: u64) -> Option<i64> {
        let mut b = [0u8; 8];
        self.read_bytes(addr, &mut b)
            .then(|| i64::from_le_bytes(b))
    }

    #[inline]
    fn read_f32(&self, addr: u64) -> Option<f32> {
        let mut b = [0u8; 4];
        self.read_bytes(addr, &mut b)
            .then(|| f32::from_le_bytes(b))
    }

    #[inline]
    fn read_f64(&self, addr: u64) -> Option<f64> {
        let mut b = [0u8; 8];
        self.read_bytes(addr, &mut b)
            .then(|| f64::from_le_bytes(b))
    }

    fn read_vec(&self, addr: u64, len: usize) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; len];
        self.read_bytes(addr, &mut buf).then_some(buf)
    }

    /// Reads `len` bytes into a caller-owned buffer, reusing its allocation across calls.
    /// On failure the buffer contents are unspecified (callers must check the return value).
    fn read_into(&self, addr: u64, len: usize, buf: &mut Vec<u8>) -> bool {
        buf.clear();
        buf.resize(len, 0);
        self.read_bytes(addr, buf)
    }
}
