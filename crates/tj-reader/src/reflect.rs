//! UE 5.8 dynamic reflection walker, full offset checklist verifier,
//! and safe non-fatal `TJContract::Way` prober.

use std::collections::{HashMap, HashSet};

use crate::error::ReaderError;
use crate::fname::FNamePool;
use crate::gobjects::{RawObjHeader, UOBJECT_HEADER_SIZE};
use crate::memory::{is_canonical_ptr, MemoryAccess};
use crate::offsets::{
    BoolFieldOffset, ContractOffsets, CrewOffsets, ExpectedClassPtrs, FlightOffsets,
    GameStateOffsets, HazardOffsets, ItemOffsets, PassengerOffsets, PlaneOffsets,
    PlayerControllerOffsets, ResolvedOffsets, StationOffsets, WayLayout, WeatherCellOffsets,
};
use crate::pe::PeInfo;

// Empirically verified UE 5.8 CL-58210709 CoreUObject reflection metadata offsets.
pub const USTRUCT_SUPER: usize = 0x40;
pub const USTRUCT_CHILDPROPS: usize = 0x50;

pub const FF_CLASSPRIVATE: usize = 0x08;
/// UE 5.8 真机布局：`FFieldClass` 开头有一个 8 字节指针（+0x00），`FName Name` 位于 +0x08（2026-12-27 实测）。
pub const FFIELDCLASS_NAME: usize = 0x08;
pub const FF_NEXT: usize = 0x18;
pub const FF_NAME: usize = 0x20;
pub const FP_ARRAYDIM: usize = 0x30;
pub const FP_ELEMSIZE: usize = 0x34;
pub const FP_OFFSET: usize = 0x44;
pub const FP_EXTRA: usize = 0x70;
pub const FFIELD_READ_SIZE: usize = 0x90;
const FFIELD_MIN_READ_SIZE: usize = 0x80;
const FFIELD_TAIL_SIZE: usize = FFIELD_READ_SIZE - FP_EXTRA;
const FARRAY_INNER_CANDIDATES: [usize; 4] = [0x70, 0x78, 0x80, 0x88];

pub const FBOOL_FIELD_SIZE: usize = 0x70;
pub const FBOOL_BYTE_OFFSET: usize = 0x71;
pub const FBOOL_BYTE_MASK: usize = 0x72;

const MAX_CLASS_DEPTH: usize = 32;
const MAX_FFIELDS_PER_STRUCT: usize = 4096;

/// Parsed metadata for a single UE `FProperty` node.
#[derive(Debug, Clone)]
pub struct ReflectedProperty {
    pub addr: u64,
    pub name: String,
    pub class_name: String,
    pub array_dim: i32,
    pub elem_size: i32,
    pub offset: i32,
    pub extra: u64,
    /// Raw bytes captured at `+0x70..+0x90` (length stored in `raw_tail_len`).
    pub raw_tail: [u8; FFIELD_TAIL_SIZE],
    pub raw_tail_len: usize,
    pub bool_field_size: u8,
    pub bool_byte_offset: u8,
    pub bool_byte_mask: u8,
}

/// Validated `FArrayProperty::Inner` metadata returned by [`UeReflector::resolve_array_inner`].
struct ArrayInnerInfo {
    inner_offset: usize,
    class_name: String,
    elem_size: i32,
    extra: u64,
}

impl ReflectedProperty {
    #[inline]
    pub fn offset_usize(&self) -> Result<usize, ReaderError> {
        if self.offset < 0 || self.offset > 0x10000 {
            return Err(ReaderError::UnsupportedVersion {
                reason: format!("property '{}' has invalid offset {}", self.name, self.offset),
            });
        }
        Ok(self.offset as usize)
    }

    pub fn to_bool_field(&self, owner: &str) -> Result<BoolFieldOffset, ReaderError> {
        let base = self.offset_usize()?;
        if self.class_name == "BoolProperty" {
            if self.bool_field_size == 0
                || self.bool_byte_mask == 0
                || self.bool_byte_offset >= self.bool_field_size
            {
                return Err(ReaderError::UnsupportedVersion {
                    reason: format!(
                        "{owner}::{} has invalid FBoolProperty metadata (size={}, offset={}, mask=0x{:02x})",
                        self.name, self.bool_field_size, self.bool_byte_offset, self.bool_byte_mask
                    ),
                });
            }
            // Native C++ bool in UE sets ByteMask = 0xFF and FieldMask = 0xFF.
            Ok(BoolFieldOffset {
                byte_offset: base + self.bool_byte_offset as usize,
                byte_mask: self.bool_byte_mask,
            })
        } else if self.elem_size == 1 {
            Ok(BoolFieldOffset {
                byte_offset: base,
                byte_mask: 0xFF,
            })
        } else {
            Err(ReaderError::UnsupportedVersion {
                reason: format!(
                    "{owner}::{} expected BoolProperty/1B, got {} (size={})",
                    self.name, self.class_name, self.elem_size
                ),
            })
        }
    }
}

/// Result of full class/field reflection verification at attach time.
#[derive(Debug, Clone)]
pub struct ReflectionBundle {
    pub expected_classes: ExpectedClassPtrs,
    pub offsets: ResolvedOffsets,
}

/// Dynamic UE 5.8 reflection walker.
pub struct UeReflector<'a> {
    mem: &'a dyn MemoryAccess,
    pe: &'a PeInfo,
    fname: &'a mut FNamePool,
    field_class_cache: HashMap<u64, String>,
}

impl<'a> UeReflector<'a> {
    pub fn new(mem: &'a dyn MemoryAccess, pe: &'a PeInfo, fname: &'a mut FNamePool) -> Self {
        Self {
            mem,
            pe,
            fname,
            field_class_cache: HashMap::new(),
        }
    }

