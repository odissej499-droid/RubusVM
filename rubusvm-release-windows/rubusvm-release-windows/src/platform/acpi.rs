use super::device::MmioDevice;
use std::io::{self, Write};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

pub const ACPI_RSDP_ADDRESS: u64 = 0x000F_0000;
pub const ACPI_XSDT_ADDRESS: u64 = 0x000F_1000;
pub const ACPI_FADT_ADDRESS: u64 = 0x000F_2000;
pub const ACPI_MADT_ADDRESS: u64 = 0x000F_3000;
pub const ACPI_DMAR_ADDRESS: u64 = 0x000F_4000;
pub const CMOS_RTC_BASE_ADDRESS: u64 = 0x70;
pub const CMOS_RTC_REGION_SIZE: u64 = 0x80;

const RSDP_SIGNATURE: &[u8; 8] = b"RSD PTR ";
const XSDT_SIGNATURE: &[u8; 4] = b"XSDT";
const FADT_SIGNATURE: &[u8; 4] = b"FADT";
const MADT_SIGNATURE: &[u8; 4] = b"APIC";
const DMAR_SIGNATURE: &[u8; 4] = b"DMAR";
const OEM_ID: &[u8; 6] = b"LKGRVM";

#[derive(Clone, Debug)]
pub struct CmosRtc {
    index: u8,
    seconds: u8,
    minutes: u8,
    hours: u8,
}

impl CmosRtc {
    pub fn new() -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let total_seconds = now.as_secs();
        let seconds = (total_seconds % 60) as u8;
        let total_minutes = total_seconds / 60;
        let minutes = (total_minutes % 60) as u8;
        let hours = ((total_minutes / 60) % 24) as u8;

        Self {
            index: 0,
            seconds: to_bcd(seconds),
            minutes: to_bcd(minutes),
            hours: to_bcd(hours),
        }
    }

    pub fn read_time(&self) -> (u8, u8, u8) {
        (self.hours, self.minutes, self.seconds)
    }

    pub fn read(&self, offset: u64) -> u64 {
        match offset {
            0 => u64::from(self.seconds),
            2 => u64::from(self.minutes),
            4 => u64::from(self.hours),
            _ => 0,
        }
    }

    pub fn write(&mut self, offset: u64, value: u64) {
        match offset {
            0 => self.index = (value & 0x7F) as u8,
            1 => match self.index {
                0 => self.seconds = (value & 0x7F) as u8,
                2 => self.minutes = (value & 0x7F) as u8,
                4 => self.hours = (value & 0x3F) as u8,
                _ => {}
            },
            _ => {}
        }
    }
}

impl Default for CmosRtc {
    fn default() -> Self {
        Self::new()
    }
}

impl MmioDevice for CmosRtc {
    fn read(&self, offset: u64) -> u64 {
        CmosRtc::read(self, offset)
    }

    fn write(&mut self, offset: u64, value: u64) {
        CmosRtc::write(self, offset, value);
    }
}

impl MmioDevice for Arc<Mutex<CmosRtc>> {
    fn read(&self, offset: u64) -> u64 {
        self.lock().expect("failed to lock CMOS RTC").read(offset)
    }

    fn write(&mut self, offset: u64, value: u64) {
        self.lock()
            .expect("failed to lock CMOS RTC")
            .write(offset, value);
    }
}

pub struct AcpiTables {
    pub rsdp: u64,
    pub xsdt: u64,
    pub fadt: u64,
    pub madt: u64,
    pub dmar: u64,
}

pub fn generate_acpi_tables(
    memory_map: &mut crate::platform::memory_map::MemoryMap,
    lapic_base: u32,
    lapic_id: u8,
    ioapic_base: u32,
    ioapic_id: u8,
) -> AcpiTables {
    let tables = AcpiTables {
        rsdp: ACPI_RSDP_ADDRESS,
        xsdt: ACPI_XSDT_ADDRESS,
        fadt: ACPI_FADT_ADDRESS,
        madt: ACPI_MADT_ADDRESS,
        dmar: ACPI_DMAR_ADDRESS,
    };

    write_rsdp(memory_map, &tables);
    write_xsdt(memory_map, &tables);
    write_fadt(memory_map, &tables);
    write_madt(
        memory_map,
        &tables,
        lapic_base,
        lapic_id,
        ioapic_base,
        ioapic_id,
    );
    write_dmar(memory_map, &tables);

    tables
}

fn write_rsdp(memory_map: &mut crate::platform::memory_map::MemoryMap, tables: &AcpiTables) {
    write_bytes(memory_map, tables.rsdp, RSDP_SIGNATURE);
    write_u8(memory_map, tables.rsdp + 8, 2);
    write_bytes(memory_map, tables.rsdp + 9, OEM_ID);
    write_u8(memory_map, tables.rsdp + 15, 0);
    write_u32_le(memory_map, tables.rsdp + 16, 0);
    write_u32_le(memory_map, tables.rsdp + 20, 36);
    write_u64_le(memory_map, tables.rsdp + 24, tables.xsdt);
    write_u8(memory_map, tables.rsdp + 32, 0);
    write_bytes(memory_map, tables.rsdp + 33, &[0, 0, 0]);
}

