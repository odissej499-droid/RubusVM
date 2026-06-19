use crate::platform::memory_map::MemoryMap;

const PRESENT_BIT: u64 = 1_u64 << 7;
const DPL_SHIFT: u32 = 5;
const DPL_MASK: u64 = 0b11 << DPL_SHIFT;
const CODE_BIT: u64 = 1_u64 << 3;
const WRITABLE_BIT: u64 = 1_u64 << 1;
const BASE_LOW_MASK: u64 = 0x00FF_FFFF;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SegmentDescriptor {
    pub selector: u16,
    pub base: u64,
    pub limit: u64,
    pub dpl: u8,
    pub present: bool,
    pub code: bool,
    pub writable: bool,
    pub granularity: bool,
}

impl SegmentDescriptor {
    pub fn null(selector: u16) -> Self {
        Self {
            selector,
            base: 0,
            limit: 0,
            dpl: 0,
            present: false,
            code: false,
            writable: false,
            granularity: false,
        }
    }

    pub fn code(selector: u16, dpl: u8) -> Self {
        Self {
            selector,
            base: 0,
            limit: u64::MAX,
            dpl,
            present: true,
            code: true,
            writable: false,
            granularity: true,
        }
    }

    pub fn data(selector: u16, dpl: u8) -> Self {
        Self {
            selector,
            base: 0,
            limit: u64::MAX,
            dpl,
            present: true,
            code: false,
            writable: true,
            granularity: true,
        }
    }
}

pub fn read_segment_descriptor(
    memory_map: &MemoryMap,
    gdtr: u64,
    selector: u16,
) -> Result<SegmentDescriptor, String> {
    if selector == 0 {
        return Ok(SegmentDescriptor::null(selector));
    }

    let index = u64::from(selector >> 3);
    let descriptor_addr = gdtr.checked_add(index * 8).ok_or_else(|| {
        format!("GDT descriptor address overflow: gdtr={gdtr}, selector={selector}")
    })?;
    let raw = memory_map
        .read_qword(descriptor_addr)
        .map_err(|error| format!("failed to read GDT descriptor: {error}"))?;

    Ok(decode_descriptor(selector, raw))
}

pub fn validate_segment_access(
    descriptor: &SegmentDescriptor,
    cpl: u8,
    addr: u64,
    size: u64,
) -> Result<(), String> {
    if !descriptor.present {
        return Err(format!(
            "General Protection #GP: non-present segment selector=0x{:04X}",
            descriptor.selector
        ));
    }

    if cpl > descriptor.dpl {
        return Err(format!(
            "General Protection #GP: CPL {cpl} cannot access DPL {} segment selector=0x{:04X}",
            descriptor.dpl, descriptor.selector
        ));
    }

    let end = addr
        .checked_add(size)
        .ok_or_else(|| format!("segment access overflow: addr={addr}, size={size}"))?;
    let descriptor_limit = if descriptor.granularity && descriptor.limit == 0xFFFFF {
        0xFFFF_FFFF_FFFF
    } else {
        descriptor.limit
    };
    let segment_end = descriptor
        .base
        .checked_add(descriptor_limit)
        .ok_or_else(|| {
            format!(
                "segment limit overflow: base={}, limit={}",
                descriptor.base, descriptor.limit
            )
        })?;

    if addr < descriptor.base || end > segment_end {
        return Err(format!(
            "General Protection #GP: segment limit exceeded addr=0x{addr:X}, size={size}, selector=0x{:04X}",
            descriptor.selector
        ));
    }

    Ok(())
}

fn decode_descriptor(selector: u16, raw: u64) -> SegmentDescriptor {
    let bytes = raw.to_le_bytes();
    let limit_low = u16::from_le_bytes([bytes[0], bytes[1]]) as u64;
    let base_low =
        (u32::from_le_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]) as u64) & BASE_LOW_MASK;
    let access = bytes[5] as u64;
    let limit_high = (bytes[6] & 0x0F) as u64;
    let base_high = bytes[7] as u64;

    let present = (access & PRESENT_BIT) != 0;
    let dpl = ((access & DPL_MASK) >> DPL_SHIFT) as u8;
    let system = (access & (1_u64 << 4)) == 0;
    let code = (access & CODE_BIT) != 0;
    let writable = (access & WRITABLE_BIT) != 0;

    let granularity = (bytes[6] & 0x80) != 0;

    let limit = (limit_high << 16) | limit_low;
    let base = base_low | (base_high << 24);

    SegmentDescriptor {
        selector,
        base,
        limit,
        dpl,
        present,
        code,
        writable: if system { writable } else { false },
        granularity,
    }
}