    /// Reads an `FField` node up to `0x90` bytes, falling back to `0x80` bytes if it sits
    /// against an unmapped page boundary. Returns the number of valid bytes read.
    fn read_ffield_bytes(&self, addr: u64, buf: &mut [u8; FFIELD_READ_SIZE]) -> Option<usize> {
        if self.mem.read_bytes(addr, buf) {
            Some(FFIELD_READ_SIZE)
        } else if self.mem.read_bytes(addr, &mut buf[..FFIELD_MIN_READ_SIZE]) {
            buf[FFIELD_MIN_READ_SIZE..].fill(0);
            Some(FFIELD_MIN_READ_SIZE)
        } else {
            None
        }
    }

    /// Reads the `FField` linked list rooted at `first_addr` (cycle-guarded).
    pub fn read_ffields(&mut self, first_addr: u64) -> Vec<ReflectedProperty> {
        let mut out = Vec::new();
        let mut addr = first_addr;
        let mut seen = HashSet::new();
        let mut buf = [0u8; FFIELD_READ_SIZE];

        while is_canonical_ptr(addr) && seen.insert(addr) && out.len() < MAX_FFIELDS_PER_STRUCT {
            let Some(read_len) = self.read_ffield_bytes(addr, &mut buf) else {
                break;
            };
            let vptr = u64::from_le_bytes(buf[0x00..0x08].try_into().unwrap());
            if !self.pe.is_in_module(vptr) {
                break;
            }
            let cls_ptr = u64::from_le_bytes(buf[FF_CLASSPRIVATE..FF_CLASSPRIVATE + 8].try_into().unwrap());
            let next_ptr = u64::from_le_bytes(buf[FF_NEXT..FF_NEXT + 8].try_into().unwrap());
            let name_idx = u32::from_le_bytes(buf[FF_NAME..FF_NAME + 4].try_into().unwrap());
            let name_num = u32::from_le_bytes(buf[FF_NAME + 4..FF_NAME + 8].try_into().unwrap());

            let name = match self.fname.resolve(self.mem, name_idx, name_num) {
                Some(n) => n,
                None => break,
            };
            let class_name = self.resolve_field_class_name(cls_ptr).unwrap_or_default();
            let array_dim = i32::from_le_bytes(buf[FP_ARRAYDIM..FP_ARRAYDIM + 4].try_into().unwrap());
            let elem_size = i32::from_le_bytes(buf[FP_ELEMSIZE..FP_ELEMSIZE + 4].try_into().unwrap());
            let offset = i32::from_le_bytes(buf[FP_OFFSET..FP_OFFSET + 4].try_into().unwrap());
            let extra = u64::from_le_bytes(buf[FP_EXTRA..FP_EXTRA + 8].try_into().unwrap());
            let mut raw_tail = [0u8; FFIELD_TAIL_SIZE];
            raw_tail.copy_from_slice(&buf[FP_EXTRA..FFIELD_READ_SIZE]);

            out.push(ReflectedProperty {
                addr,
                name,
                class_name,
                array_dim,
                elem_size,
                offset,
                extra,
                raw_tail,
                raw_tail_len: read_len - FP_EXTRA,
                bool_field_size: buf[FBOOL_FIELD_SIZE],
                bool_byte_offset: buf[FBOOL_BYTE_OFFSET],
                bool_byte_mask: buf[FBOOL_BYTE_MASK],
            });
            addr = next_ptr;
        }
        out
    }

    /// Reads own `ChildProperties` declared directly on `struct_addr`.
    pub fn struct_own_props(&mut self, struct_addr: u64) -> Vec<ReflectedProperty> {
        let Some(cp) = self.mem.read_u64(struct_addr + USTRUCT_CHILDPROPS as u64) else {
            return Vec::new();
        };
        if cp == 0 {
            return Vec::new();
        }
        self.read_ffields(cp)
    }

    /// Walks `SuperStruct` chain (child-first, cycle-guarded) collecting all properties.
    pub fn all_props_map(&mut self, struct_addr: u64) -> HashMap<String, ReflectedProperty> {
        let mut map = HashMap::new();
        let mut cur = struct_addr;
        let mut seen = HashSet::new();
        let mut depth = 0usize;

        while is_canonical_ptr(cur) && seen.insert(cur) && depth < MAX_CLASS_DEPTH {
            depth += 1;
            for pr in self.struct_own_props(cur) {
                // Child definitions shadow parent definitions if names ever collide.
                map.entry(pr.name.clone()).or_insert(pr);
            }
            cur = match self.mem.read_u64(cur + USTRUCT_SUPER as u64) {
                Some(super_ptr) => super_ptr,
                None => break,
            };
        }
        map
    }

    /// Resolves `UObject::NamePrivate` for a class or struct pointer.
    pub fn read_object_name(&mut self, obj_addr: u64) -> Option<String> {
        if !is_canonical_ptr(obj_addr) {
            return None;
        }
        let mut hdr = [0u8; UOBJECT_HEADER_SIZE];
        if !self.mem.read_bytes(obj_addr, &mut hdr) {
            return None;
        }
        let vt = u64::from_le_bytes(hdr[0x00..0x08].try_into().ok()?);
        if !self.pe.is_vtable_valid(vt) {
            return None;
        }
        let nidx = u32::from_le_bytes(hdr[0x18..0x1C].try_into().ok()?);
        let nnum = u32::from_le_bytes(hdr[0x1C..0x20].try_into().ok()?);
        self.fname.resolve(self.mem, nidx, nnum)
    }

    fn resolve_field_class_name(&mut self, cls_ptr: u64) -> Option<String> {
        if !is_canonical_ptr(cls_ptr) {
            return None;
        }
        if let Some(cached) = self.field_class_cache.get(&cls_ptr) {
            return Some(cached.clone());
        }
        let mut name_raw = [0u8; 8];
        if !self
            .mem
            .read_bytes(cls_ptr + FFIELDCLASS_NAME as u64, &mut name_raw)
        {
            return None;
        }
        let name = self.fname.resolve_bytes(self.mem, &name_raw)?;
        self.field_class_cache.insert(cls_ptr, name.clone());
        Some(name)
    }