fn write_xsdt(memory_map: &mut crate::platform::memory_map::MemoryMap, tables: &AcpiTables) {
    write_header(memory_map, tables.xsdt, XSDT_SIGNATURE, 36 + 3 * 8);
    write_u64_le(memory_map, tables.xsdt + 36, tables.fadt);
    write_u64_le(memory_map, tables.xsdt + 44, tables.madt);
    write_u64_le(memory_map, tables.xsdt + 52, tables.dmar);
}

fn write_fadt(memory_map: &mut crate::platform::memory_map::MemoryMap, tables: &AcpiTables) {
    write_header(memory_map, tables.fadt, FADT_SIGNATURE, 116);
}

fn write_madt(
    memory_map: &mut crate::platform::memory_map::MemoryMap,
    tables: &AcpiTables,
    lapic_base: u32,
    lapic_id: u8,
    ioapic_base: u32,
    ioapic_id: u8,
) {
    let length = 44 + 8 + 12;
    write_header(memory_map, tables.madt, MADT_SIGNATURE, length);
    write_u32_le(memory_map, tables.madt + 36, lapic_base);
    write_u32_le(memory_map, tables.madt + 40, 0);

    let lapic_offset = tables.madt + 44;
    write_u8(memory_map, lapic_offset, 0);
    write_u8(memory_map, lapic_offset + 1, 8);
    write_u8(memory_map, lapic_offset + 2, lapic_id);
    write_u8(memory_map, lapic_offset + 3, 0);

    let ioapic_offset = tables.madt + 52;
    write_u8(memory_map, ioapic_offset, 1);
    write_u8(memory_map, ioapic_offset + 1, 12);
    write_u8(memory_map, ioapic_offset + 2, ioapic_id);
    write_u8(memory_map, ioapic_offset + 3, 0);
    write_u32_le(memory_map, ioapic_offset + 4, ioapic_base);
    write_u32_le(memory_map, ioapic_offset + 8, 0);
}

fn write_dmar(memory_map: &mut crate::platform::memory_map::MemoryMap, tables: &AcpiTables) {
    let length = 44 + 16;
    write_header(memory_map, tables.dmar, DMAR_SIGNATURE, length);
    write_u8(memory_map, tables.dmar + 36, 1);
    write_bytes(memory_map, tables.dmar + 37, &[0, 0, 0, 0, 0, 0, 0]);
    write_u16_le(memory_map, tables.dmar + 44, 1);
    write_u16_le(memory_map, tables.dmar + 46, 16);
    write_u32_le(memory_map, tables.dmar + 48, 0);
    write_u64_le(memory_map, tables.dmar + 52, 0xFED9_0000);
}

fn write_header(
    memory_map: &mut crate::platform::memory_map::MemoryMap,
    address: u64,
    signature: &[u8; 4],
    length: u32,
) {
    write_bytes(memory_map, address, signature);
    write_u32_le(memory_map, address + 4, length);
    write_u8(memory_map, address + 8, 1);
    let checksum_offset = address + 9;
    write_u8(memory_map, checksum_offset, 0);
    write_bytes(memory_map, address + 10, OEM_ID);
    write_bytes(memory_map, address + 16, b"LKGRACPI");
    write_u32_le(memory_map, address + 24, 1);
    write_u32_le(memory_map, address + 28, 0);
    write_u32_le(memory_map, address + 32, 0);
    write_u32_le(memory_map, address + 36, 0);
}

fn write_bytes(memory_map: &mut crate::platform::memory_map::MemoryMap, addr: u64, bytes: &[u8]) {
    for (offset, byte) in bytes.iter().copied().enumerate() {
        memory_map
            .write_byte(addr + offset as u64, byte)
            .expect("failed to write ACPI table byte");
    }
}

fn write_u8(memory_map: &mut crate::platform::memory_map::MemoryMap, addr: u64, value: u8) {
    memory_map
        .write_byte(addr, value)
        .expect("failed to write ACPI u8");
}

fn write_u16_le(memory_map: &mut crate::platform::memory_map::MemoryMap, addr: u64, value: u16) {
    memory_map
        .write_qword(addr, u64::from(value))
        .expect("failed to write ACPI u16");
}

fn write_u32_le(memory_map: &mut crate::platform::memory_map::MemoryMap, addr: u64, value: u32) {
    memory_map
        .write_qword(addr, u64::from(value))
        .expect("failed to write ACPI u32");
}

fn write_u64_le(memory_map: &mut crate::platform::memory_map::MemoryMap, addr: u64, value: u64) {
    memory_map
        .write_qword(addr, value)
        .expect("failed to write ACPI u64");
}

fn to_bcd(value: u8) -> u8 {
    ((value / 10) << 4) | (value % 10)
}

pub fn print_cmos_time(hours: u8, minutes: u8, seconds: u8) {
    print!(
        "  CMOS RTC: {:02X}:{:02X}:{:02X} BCD",
        hours, minutes, seconds
    );
    io::stdout().flush().expect("failed to flush stdout");
}
