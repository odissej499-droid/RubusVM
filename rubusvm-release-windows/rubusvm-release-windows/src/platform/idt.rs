use crate::platform::memory_map::MemoryMap;

const GATE_INTERRUPT: u8 = 0xE;
const GATE_TRAP: u8 = 0xF;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IdtGateDescriptor {
    pub offset: u64,
    pub selector: u16,
    pub ist: u8,
    pub dpl: u8,
    pub present: bool,
    pub interrupt: bool,
}

pub fn read_idt_gate_descriptor(
    memory_map: &MemoryMap,
    idtr: u64,
    vector: u8,
) -> Result<IdtGateDescriptor, String> {
    let entry_addr = idtr
        .checked_add(u64::from(vector) * 16)
        .ok_or_else(|| format!("IDT gate address overflow: idtr={idtr}, vector={vector}"))?;
    let raw = memory_map
        .read_qword(entry_addr)
        .map_err(|error| format!("failed to read IDT gate low qword: {error}"))?;
    let raw_high = memory_map
        .read_qword(entry_addr + 8)
        .map_err(|error| format!("failed to read IDT gate high qword: {error}"))?;

    decode_gate(raw, raw_high)
}

fn decode_gate(raw: u64, raw_high: u64) -> Result<IdtGateDescriptor, String> {
    let bytes = raw.to_le_bytes();
    let offset_low = u16::from_le_bytes([bytes[0], bytes[1]]) as u64;
    let selector = u16::from_le_bytes([bytes[2], bytes[3]]);
    let ist_and_type = bytes[4];
    let ist = ist_and_type & 0b111;
    let type_attr = bytes[5];
    let offset_mid = u16::from_le_bytes([bytes[6], bytes[7]]) as u64;
    let offset_high = raw_high as u32 as u64;

    let present = (type_attr & 0x80) != 0;
    let dpl = (type_attr >> 5) & 0b11;
    let gate_type = type_attr & 0x0F;
    if gate_type != GATE_INTERRUPT && gate_type != GATE_TRAP {
        return Err(format!("unsupported IDT gate type: 0x{gate_type:02X}"));
    }

    Ok(IdtGateDescriptor {
        offset: offset_low | (offset_mid << 16) | (offset_high << 32),
        selector,
        ist,
        dpl,
        present,
        interrupt: gate_type == GATE_INTERRUPT,
    })
}