    /// Probes `FArrayProperty::Inner` across `[0x70, 0x78, 0x80, 0x88]` to handle
    /// UE 5.5–5.8 `EArrayPropertyFlags` offset drift cleanly.
    /// Emits a hex dump of all four candidate slots if none passes validation.
    fn resolve_array_inner(
        &mut self,
        prop: &ReflectedProperty,
        owner_field: &str,
        allowed_classes: &[&str],
    ) -> Result<ArrayInnerInfo, String> {
        if prop.class_name != "ArrayProperty" {
            return Err(format!(
                "{owner_field} expected ArrayProperty, got {}",
                prop.class_name
            ));
        }
        if prop.elem_size != 16 {
            return Err(format!(
                "{owner_field} ElementSize {} != 16",
                prop.elem_size
            ));
        }

        let mut inner_buf = [0u8; FFIELD_READ_SIZE];
        let mut hex_dump = Vec::with_capacity(FARRAY_INNER_CANDIDATES.len());

        for off in FARRAY_INNER_CANDIDATES {
            let rel = off - FP_EXTRA;
            if rel + 8 > prop.raw_tail_len {
                hex_dump.push(format!("+0x{off:02x}=<unreadable>"));
                continue;
            }
            let cand = u64::from_le_bytes(prop.raw_tail[rel..rel + 8].try_into().unwrap());
            hex_dump.push(format!("+0x{off:02x}=0x{cand:016x}"));
            if !is_canonical_ptr(cand) {
                continue;
            }
            let Some(read_len) = self.read_ffield_bytes(cand, &mut inner_buf) else {
                continue;
            };
            let vptr = u64::from_le_bytes(inner_buf[0x00..0x08].try_into().unwrap());
            if !self.pe.is_vtable_valid(vptr) {
                continue;
            }
            let cls_ptr = u64::from_le_bytes(
                inner_buf[FF_CLASSPRIVATE..FF_CLASSPRIVATE + 8]
                    .try_into()
                    .unwrap(),
            );
            let Some(inner_cls) = self.resolve_field_class_name(cls_ptr) else {
                continue;
            };
            if !allowed_classes.contains(&inner_cls.as_str()) {
                continue;
            }
            let elem_size = i32::from_le_bytes(
                inner_buf[FP_ELEMSIZE..FP_ELEMSIZE + 4]
                    .try_into()
                    .unwrap(),
            );
            let extra = if read_len >= FP_EXTRA + 8 {
                u64::from_le_bytes(inner_buf[FP_EXTRA..FP_EXTRA + 8].try_into().unwrap())
            } else {
                0
            };
            if off != FP_EXTRA {
                tracing::info!(
                    field = owner_field,
                    inner_offset = format_args!("+0x{off:02x}"),
                    inner_class = %inner_cls,
                    elem_size,
                    "resolved shifted FArrayProperty::Inner"
                );
            }
            return Ok(ArrayInnerInfo {
                inner_offset: off,
                class_name: inner_cls,
                elem_size,
                extra,
            });
        }

        Err(format!(
            "{owner_field} Inner not found in [0x70..0x88]: {}",
            hex_dump.join(", ")
        ))
    }

    /// Non-fatal `TJContract::Way` `FArrayProperty` layout prober.
    /// NEVER returns an error — always falls back to `WayLayout::Unknown { diagnostic }`.
    pub fn probe_way_layout(&mut self, contract_props: &HashMap<String, ReflectedProperty>) -> WayLayout {
        let Some(way_prop) = contract_props.get("Way") else {
            return WayLayout::Unknown {
                diagnostic: "TJContract::Way missing".into(),
            };
        };
        let inner = match self.resolve_array_inner(
            way_prop,
            "TJContract::Way",
            &["StructProperty", "FloatProperty", "DoubleProperty"],
        ) {
            Ok(i) => i,
            Err(diagnostic) => {
                tracing::warn!(%diagnostic, "TJContract::Way inner resolution failed");
                return WayLayout::Unknown { diagnostic };
            }
        };

        if !(1..=256).contains(&inner.elem_size) {
            return WayLayout::Unknown {
                diagnostic: format!(
                    "Way inner elem_size {} out of bounds (inner+0x{:02x})",
                    inner.elem_size, inner.inner_offset
                ),
            };
        }
        let stride = inner.elem_size as usize;

        match inner.class_name.as_str() {
            "FloatProperty" if stride == 4 => WayLayout::ScalarY {
                stride,
                is_f64: false,
            },
            "DoubleProperty" if stride == 8 => WayLayout::ScalarY {
                stride,
                is_f64: true,
            },
            "StructProperty" => self.probe_way_struct(inner.extra, stride),
            other => WayLayout::Unknown {
                diagnostic: format!("{other} (size={stride})"),
            },
        }
    }

    fn probe_way_struct(&mut self, struct_ptr: u64, stride: usize) -> WayLayout {
        let Some(st_name) = self.read_object_name(struct_ptr) else {
            return WayLayout::Unknown {
                diagnostic: format!("StructProperty <unreadable> (size={stride})"),
            };
        };
        match (st_name.as_str(), stride) {
            ("Vector2D" | "Vector2d", 16) => return WayLayout::Vec2F64 { stride },
            ("Vector2f" | "Vector2D", 8) => return WayLayout::Vec2F32 { stride },
            ("Vector" | "Vector3d", 24) => return WayLayout::Vec3F64 { stride },
            ("Vector3f", 12) => return WayLayout::Vec3F32 { stride },
            _ => {}
        }

        // Custom struct fallback: look for (X, Y) float/double pair (+ optional Z/Alt),
        // or a single nested Vector/Vector2D field (e.g. Pos / Point / Loc).
        let fields = self.all_props_map(struct_ptr);
        if let Some(layout) = match_xy_fields(&fields, stride, 0) {
            return layout;
        }
        for key in ["Pos", "Point", "Loc", "Location", "P"] {
            if let Some(pr) = fields.get(key) {
                if pr.class_name == "StructProperty"
                    && pr.offset >= 0
                    && (pr.offset as usize) < stride
                {
                    let nested_name = self.read_object_name(pr.extra).unwrap_or_default();
                    let base_off = pr.offset as usize;
                    match (nested_name.as_str(), pr.elem_size) {
                        ("Vector2D" | "Vector2d", 16)
                            if base_off.checked_add(16).is_some_and(|e| e <= stride) =>
                        {
                            return WayLayout::CustomStruct {
                                stride,
                                x_off: base_off,
                                y_off: base_off + 8,
                                z_off: None,
                                is_f64: true,
                            };
                        }
                        ("Vector2f" | "Vector2D", 8)
                            if base_off.checked_add(8).is_some_and(|e| e <= stride) =>
                        {
                            return WayLayout::CustomStruct {
                                stride,
                                x_off: base_off,
                                y_off: base_off + 4,
                                z_off: None,
                                is_f64: false,
                            };
                        }
                        ("Vector" | "Vector3d", 24)
                            if base_off.checked_add(24).is_some_and(|e| e <= stride) =>
                        {
                            return WayLayout::CustomStruct {
                                stride,
                                x_off: base_off,
                                y_off: base_off + 8,
                                z_off: Some(base_off + 16),
                                is_f64: true,
                            };
                        }
                        ("Vector3f", 12)
                            if base_off.checked_add(12).is_some_and(|e| e <= stride) =>
                        {
                            return WayLayout::CustomStruct {
                                stride,
                                x_off: base_off,
                                y_off: base_off + 4,
                                z_off: Some(base_off + 8),
                                is_f64: false,
                            };
                        }
                        _ => {
                            let nested_fields = self.all_props_map(pr.extra);
                            if let Some(layout) = match_xy_fields(&nested_fields, stride, base_off) {
                                return layout;
                            }
                        }
                    }
                }
            }
        }

        let mut field_names: Vec<&str> = fields.keys().map(String::as_str).collect();
        field_names.sort_unstable();
        WayLayout::Unknown {
            diagnostic: format!(
                "StructProperty {st_name} (size={stride}, fields={field_names:?})"
            ),
        }
    }
}

fn match_xy_fields(
    fields: &HashMap<String, ReflectedProperty>,
    stride: usize,
    base_off: usize,
) -> Option<WayLayout> {
    let x = fields.get("X").or_else(|| fields.get("x"))?;
    let y = fields.get("Y").or_else(|| fields.get("y"))?;
    if x.class_name != y.class_name || x.offset < 0 || y.offset < 0 {
        return None;
    }
    let is_f64 = match x.class_name.as_str() {
        "FloatProperty" if x.elem_size == 4 && y.elem_size == 4 => false,
        "DoubleProperty" if x.elem_size == 8 && y.elem_size == 8 => true,
        _ => return None,
    };
    let scalar_sz = if is_f64 { 8 } else { 4 };
    let x_off = base_off.checked_add(x.offset as usize)?;
    let y_off = base_off.checked_add(y.offset as usize)?;
    if x_off.checked_add(scalar_sz).is_none_or(|e| e > stride)
        || y_off.checked_add(scalar_sz).is_none_or(|e| e > stride)
    {
        return None;
    }
    let z_off = fields
        .get("Z")
        .or_else(|| fields.get("Alt"))
        .and_then(|z| {
            if z.class_name == x.class_name && z.offset >= 0 {
                let zo = base_off.checked_add(z.offset as usize)?;
                zo.checked_add(scalar_sz)
                    .is_some_and(|e| e <= stride)
                    .then_some(zo)
            } else {
                None
            }
        });
    Some(WayLayout::CustomStruct {
        stride,
        x_off,
        y_off,
        z_off,
        is_f64,
    })
}

/// Resolves all required `UClass*` pointers and full `ResolvedOffsets` from a `GUObjectArray`
/// snapshot produced by [`GObjects::evaluate_health_gate`].
///
/// Returns `Err(ReaderError::BootNotReady)` if required `TJ*` classes are not yet registered
/// (still booting), or `Err(ReaderError::UnsupportedVersion)` if a class exists with missing
/// or mismatched properties.
pub fn resolve_all_offsets(
    mem: &dyn MemoryAccess,
    pe: &PeInfo,
    fname: &mut FNamePool,
    headers: &[RawObjHeader],
    cls_names: &HashMap<u64, String>,
) -> Result<ReflectionBundle, ReaderError> {
    // Build name -> UClass* map (strictly objects whose ClassPrivate is "Class").
    let mut uclass_by_name: HashMap<String, u64> = HashMap::new();
    for h in headers {
        let Some(meta_name) = cls_names.get(&h.class_private) else {
            continue;
        };
        if meta_name != "Class" {
            continue;
        }
        if !pe.is_vtable_valid(h.vtable) {
            continue;
        }
        if let Some(obj_name) = fname.resolve(mem, h.name_idx, h.name_num) {
            uclass_by_name.entry(obj_name).or_insert(h.addr);
        }
    }

    let req_class = |name: &str| -> Result<u64, ReaderError> {
        uclass_by_name
            .get(name)
            .copied()
            .ok_or_else(|| ReaderError::BootNotReady {
                reason: format!("class {name} not yet registered"),
            })
    };

    let expected_classes = ExpectedClassPtrs {
        tj_game_state: req_class("TJGameState")?,
        tj_plane: req_class("TJPlane")?,
        tj_player_controller: req_class("TJPlayerController")?,
        tj_crew: req_class("TJCrew")?,
        tj_station: req_class("TJStation")?,
        tj_hazard: req_class("TJHazard")?,
        tj_passenger: req_class("TJPassenger")?,
        tj_item: req_class("TJItem")?,
        tj_player_state: uclass_by_name.get("TJPlayerState").copied(),
        u_local_player: uclass_by_name.get("LocalPlayer").copied(),
        tj_local_player: uclass_by_name.get("TJLocalPlayer").copied(),
    };

    let mut refl = UeReflector::new(mem, pe, fname);

    let (game_state, contract, weather_cell, way_layout) =
        resolve_game_state_and_contract(&mut refl, expected_classes.tj_game_state)?;
    let (plane, flight) = resolve_plane_and_flight(&mut refl, expected_classes.tj_plane)?;
    let player_controller =
        resolve_player_controller(&mut refl, expected_classes.tj_player_controller)?;
    let crew = resolve_crew(&mut refl, expected_classes.tj_crew)?;
    let station = resolve_station(&mut refl, expected_classes.tj_station)?;
    let hazard = resolve_hazard(&mut refl, expected_classes.tj_hazard)?;
    let passenger = resolve_passenger(&mut refl, expected_classes.tj_passenger)?;
    let item = resolve_item(&mut refl, expected_classes.tj_item)?;

    Ok(ReflectionBundle {
        expected_classes,
        offsets: ResolvedOffsets {
            game_state,
            contract,
            weather_cell,
            way_layout,
            plane,
            flight,
            player_controller,
            crew,
            station,
            hazard,
            passenger,
            item,
        },
    })
}

fn req_prop<'a>(
    props: &'a HashMap<String, ReflectedProperty>,
    owner: &str,
    name: &str,
    expected_size: Option<i32>,
) -> Result<&'a ReflectedProperty, ReaderError> {
    let pr = props
        .get(name)
        .ok_or_else(|| ReaderError::UnsupportedVersion {
            reason: format!("missing required property {owner}::{name}"),
        })?;
    if let Some(sz) = expected_size {
        if pr.elem_size != sz {
            return Err(ReaderError::UnsupportedVersion {
                reason: format!(
                    "{owner}::{name} size mismatch: expected {sz}, got {}",
                    pr.elem_size
                ),
            });
        }
    }
    Ok(pr)
}

fn req_off(
    props: &HashMap<String, ReflectedProperty>,
    owner: &str,
    name: &str,
    expected_size: i32,
) -> Result<usize, ReaderError> {
    req_prop(props, owner, name, Some(expected_size))?.offset_usize()
}

fn opt_off(
    props: &HashMap<String, ReflectedProperty>,
    owner: &str,
    name: &str,
    expected_size: i32,
) -> Option<usize> {
    let pr = props.get(name)?;
    if pr.elem_size != expected_size {
        tracing::warn!(owner, field = name, expected = expected_size, got = pr.elem_size, "optional property size mismatch");
        return None;
    }
    pr.offset_usize().ok()
}

fn opt_bool(
    props: &HashMap<String, ReflectedProperty>,
    owner: &str,
    name: &str,
) -> Option<BoolFieldOffset> {
    let pr = props.get(name)?;
    match pr.to_bool_field(owner) {
        Ok(b) => Some(b),
        Err(e) => {
            tracing::warn!(error = %e, "optional bool property rejected");
            None
        }
    }
}

fn req_bool(
    props: &HashMap<String, ReflectedProperty>,
    owner: &str,
    name: &str,
) -> Result<BoolFieldOffset, ReaderError> {
    req_prop(props, owner, name, None)?.to_bool_field(owner)
}

fn resolve_game_state_and_contract(
    refl: &mut UeReflector<'_>,
    cls_addr: u64,
) -> Result<
    (
        GameStateOffsets,
        ContractOffsets,
        Option<WeatherCellOffsets>,
        WayLayout,
    ),
    ReaderError,
> {
    let gs_props = refl.all_props_map(cls_addr);
    let phase = req_off(&gs_props, "TJGameState", "Phase", 1)?;
    let phase_start = req_off(&gs_props, "TJGameState", "PhaseStart", 4)?;
    let money = req_off(&gs_props, "TJGameState", "Money", 4)?;
    let quota = opt_off(&gs_props, "TJGameState", "Quota", 4);
    let quota_earned = opt_off(&gs_props, "TJGameState", "QuotaEarned", 4);
    let flights_left = req_off(&gs_props, "TJGameState", "FlightsLeft", 4)?;
    let seats_taken = req_off(&gs_props, "TJGameState", "SeatsTaken", 4)?;
    let b_gate_open = opt_bool(&gs_props, "TJGameState", "bGateOpen");
    let plane = req_off(&gs_props, "TJGameState", "Plane", 8)?;

    let active_prop = req_prop(&gs_props, "TJGameState", "Active", None)?;
    if active_prop.class_name != "StructProperty"
        || !(64..=0x4000).contains(&active_prop.elem_size)
    {
        return Err(ReaderError::UnsupportedVersion {
            reason: format!(
                "TJGameState::Active expected StructProperty 64..=0x4000B, got {} ({}B)",
                active_prop.class_name, active_prop.elem_size
            ),
        });
    }
    let active_contract = active_prop.offset_usize()?;
    let active_contract_size = active_prop.elem_size as usize;
    let contract_struct_ptr = active_prop.extra;
    if !is_canonical_ptr(contract_struct_ptr) {
        return Err(ReaderError::UnsupportedVersion {
            reason: "TJGameState::Active Struct ptr invalid".into(),
        });
    }

    let c_props = refl.all_props_map(contract_struct_ptr);
    let contract = ContractOffsets {
        biome: req_off(&c_props, "TJContract", "Biome", 1)?,
        distance_km: req_off(&c_props, "TJContract", "DistanceKm", 4)?,
        danger: req_off(&c_props, "TJContract", "Danger", 1)?,
        pay_mul: opt_off(&c_props, "TJContract", "PayMul", 4),
        seed: req_off(&c_props, "TJContract", "Seed", 4)?,
        ridge_x: opt_off(&c_props, "TJContract", "RidgeX", 4),
        ridge_alt: opt_off(&c_props, "TJContract", "RidgeAlt", 4),
        b_tame: opt_bool(&c_props, "TJContract", "bTame"),
        b_night: opt_bool(&c_props, "TJContract", "bNight"),
        hour: opt_off(&c_props, "TJContract", "Hour", 1),
        sky: opt_off(&c_props, "TJContract", "Sky", 1),
        cells: opt_off(&c_props, "TJContract", "Cells", 16),
        way: opt_off(&c_props, "TJContract", "Way", 16),
        struct_size: active_contract_size,
    };

    let weather_cell = match c_props.get("Cells") {
        None => {
            tracing::debug!("TJContract::Cells property missing; weather cells disabled");
            None
        }
        Some(cells_prop) => {
            match refl.resolve_array_inner(cells_prop, "TJContract::Cells", &["StructProperty"]) {
                Err(reason) => {
                    tracing::warn!(%reason, "TJContract::Cells inner resolution failed; weather cells disabled");
                    None
                }
                Ok(inner) => {
                    if !(20..=256).contains(&inner.elem_size) || !is_canonical_ptr(inner.extra) {
                        tracing::warn!(
                            elem_size = inner.elem_size,
                            struct_ptr = format_args!("0x{:016x}", inner.extra),
                            inner_offset = format_args!("+0x{:02x}", inner.inner_offset),
                            "TJContract::Cells inner struct metadata invalid; weather cells disabled"
                        );
                        None
                    } else {
                        let wc_props = refl.all_props_map(inner.extra);
                        let parsed = (|| -> Option<WeatherCellOffsets> {
                            Some(WeatherCellOffsets {
                                x: opt_off(&wc_props, "TJWeatherCell", "X", 4)?,
                                y: opt_off(&wc_props, "TJWeatherCell", "Y", 4)?,
                                r: opt_off(&wc_props, "TJWeatherCell", "R", 4)?,
                                cell_type: opt_off(&wc_props, "TJWeatherCell", "Type", 1)?,
                                power: opt_off(&wc_props, "TJWeatherCell", "Power", 4)?,
                                elem_size: inner.elem_size as usize,
                            })
                        })();
                        if parsed.is_none() {
                            tracing::warn!(
                                elem_size = inner.elem_size,
                                "TJWeatherCell missing required fields (X/Y/R/Type/Power); weather cells disabled"
                            );
                        }
                        parsed
                    }
                }
            }
        }
    };

    let way_layout = refl.probe_way_layout(&c_props);

    let mut max_end = phase + 1;
    for end in [
        phase_start + 4,
        money + 4,
        flights_left + 4,
        seats_taken + 4,
        plane + 8,
        active_contract + active_contract_size,
    ] {
        max_end = max_end.max(end);
    }
    for o in [quota, quota_earned].into_iter().flatten() {
        max_end = max_end.max(o + 4);
    }
    if let Some(b) = b_gate_open {
        max_end = max_end.max(b.byte_offset + 1);
    }

    Ok((
        GameStateOffsets {
            phase,
            phase_start,
            money,
            quota,
            quota_earned,
            flights_left,
            active_contract,
            active_contract_size,
            seats_taken,
            b_gate_open,
            plane,
            max_read_end: max_end,
        },
        contract,
        weather_cell,
        way_layout,
    ))
}

fn resolve_plane_and_flight(
    refl: &mut UeReflector<'_>,
    cls_addr: u64,
) -> Result<(PlaneOffsets, FlightOffsets), ReaderError> {
    let p_props = refl.all_props_map(cls_addr);
    let f_prop = req_prop(&p_props, "TJPlane", "F", None)?;
    if f_prop.class_name != "StructProperty" || !(102..=0x4000).contains(&f_prop.elem_size) {
        return Err(ReaderError::UnsupportedVersion {
            reason: format!(
                "TJPlane::F expected StructProperty 102..=0x4000B, got {} ({}B)",
                f_prop.class_name, f_prop.elem_size
            ),
        });
    }
    let flight_off = f_prop.offset_usize()?;
    let flight_size = f_prop.elem_size as usize;
    let flight_struct_ptr = f_prop.extra;
    if !is_canonical_ptr(flight_struct_ptr) {
        return Err(ReaderError::UnsupportedVersion {
            reason: "TJPlane::F Struct ptr invalid".into(),
        });
    }

    let window_broken = req_off(&p_props, "TJPlane", "WindowBroken", 2)?;
    let window_patched = req_off(&p_props, "TJPlane", "WindowPatched", 2)?;
    let birds = opt_off(&p_props, "TJPlane", "Birds", 24);
    let threat_kind = req_off(&p_props, "TJPlane", "ThreatKind", 1)?;
    let threat_pos = req_off(&p_props, "TJPlane", "ThreatPos", 24)?;
    let threat_vel = req_off(&p_props, "TJPlane", "ThreatVel", 24)?;
    let threat_born = req_off(&p_props, "TJPlane", "ThreatBorn", 4)?;
    let threat_start = req_off(&p_props, "TJPlane", "ThreatStart", 4)?;
    let threat_yaw = req_off(&p_props, "TJPlane", "ThreatYaw", 4)?;

    let f_props = refl.all_props_map(flight_struct_ptr);

    // Explicitly verify Weather is 1 byte (never unpacked as f32!).
    let weather = req_off(&f_props, "TJFlight", "Weather", 1)?;

    let b_airborne = req_bool(&f_props, "TJFlight", "bAirborne")?;
    let b_gear = req_bool(&f_props, "TJFlight", "bGear")?;
    let b_flaps = req_bool(&f_props, "TJFlight", "bFlaps")?;
    let b_ap = req_bool(&f_props, "TJFlight", "bAP")?;
    let b_belt = req_bool(&f_props, "TJFlight", "bBelt")?;
    let b_power = req_bool(&f_props, "TJFlight", "bPower")?;
    let b_eng0 = req_bool(&f_props, "TJFlight", "bEng0")?;
    let b_eng1 = req_bool(&f_props, "TJFlight", "bEng1")?;
    let b_stall = req_bool(&f_props, "TJFlight", "bStall")?;
    let b_crashed = req_bool(&f_props, "TJFlight", "bCrashed")?;
    let b_landed = req_bool(&f_props, "TJFlight", "bLanded")?;
    let b_smooth = req_bool(&f_props, "TJFlight", "bSmooth")?;
    let b_door_open = req_bool(&f_props, "TJFlight", "bDoorOpen")?;
    let b_ditched = req_bool(&f_props, "TJFlight", "bDitched")?;
    let b_boost = req_bool(&f_props, "TJFlight", "bBoost")?;
    let b_gpws = req_bool(&f_props, "TJFlight", "bGpws")?;

    // Self-check FBoolProperty layout (+0x70): prevents silent misreading if UE shifts fields.
    verify_bool_group(
        "TJFlight(group0: bAirborne..bEng1)",
        &[b_airborne, b_gear, b_flaps, b_ap, b_belt, b_power, b_eng0, b_eng1],
    )?;
    verify_bool_group(
        "TJFlight(group1: bStall..bGpws)",
        &[b_stall, b_crashed, b_landed, b_smooth, b_door_open, b_ditched, b_boost, b_gpws],
    )?;
    if b_airborne.byte_offset == b_stall.byte_offset {
        return Err(ReaderError::UnsupportedVersion {
            reason: "TJFlight bool groups unexpectedly share the same byte offset".into(),
        });
    }

    let flight = FlightOffsets {
        struct_size: flight_size,
        x: req_off(&f_props, "TJFlight", "X", 4)?,
        y: req_off(&f_props, "TJFlight", "Y", 4)?,
        alt: req_off(&f_props, "TJFlight", "Alt", 4)?,
        heading: req_off(&f_props, "TJFlight", "Heading", 4)?,
        ap_heading: req_off(&f_props, "TJFlight", "APHeading", 4)?,
        ap_altitude: req_off(&f_props, "TJFlight", "APAltitude", 4)?,
        pitch: req_off(&f_props, "TJFlight", "Pitch", 4)?,
        roll: req_off(&f_props, "TJFlight", "Roll", 4)?,
        speed: req_off(&f_props, "TJFlight", "Speed", 4)?,
        vs: req_off(&f_props, "TJFlight", "VS", 4)?,
        throttle: req_off(&f_props, "TJFlight", "Throttle", 4)?,
        fuel: req_off(&f_props, "TJFlight", "Fuel", 4)?,
        hull: req_off(&f_props, "TJFlight", "Hull", 4)?,
        turb: req_off(&f_props, "TJFlight", "Turb", 4)?,
        g_load: opt_off(&f_props, "TJFlight", "GLoad", 4),
        g_feel: opt_off(&f_props, "TJFlight", "GFeel", 4),
        ice_l: req_off(&f_props, "TJFlight", "IceL", 4)?,
        ice_r: req_off(&f_props, "TJFlight", "IceR", 4)?,
        yoke_x: opt_off(&f_props, "TJFlight", "YokeX", 4),
        yoke_y: opt_off(&f_props, "TJFlight", "YokeY", 4),
        dest_x: req_off(&f_props, "TJFlight", "DestX", 4)?,
        weather,
        weather_power: req_off(&f_props, "TJFlight", "WeatherPower", 4)?,
        off_route: req_off(&f_props, "TJFlight", "OffRoute", 4)?,
        ap_trip_at: req_off(&f_props, "TJFlight", "APTripAt", 4)?,
        b_airborne,
        b_gear,
        b_flaps,
        b_ap,
        b_belt,
        b_power,
        b_eng0,
        b_eng1,
        b_stall,
        b_crashed,
        b_landed,
        b_smooth,
        b_door_open,
        b_ditched,
        b_boost,
        b_gpws,
    };

    let mut max_end = flight_off + flight_size;
    for end in [
        window_broken + 2,
        window_patched + 2,
        threat_kind + 1,
        threat_pos + 24,
        threat_vel + 24,
        threat_born + 4,
        threat_start + 4,
        threat_yaw + 4,
    ] {
        max_end = max_end.max(end);
    }
    if let Some(b) = birds {
        max_end = max_end.max(b + 24);
    }

    Ok((
        PlaneOffsets {
            flight: flight_off,
            window_broken,
            window_patched,
            birds,
            threat_kind,
            threat_pos,
            threat_vel,
            threat_born,
            threat_start,
            threat_yaw,
            max_read_end: max_end,
        },
        flight,
    ))
}

fn verify_bool_group(label: &str, group: &[BoolFieldOffset; 8]) -> Result<(), ReaderError> {
    let target_byte = group[0].byte_offset;
    let mut combined_mask = 0u8;
    for (i, b) in group.iter().enumerate() {
        if b.byte_offset != target_byte {
            return Err(ReaderError::UnsupportedVersion {
                reason: format!(
                    "{label}: bit {i} at byte 0x{:x} != group byte 0x{:x}",
                    b.byte_offset, target_byte
                ),
            });
        }
        if b.byte_mask.count_ones() != 1 {
            return Err(ReaderError::UnsupportedVersion {
                reason: format!(
                    "{label}: bit {i} has non-single-bit mask 0x{:02x}",
                    b.byte_mask
                ),
            });
        }
        if (combined_mask & b.byte_mask) != 0 {
            return Err(ReaderError::UnsupportedVersion {
                reason: format!(
                    "{label}: duplicate bit mask 0x{:02x} at bit {i}",
                    b.byte_mask
                ),
            });
        }
        combined_mask |= b.byte_mask;
    }
    if combined_mask != 0xFF {
        return Err(ReaderError::UnsupportedVersion {
            reason: format!("{label}: expected full 8-bit coverage (0xFF), got 0x{combined_mask:02x}"),
        });
    }
    Ok(())
}

fn resolve_player_controller(
    refl: &mut UeReflector<'_>,
    cls_addr: u64,
) -> Result<PlayerControllerOffsets, ReaderError> {
    let props = refl.all_props_map(cls_addr);
    Ok(PlayerControllerOffsets {
        pawn: req_off(&props, "TJPlayerController", "Pawn", 8)?,
        acknowledged_pawn: opt_off(&props, "TJPlayerController", "AcknowledgedPawn", 8),
        player_state: opt_off(&props, "TJPlayerController", "PlayerState", 8),
        player: opt_off(&props, "TJPlayerController", "Player", 8),
        net_connection: opt_off(&props, "TJPlayerController", "NetConnection", 8),
    })
}

fn resolve_crew(refl: &mut UeReflector<'_>, cls_addr: u64) -> Result<CrewOffsets, ReaderError> {
    let props = refl.all_props_map(cls_addr);
    let seat = req_off(&props, "TJCrew", "Seat", 8)?;
    let held = opt_off(&props, "TJCrew", "Held", 8);
    let mut payload_start = seat;
    let mut payload_end = seat + 8;
    if let Some(h) = held {
        payload_start = payload_start.min(h);
        payload_end = payload_end.max(h + 8);
    }
    Ok(CrewOffsets {
        seat,
        held,
        payload_start,
        payload_end,
    })
}

fn resolve_station(
    refl: &mut UeReflector<'_>,
    cls_addr: u64,
) -> Result<StationOffsets, ReaderError> {
    let props = refl.all_props_map(cls_addr);
    let kind = req_off(&props, "TJStation", "Kind", 1)?;
    let index = req_off(&props, "TJStation", "Index", 4)?;
    let state = req_off(&props, "TJStation", "State", 1)?;
    let timer = req_off(&props, "TJStation", "Timer", 4)?;
    let progress = req_off(&props, "TJStation", "Progress", 4)?;
    let occupant = req_off(&props, "TJStation", "Occupant", 8)?;
    let max_read_end = [kind + 1, index + 4, state + 1, timer + 4, progress + 4, occupant + 8]
        .into_iter()
        .max()
        .unwrap();
    Ok(StationOffsets {
        kind,
        index,
        state,
        timer,
        progress,
        occupant,
        max_read_end,
    })
}

fn resolve_hazard(refl: &mut UeReflector<'_>, cls_addr: u64) -> Result<HazardOffsets, ReaderError> {
    let props = refl.all_props_map(cls_addr);
    let kind = req_off(&props, "TJHazard", "Kind", 1)?;
    let level = req_off(&props, "TJHazard", "Level", 4)?;
    let slot = req_off(&props, "TJHazard", "Slot", 4)?;
    let progress = req_off(&props, "TJHazard", "Progress", 4)?;
    let max_read_end = [kind + 1, level + 4, slot + 4, progress + 4]
        .into_iter()
        .max()
        .unwrap();
    Ok(HazardOffsets {
        kind,
        level,
        slot,
        progress,
        max_read_end,
    })
}

fn resolve_passenger(
    refl: &mut UeReflector<'_>,
    cls_addr: u64,
) -> Result<PassengerOffsets, ReaderError> {
    let props = refl.all_props_map(cls_addr);
    let p_state = req_off(&props, "TJPassenger", "PState", 1)?;
    let seat_index = req_off(&props, "TJPassenger", "SeatIndex", 4)?;
    let satisfaction = opt_off(&props, "TJPassenger", "Satisfaction", 4);
    let need = opt_off(&props, "TJPassenger", "Need", 1);
    let b_asleep = opt_bool(&props, "TJPassenger", "bAsleep");

    // Strictly reflected `BeltStroke.bClose` (0x9F8 on CL-58210709).
    let belt_prop = req_prop(&props, "TJPassenger", "BeltStroke", None)?;
    if belt_prop.class_name != "StructProperty"
        || belt_prop.array_dim != 1
        || !(25..=0x4000).contains(&belt_prop.elem_size)
    {
        return Err(ReaderError::UnsupportedVersion {
            reason: format!(
                "TJPassenger::BeltStroke expected StructProperty[1] 25..=0x4000B, got {}[{}] ({}B)",
                belt_prop.class_name, belt_prop.array_dim, belt_prop.elem_size
            ),
        });
    }
    let belt_base = belt_prop.offset_usize()?;
    if !is_canonical_ptr(belt_prop.extra) {
        return Err(ReaderError::UnsupportedVersion {
            reason: "TJPassenger::BeltStroke inner UScriptStruct ptr invalid".into(),
        });
    }
    let belt_fields = refl.all_props_map(belt_prop.extra);
    let b_close_rel = req_bool(&belt_fields, "BeltStroke", "bClose")?;
    if b_close_rel.byte_offset >= belt_prop.elem_size as usize {
        return Err(ReaderError::UnsupportedVersion {
            reason: format!(
                "BeltStroke::bClose offset 0x{:x} >= BeltStroke size {}",
                b_close_rel.byte_offset, belt_prop.elem_size
            ),
        });
    }
    let belt_close = BoolFieldOffset {
        byte_offset: belt_base + b_close_rel.byte_offset,
        byte_mask: b_close_rel.byte_mask,
    };

    let mut payload_start = p_state.min(seat_index).min(belt_close.byte_offset);
    let mut payload_end = (p_state + 1)
        .max(seat_index + 4)
        .max(belt_close.byte_offset + 1);
    if let Some(s) = satisfaction {
        payload_start = payload_start.min(s);
        payload_end = payload_end.max(s + 4);
    }
    if let Some(n) = need {
        payload_start = payload_start.min(n);
        payload_end = payload_end.max(n + 1);
    }
    if let Some(a) = b_asleep {
        payload_start = payload_start.min(a.byte_offset);
        payload_end = payload_end.max(a.byte_offset + 1);
    }

    Ok(PassengerOffsets {
        p_state,
        seat_index,
        satisfaction,
        belt_close,
        need,
        b_asleep,
        payload_start,
        payload_end,
    })
}

fn resolve_item(refl: &mut UeReflector<'_>, cls_addr: u64) -> Result<ItemOffsets, ReaderError> {
    let props = refl.all_props_map(cls_addr);
    let kind = req_off(&props, "TJItem", "Kind", 1)?;
    let charge = req_off(&props, "TJItem", "Charge", 4)?;
    let b_active = req_bool(&props, "TJItem", "bActive")?;
    let holder = req_off(&props, "TJItem", "Holder", 8)?;
    let max_read_end = [kind + 1, charge + 4, b_active.byte_offset + 1, holder + 8]
        .into_iter()
        .max()
        .unwrap();
    Ok(ItemOffsets {
        kind,
        charge,
        b_active,
        holder,
        max_read_end,
    })
}
