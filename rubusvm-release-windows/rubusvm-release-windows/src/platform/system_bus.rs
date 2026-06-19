use super::acpi::{CmosRtc, CMOS_RTC_BASE_ADDRESS, CMOS_RTC_REGION_SIZE};
use super::apic::{
    IoApic, LocalApic, IO_APIC_BASE_ADDRESS, IO_APIC_REGION_SIZE, LAPIC_BASE_ADDRESS,
    LAPIC_REGION_SIZE,
};
use super::gpr_bank::{RegisterBank, RegisterIndex};
use super::idt::{read_idt_gate_descriptor, IdtGateDescriptor};
use super::memory_map::MemoryMap;
use super::pci::{
    PciBarChange, PciBus, PCI_CONFIG_ADDRESS_PORT, PCI_CONFIG_DATA_PORT, PCI_ECAM_BASE_ADDRESS,
    PCI_ECAM_REGION_SIZE,
};
use super::ram_storage::RamStorage;
use super::segmentation::{read_segment_descriptor, validate_segment_access, SegmentDescriptor};
use std::convert::TryFrom;
use std::sync::{Arc, Mutex};

const QWORD_SIZE: u64 = 8;
const PE_BIT: u64 = 1;
const PG_BIT: u64 = 1_u64 << 31;
const PRESENT_BIT: u64 = 1;
const READ_WRITE_BIT: u64 = 1_u64 << 1;
const USER_SUPERVISOR_BIT: u64 = 1_u64 << 2;
const NX_BIT: u64 = 1_u64 << 63;
const PAGE_OFFSET_MASK: u64 = 0xFFF;
const ENTRY_FRAME_MASK: u64 = 0x000F_FFFF_FFFF_F000;
const PAGE_FAULT_VECTOR: u8 = 14;
const TSS_RSP0_OFFSET: u64 = 4;
const TSS_RSP1_OFFSET: u64 = 12;
const TSS_RSP2_OFFSET: u64 = 20;
const TSS_IST1_OFFSET: u64 = 36;
const TSS_INTERRUPT_TARGET_CPL_OFFSET: u64 = 28;
const TLB_SIZE: usize = 16;
const CACHE_LINE_SIZE: u64 = 64;
const L1_CACHE_SIZE: usize = 32 * 1024;
const L2_CACHE_SIZE: usize = 256 * 1024;
const L3_CACHE_SIZE: usize = 2 * 1024 * 1024;
const L1_LINES: usize = L1_CACHE_SIZE / CACHE_LINE_SIZE as usize;
const L2_LINES: usize = L2_CACHE_SIZE / CACHE_LINE_SIZE as usize;
const L3_LINES: usize = L3_CACHE_SIZE / CACHE_LINE_SIZE as usize;
const GENERAL_PROTECTION_VECTOR: u8 = 13;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TlbEntry {
    pub virtual_page: u64,
    pub physical_page: u64,
    pub present: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TlbStats {
    pub hits: u64,
    pub misses: u64,
    pub invalidations: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccessKind {
    Fetch,
    Read,
    Write,
    StackRead,
    StackWrite,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoryType {
    WriteBack,
    Uncacheable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct MtrrRange {
    base: u64,
    size: u64,
    memory_type: MemoryType,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CacheStats {
    pub l1_hits: u64,
    pub l2_hits: u64,
    pub l3_hits: u64,
    pub cache_misses: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct CacheLine {
    valid: bool,
    tag: u64,
}

impl CacheLine {
    fn new() -> Self {
        Self {
            valid: false,
            tag: 0,
        }
    }

    fn contains(&self, line_addr: u64) -> bool {
        self.valid && self.tag == line_addr
    }

    fn insert(&mut self, line_addr: u64) {
        self.valid = true;
        self.tag = line_addr;
    }
}

pub struct SystemBus {
    pub(crate) memory_map: MemoryMap,
    pci_config_address: u32,
    pci_bus: Option<PciBus>,
    local_apic: Arc<Mutex<LocalApic>>,
    io_apic: Arc<Mutex<IoApic>>,
    cmos_rtc: Arc<Mutex<CmosRtc>>,
    tlb: [TlbEntry; TLB_SIZE],
    tlb_rr: usize,
    tlb_hits: u64,
    tlb_misses: u64,
    tlb_invalidations: u64,
    l1_cache: Vec<CacheLine>,
    l2_cache: Vec<CacheLine>,
    l3_cache: Vec<CacheLine>,
    l1_hits: u64,
    l2_hits: u64,
    l3_hits: u64,
    cache_misses: u64,
    mtrr: Vec<MtrrRange>,
}

impl SystemBus {
    pub fn new() -> Self {
        Self::with_memory_map(MemoryMap::new(RamStorage::new()))
    }

    pub fn with_memory_map(memory_map: MemoryMap) -> Self {
        Self::with_memory_map_and_local_apic(memory_map, Arc::new(Mutex::new(LocalApic::new())))
    }

    pub fn with_memory_map_and_local_apic(
        memory_map: MemoryMap,
        local_apic: Arc<Mutex<LocalApic>>,
    ) -> Self {
        let io_apic = Arc::new(Mutex::new(IoApic::new()));
        let cmos_rtc = Arc::new(Mutex::new(CmosRtc::new()));

        Self {
            memory_map,
            pci_config_address: 0,
            pci_bus: None,
            local_apic,
            io_apic,
            cmos_rtc,
            tlb: [TlbEntry {
                virtual_page: 0,
                physical_page: 0,
                present: false,
            }; TLB_SIZE],
            tlb_rr: 0,
            tlb_hits: 0,
            tlb_misses: 0,
            tlb_invalidations: 0,
            l1_cache: vec![CacheLine::new(); L1_LINES],
            l2_cache: vec![CacheLine::new(); L2_LINES],
            l3_cache: vec![CacheLine::new(); L3_LINES],
            l1_hits: 0,
            l2_hits: 0,
            l3_hits: 0,
            cache_misses: 0,
            mtrr: Vec::new(),
        }
    }

    pub fn with_ram(ram: RamStorage) -> Self {
        Self::with_memory_map(MemoryMap::new(ram))
    }

    pub fn len(&self) -> usize {
        self.memory_map.len()
    }

    pub fn set_pci_bus(&mut self, pci_bus: PciBus) {
        self.pci_bus = Some(pci_bus);
    }

    pub fn set_local_apic(&mut self, local_apic: Arc<Mutex<LocalApic>>) {
        self.local_apic = local_apic;
    }

    pub fn local_apic_arc(&self) -> Arc<Mutex<LocalApic>> {
        self.local_apic.clone()
    }

    pub fn memory_map_mut(&mut self) -> &mut MemoryMap {
        &mut self.memory_map
    }

    pub fn pci_bus_mut(&mut self) -> &mut PciBus {
        self.pci_bus.as_mut().expect("PCI bus is not initialized")
    }

    pub fn trigger_pci_msi(&mut self, device_index: usize) -> Result<(), String> {
        self.pci_bus_mut().trigger_msi(device_index)
    }

    pub fn set_io_apic_redirection(
        &mut self,
        irq: u8,
        vector: u8,
        masked: bool,
    ) -> Result<(), String> {
        self.io_apic
            .lock()
            .map_err(|_| "failed to lock IO-APIC".to_string())?
            .set_redirection_entry(irq, vector, masked)
    }

    pub fn io_apic_redirection(
        &self,
        irq: u8,
    ) -> Option<crate::platform::apic::IoApicRedirectionEntry> {
        self.io_apic
            .lock()
            .map_err(|_| "failed to lock IO-APIC".to_string())
            .ok()
            .and_then(|apic| apic.redirection_entry(irq))
    }

    pub fn deliver_io_apic_irq(&mut self, irq: u8) -> Result<Option<u8>, String> {
        let Some(vector) = self
            .io_apic
            .lock()
            .map_err(|_| "failed to lock IO-APIC".to_string())?
            .deliver_irq(irq)
        else {
            return Ok(None);
        };

        self.local_apic
            .lock()
            .map_err(|_| "failed to lock local APIC".to_string())?
            .deliver(vector);
        Ok(Some(vector))
    }

    pub fn tlb_stats(&self) -> TlbStats {
        TlbStats {
            hits: self.tlb_hits,
            misses: self.tlb_misses,
            invalidations: self.tlb_invalidations,
        }
    }

    pub fn cache_stats(&self) -> CacheStats {
        CacheStats {
            l1_hits: self.l1_hits,
            l2_hits: self.l2_hits,
            l3_hits: self.l3_hits,
            cache_misses: self.cache_misses,
        }
    }

    pub fn register_mtrr_range(
        &mut self,
        base: u64,
        size: u64,
        memory_type: MemoryType,
    ) -> Result<(), String> {
        base.checked_add(size)
            .ok_or_else(|| format!("MTRR range overflow: base={base}, size={size}"))?;
        self.mtrr.push(MtrrRange {
            base,
            size,
            memory_type,
        });
        Ok(())
    }

    fn memory_type(&self, addr: u64) -> MemoryType {
        self.mtrr
            .iter()
            .rev()
            .find(|range| addr >= range.base && addr < range.base + range.size)
            .map(|range| range.memory_type)
            .unwrap_or(MemoryType::WriteBack)
    }

    pub fn invalidate_tlb_page(&mut self, virtual_page: u64) {
        for entry in &mut self.tlb {
            if entry.virtual_page == virtual_page {
                entry.present = false;
            }
        }

        self.tlb_invalidations += 1;
    }

    pub fn invalidate_all_tlb(&mut self) {
        for entry in &mut self.tlb {
            entry.present = false;
        }

        self.tlb_invalidations += 1;
    }

    pub fn read_bytes(
        &mut self,
        addr: u64,
        len: usize,
        regs: &mut RegisterBank,
        cpl: u8,
    ) -> Result<Vec<u8>, String> {
        if len == 0 {
            return Ok(Vec::new());
        }

        let byte_len =
            u64::try_from(len).map_err(|_| format!("byte access size overflow: len={len}"))?;
        let mut bytes = Vec::with_capacity(len);

        for offset in 0..byte_len {
            let logical_addr = addr.checked_add(offset).ok_or_else(|| {
                format!("byte access offset overflow: addr={addr}, offset={offset}")
            })?;
            let physical_addr =
                self.translate_addr_sized(logical_addr, regs, cpl, AccessKind::Fetch, 1)?;
            bytes.push(self.memory_map.read_byte(physical_addr)?);
        }

        Ok(bytes)
    }

    pub fn read_qword(
        &mut self,
        addr: u64,
        regs: &mut RegisterBank,
        cpl: u8,
    ) -> Result<u64, String> {
        let physical_addr =
            self.translate_addr_sized(addr, regs, cpl, AccessKind::Read, QWORD_SIZE)?;
        self.read_qword_raw(physical_addr)
    }

    pub fn write_qword(
        &mut self,
        addr: u64,
        value: u64,
        regs: &mut RegisterBank,
        cpl: u8,
    ) -> Result<(), String> {
        self.write_qword_with_segment(addr, value, regs, cpl, RegisterIndex::Ds)
    }

    pub fn write_qword_with_segment(
        &mut self,
        addr: u64,
        value: u64,
        regs: &mut RegisterBank,
        cpl: u8,
        segment: RegisterIndex,
    ) -> Result<(), String> {
        let physical_addr = self.translate_addr_sized_with_segment(
            addr,
            regs,
            cpl,
            AccessKind::Write,
            QWORD_SIZE,
            segment,
        )?;
        self.write_qword_raw(physical_addr, value)
    }

    pub fn read_qword_with_segment(
        &mut self,
        addr: u64,
        regs: &mut RegisterBank,
        cpl: u8,
        segment: RegisterIndex,
    ) -> Result<u64, String> {
        let physical_addr = self.translate_addr_sized_with_segment(
            addr,
            regs,
            cpl,
            AccessKind::Read,
            QWORD_SIZE,
            segment,
        )?;
        self.read_qword_raw(physical_addr)
    }

    pub fn read_qword_raw(&mut self, addr: u64) -> Result<u64, String> {
        if addr == u64::from(PCI_CONFIG_ADDRESS_PORT) {
            return Ok(u64::from(self.pci_config_address));
        }

        if addr == u64::from(PCI_CONFIG_DATA_PORT) {
            let value = match &self.pci_bus {
                Some(pci_bus) => pci_bus.read_config_u32(self.pci_config_address)?,
                None => 0xFFFF_FFFF,
            };
            return Ok(u64::from(value));
        }

        if addr >= LAPIC_BASE_ADDRESS && addr < LAPIC_BASE_ADDRESS + LAPIC_REGION_SIZE {
            return Ok(self
                .local_apic
                .lock()
                .map_err(|_| "failed to lock local APIC".to_string())?
                .read(addr - LAPIC_BASE_ADDRESS));
        }

        if addr >= IO_APIC_BASE_ADDRESS && addr < IO_APIC_BASE_ADDRESS + IO_APIC_REGION_SIZE {
            return Ok(self
                .io_apic
                .lock()
                .map_err(|_| "failed to lock IO-APIC".to_string())?
                .read(addr - IO_APIC_BASE_ADDRESS));
        }

        if addr >= CMOS_RTC_BASE_ADDRESS && addr < CMOS_RTC_BASE_ADDRESS + CMOS_RTC_REGION_SIZE {
            return Ok(self
                .cmos_rtc
                .lock()
                .map_err(|_| "failed to lock CMOS RTC".to_string())?
                .read(addr - CMOS_RTC_BASE_ADDRESS));
        }

        if addr >= PCI_ECAM_BASE_ADDRESS && addr < PCI_ECAM_BASE_ADDRESS + PCI_ECAM_REGION_SIZE {
            return Ok(u64::from(match &self.pci_bus {
                Some(pci_bus) => pci_bus.read_ecam_u32(addr)?,
                None => 0xFFFF_FFFF,
            }));
        }

        if self.memory_type(addr) == MemoryType::Uncacheable {
            self.cache_misses = self.cache_misses.saturating_add(1);
            return self.memory_map.read_qword(addr);
        }

        let line_addr = addr & !(CACHE_LINE_SIZE - 1);
        let l1_index = cache_index(line_addr, L1_LINES);
        let l2_index = cache_index(line_addr, L2_LINES);
        let l3_index = cache_index(line_addr, L3_LINES);

        if self.l1_cache[l1_index].contains(line_addr) {
            let stats = CacheStats {
                l1_hits: self.l1_hits + 1,
                ..self.cache_stats()
            };
            self.apply_cache_stats(stats);
        } else if self.l2_cache[l2_index].contains(line_addr) {
            let stats = CacheStats {
                l2_hits: self.l2_hits + 1,
                l1_hits: self.l1_hits + 1,
                ..self.cache_stats()
            };
            self.apply_cache_stats(stats);
            self.l1_cache[l1_index].insert(line_addr);
        } else if self.l3_cache[l3_index].contains(line_addr) {
            let stats = CacheStats {
                l3_hits: self.l3_hits + 1,
                l1_hits: self.l1_hits + 1,
                ..self.cache_stats()
            };
            self.apply_cache_stats(stats);
            self.l2_cache[l2_index].insert(line_addr);
            self.l1_cache[l1_index].insert(line_addr);
        } else {
            let stats = CacheStats {
                cache_misses: self.cache_misses + 1,
                l1_hits: self.l1_hits + 1,
                ..self.cache_stats()
            };
            self.apply_cache_stats(stats);
            self.l3_cache[l3_index].insert(line_addr);
            self.l2_cache[l2_index].insert(line_addr);
            self.l1_cache[l1_index].insert(line_addr);
        }

        self.memory_map.read_qword(addr)
    }

    pub fn write_qword_raw(&mut self, addr: u64, value: u64) -> Result<(), String> {
        if addr == u64::from(PCI_CONFIG_ADDRESS_PORT) {
            self.pci_config_address = (value & 0xFFFF_FFFF) as u32;
            return Ok(());
        }

        if addr == u64::from(PCI_CONFIG_DATA_PORT) {
            let change = match &mut self.pci_bus {
                Some(pci_bus) => pci_bus.write_config_u32(self.pci_config_address, value as u32)?,
                None => None,
            };
            self.apply_pci_bar_change(change);
            return Ok(());
        }

        if addr >= LAPIC_BASE_ADDRESS && addr < LAPIC_BASE_ADDRESS + LAPIC_REGION_SIZE {
            self.local_apic
                .lock()
                .map_err(|_| "failed to lock local APIC".to_string())?
                .write(addr - LAPIC_BASE_ADDRESS, value);
            return Ok(());
        }

        if addr >= IO_APIC_BASE_ADDRESS && addr < IO_APIC_BASE_ADDRESS + IO_APIC_REGION_SIZE {
            self.io_apic
                .lock()
                .map_err(|_| "failed to lock IO-APIC".to_string())?
                .write(addr - IO_APIC_BASE_ADDRESS, value);
            return Ok(());
        }

        if addr >= CMOS_RTC_BASE_ADDRESS && addr < CMOS_RTC_BASE_ADDRESS + CMOS_RTC_REGION_SIZE {
            self.cmos_rtc
                .lock()
                .map_err(|_| "failed to lock CMOS RTC".to_string())?
                .write(addr - CMOS_RTC_BASE_ADDRESS, value);
            return Ok(());
        }

        if addr >= PCI_ECAM_BASE_ADDRESS && addr < PCI_ECAM_BASE_ADDRESS + PCI_ECAM_REGION_SIZE {
            let change = match &mut self.pci_bus {
                Some(pci_bus) => pci_bus.write_ecam_u32(addr, value as u32)?,
                None => None,
            };
            self.apply_pci_bar_change(change);
            return Ok(());
        }

        if self.memory_type(addr) == MemoryType::Uncacheable {
            self.cache_misses = self.cache_misses.saturating_add(1);
        } else {
            self.invalidate_cache_line(addr);
        }
        self.memory_map.write_qword(addr, value)
    }

    pub fn trigger_interrupt(&mut self, vector: u8, regs: &mut RegisterBank) -> Result<(), String> {
        let gate = self.interrupt_gate(vector, regs)?;

        if gate.ist != 0 {
            self.switch_to_ist_stack(regs, gate.ist)?;
        }

        self.push_qword_raw(regs.read(RegisterIndex::Rflags), regs)?;
        self.push_qword_raw(regs.read(RegisterIndex::Rip), regs)?;
        regs.write(RegisterIndex::Rip, gate.offset)
    }

    pub fn switch_to_ring0_stack(&mut self, regs: &mut RegisterBank) -> Result<(), String> {
        self.switch_to_ring_stack(regs, 0)
    }

    pub fn switch_to_ist_stack(&mut self, regs: &mut RegisterBank, ist: u8) -> Result<(), String> {
        if ist == 0 || ist > 7 {
            return Err(format!("invalid IST index: {ist}"));
        }

        let tss = regs.read(RegisterIndex::Tr);
        let ist_offset = TSS_IST1_OFFSET + u64::from(ist - 1) * 8;
        let ist_addr = tss
            .checked_add(ist_offset)
            .ok_or_else(|| format!("TSS IST address overflow: tss={tss}, ist={ist}"))?;
        let target_rsp = self.read_qword_raw(ist_addr)?;
        let old_rsp = regs.read(RegisterIndex::Rsp);

        regs.write(RegisterIndex::Rsp, target_rsp)?;
        self.push_qword_raw(old_rsp, regs)
    }

    pub fn switch_to_ring_stack(
        &mut self,
        regs: &mut RegisterBank,
        target_cpl: u8,
    ) -> Result<(), String> {
        let tss = regs.read(RegisterIndex::Tr);
        let rsp_offset = match target_cpl {
            0 => TSS_RSP0_OFFSET,
            1 => TSS_RSP1_OFFSET,
            2 => TSS_RSP2_OFFSET,
            _ => {
                return Err(format!(
                    "invalid interrupt target CPL: target_cpl={target_cpl}"
                ))
            }
        };
        let rsp_addr = tss
            .checked_add(rsp_offset)
            .ok_or_else(|| format!("TSS RSP address overflow: tss={tss}"))?;
        let target_rsp = self.read_qword_raw(rsp_addr)?;
        let old_rsp = regs.read(RegisterIndex::Rsp);

        regs.write(RegisterIndex::Rsp, target_rsp)?;
        self.push_qword_raw(old_rsp, regs)
    }

    pub fn interrupt_target_cpl(&mut self, regs: &RegisterBank) -> Result<u8, String> {
        let tss = regs.read(RegisterIndex::Tr);
        let target_addr = tss
            .checked_add(TSS_INTERRUPT_TARGET_CPL_OFFSET)
            .ok_or_else(|| format!("TSS target CPL address overflow: tss={tss}"))?;
        let target = self.read_qword_raw(target_addr)? & 0b11;
        Ok(target as u8)
    }

    pub fn interrupt_gate(
        &mut self,
        vector: u8,
        regs: &RegisterBank,
    ) -> Result<IdtGateDescriptor, String> {
        let idtr = regs.read(RegisterIndex::Idtr);
        let gate = read_idt_gate_descriptor(&self.memory_map, idtr, vector)?;
        if !gate.present {
            return Err(format!("IDT gate not present: vector={vector}"));
        }
        Ok(gate)
    }

    pub fn trigger_interrupt_raw(
        &mut self,
        vector: u8,
        regs: &mut RegisterBank,
    ) -> Result<(), String> {
        let rflags = regs.read(RegisterIndex::Rflags);
        let return_rip = regs.read(RegisterIndex::Rip);

        self.push_qword_raw(rflags, regs)?;
        self.push_qword_raw(return_rip, regs)?;

        let idtr = regs.read(RegisterIndex::Idtr);
        let gate = read_idt_gate_descriptor(&self.memory_map, idtr, vector)?;
        regs.write(RegisterIndex::Rip, gate.offset)
    }

    fn apply_pci_bar_change(&mut self, change: Option<PciBarChange>) {
        let Some(change) = change else {
            return;
        };

        if let Some(old_base) = change.old_base {
            self.memory_map.unregister_device(old_base, 4096);
        }

        if let Some(registration) = change.registration {
            self.memory_map.register_device(
                registration.base,
                registration.size,
                registration.device,
            );
        }
    }

    fn apply_cache_stats(&mut self, stats: CacheStats) {
        self.l1_hits = stats.l1_hits;
        self.l2_hits = stats.l2_hits;
        self.l3_hits = stats.l3_hits;
        self.cache_misses = stats.cache_misses;
    }

    fn invalidate_cache_line(&mut self, addr: u64) {
        let line_addr = addr & !(CACHE_LINE_SIZE - 1);
        for cache in [&mut self.l1_cache, &mut self.l2_cache, &mut self.l3_cache] {
            for line in cache.iter_mut() {
                if line.contains(line_addr) {
                    line.valid = false;
                }
            }
        }
    }

    fn segment_register_for_access(&self, access: AccessKind) -> RegisterIndex {
        match access {
            AccessKind::Fetch => RegisterIndex::Cs,
            AccessKind::Read => RegisterIndex::Ds,
            AccessKind::Write => RegisterIndex::Ds,
            AccessKind::StackRead => RegisterIndex::Ss,
            AccessKind::StackWrite => RegisterIndex::Ss,
        }
    }

    fn segment_descriptor_for_register(
        &mut self,
        regs: &RegisterBank,
        segment: RegisterIndex,
    ) -> Result<SegmentDescriptor, String> {
        let selector = (regs.read(segment) & 0xFFFF) as u16;
        let gdtr = regs.read(RegisterIndex::Gdtr);
        read_segment_descriptor(&self.memory_map, gdtr, selector).map_err(|error| {
            if error.contains("General Protection #GP") {
                error
            } else {
                format!("General Protection #GP: {error}")
            }
        })
    }

    fn translate_addr_sized(
        &mut self,
        addr: u64,
        regs: &mut RegisterBank,
        cpl: u8,
        access: AccessKind,
        size: u64,
    ) -> Result<u64, String> {
        let segment = self.segment_register_for_access(access);
        self.translate_addr_sized_with_segment(addr, regs, cpl, access, size, segment)
    }

    fn translate_addr_sized_with_segment(
        &mut self,
        addr: u64,
        regs: &mut RegisterBank,
        cpl: u8,
        access: AccessKind,
        size: u64,
        segment: RegisterIndex,
    ) -> Result<u64, String> {
        let descriptor = self.segment_descriptor_for_register(regs, segment)?;
        if let Err(error) = validate_segment_access(&descriptor, cpl, addr, size) {
            self.raise_general_protection(regs, cpl)?;
            return Err(error);
        }

        let cr0 = regs.read(RegisterIndex::Cr0);

        if (cr0 & PG_BIT) != 0 {
            return self.translate_addr_with_tlb(addr, regs, cpl, access);
        }

        if (cr0 & PE_BIT) == 0 {
            return Ok(addr);
        }

        let gdtr = regs.read(RegisterIndex::Gdtr);
        addr.checked_add(gdtr)
            .ok_or_else(|| format!("protected-mode address overflow: addr={addr}, gdtr={gdtr}"))
    }

    fn translate_addr_with_tlb(
        &mut self,
        addr: u64,
        regs: &mut RegisterBank,
        cpl: u8,
        access: AccessKind,
    ) -> Result<u64, String> {
        let virtual_page = addr & !PAGE_OFFSET_MASK;
        let offset = addr & PAGE_OFFSET_MASK;

        if let Some(physical_page) = self.tlb_lookup(virtual_page) {
            self.tlb_hits += 1;
            return physical_page.checked_add(offset).ok_or_else(|| {
                format!("TLB translation overflow: physical_page={physical_page}, offset={offset}")
            });
        }

        self.tlb_misses += 1;
        let physical_addr = self.page_walk(addr, regs, cpl, access)?;
        let physical_page = physical_addr & !PAGE_OFFSET_MASK;
        self.tlb_insert(virtual_page, physical_page);

        Ok(physical_addr)
    }

    fn page_walk(
        &mut self,
        logical_addr: u64,
        regs: &mut RegisterBank,
        cpl: u8,
        access: AccessKind,
    ) -> Result<u64, String> {
        let pml4_base = regs.read(RegisterIndex::Cr3);
        let pml4_index = page_index(logical_addr, 39);
        let pdpt_index = page_index(logical_addr, 30);
        let pd_index = page_index(logical_addr, 21);
        let pt_index = page_index(logical_addr, 12);
        let offset = logical_addr & PAGE_OFFSET_MASK;

        let pml4_entry_addr = table_entry_addr(pml4_base, pml4_index)?;
        let pml4_entry =
            self.read_page_table_entry(pml4_entry_addr, regs, logical_addr, cpl, access, false)?;
        let pdpt_base = entry_frame_addr(pml4_entry)?;

        let pdpt_entry_addr = table_entry_addr(pdpt_base, pdpt_index)?;
        let pdpt_entry =
            self.read_page_table_entry(pdpt_entry_addr, regs, logical_addr, cpl, access, false)?;
        let pd_base = entry_frame_addr(pdpt_entry)?;

        let pd_entry_addr = table_entry_addr(pd_base, pd_index)?;
        let pd_entry =
            self.read_page_table_entry(pd_entry_addr, regs, logical_addr, cpl, access, false)?;
        let pt_base = entry_frame_addr(pd_entry)?;

        let pt_entry_addr = table_entry_addr(pt_base, pt_index)?;
        let pt_entry =
            self.read_page_table_entry(pt_entry_addr, regs, logical_addr, cpl, access, true)?;
        let frame_base = entry_frame_addr(pt_entry)?;

        frame_base.checked_add(offset).ok_or_else(|| {
            format!("page translation overflow: frame_base={frame_base}, offset={offset}")
        })
    }

    fn tlb_lookup(&self, virtual_page: u64) -> Option<u64> {
        self.tlb
            .iter()
            .find(|entry| entry.present && entry.virtual_page == virtual_page)
            .map(|entry| entry.physical_page)
    }

    fn tlb_insert(&mut self, virtual_page: u64, physical_page: u64) {
        let index = ((virtual_page >> 12) as usize) % TLB_SIZE;
        self.tlb[index] = TlbEntry {
            virtual_page,
            physical_page,
            present: true,
        };
        self.tlb_rr = (self.tlb_rr + 1) % TLB_SIZE;
    }

    fn read_page_table_entry(
        &mut self,
        addr: u64,
        regs: &mut RegisterBank,
        logical_addr: u64,
        cpl: u8,
        access: AccessKind,
        final_entry: bool,
    ) -> Result<u64, String> {
        let entry = self.read_qword_raw(addr)?;
        self.validate_page_entry(entry, regs, logical_addr, cpl, access, final_entry)?;
        Ok(entry)
    }

    fn validate_page_entry(
        &mut self,
        entry: u64,
        regs: &mut RegisterBank,
        logical_addr: u64,
        cpl: u8,
        access: AccessKind,
        final_entry: bool,
    ) -> Result<(), String> {
        if (entry & PRESENT_BIT) == 0 {
            self.raise_page_fault(logical_addr, regs, cpl)?;
            return Err(format!("Page Fault at address {:#X}", logical_addr));
        }

        if cpl == 3 && (entry & USER_SUPERVISOR_BIT) == 0 {
            self.raise_page_fault(logical_addr, regs, cpl)?;
            return Err(format!("Page Fault at address {:#X}", logical_addr));
        }

        if access == AccessKind::Write && (entry & READ_WRITE_BIT) == 0 {
            self.raise_page_fault(logical_addr, regs, cpl)?;
            return Err(format!("Page Fault at address {:#X}", logical_addr));
        }

        if final_entry && access == AccessKind::Fetch && (entry & NX_BIT) != 0 {
            self.raise_page_fault(logical_addr, regs, cpl)?;
            return Err(format!("Page Fault at address {:#X}", logical_addr));
        }

        Ok(())
    }

    fn raise_page_fault(
        &mut self,
        logical_addr: u64,
        regs: &mut RegisterBank,
        cpl: u8,
    ) -> Result<(), String> {
        regs.write(RegisterIndex::Cr2, logical_addr)?;

        if cpl == 3 {
            self.switch_to_ring0_stack(regs)?;
        }

        self.trigger_interrupt(PAGE_FAULT_VECTOR, regs)
    }

    fn raise_general_protection(&mut self, regs: &mut RegisterBank, cpl: u8) -> Result<(), String> {
        let target_cpl = self.interrupt_target_cpl(regs)?;
        if cpl > target_cpl {
            self.switch_to_ring_stack(regs, target_cpl)?;
        }

        self.trigger_interrupt(GENERAL_PROTECTION_VECTOR, regs)
    }

    fn push_qword_raw(&mut self, value: u64, regs: &mut RegisterBank) -> Result<(), String> {
        let rsp = regs.read(RegisterIndex::Rsp);
        let new_rsp = rsp
            .checked_sub(QWORD_SIZE)
            .ok_or_else(|| format!("stack underflow: rsp={rsp}"))?;
        let stack_end = self.memory_map.len() as u64;

        if new_rsp
            .checked_add(QWORD_SIZE)
            .map_or(true, |end| end > stack_end)
        {
            return Err(format!(
                "stack write out of bounds: addr={new_rsp}, size={QWORD_SIZE}, memory_len={stack_end}"
            ));
        }

        regs.write(RegisterIndex::Rsp, new_rsp)?;
        self.write_qword_raw(new_rsp, value)
    }
}

impl Default for SystemBus {
    fn default() -> Self {
        Self::new()
    }
}

fn cache_index(line_addr: u64, line_count: usize) -> usize {
    ((line_addr / CACHE_LINE_SIZE) as usize) % line_count
}

fn page_index(addr: u64, shift: u32) -> u64 {
    (addr >> shift) & 0x1FF
}

fn table_entry_addr(table_base: u64, index: u64) -> Result<u64, String> {
    let offset = index
        .checked_mul(QWORD_SIZE)
        .ok_or_else(|| format!("page-table entry offset overflow: index={index}"))?;

    table_base.checked_add(offset).ok_or_else(|| {
        format!("page-table entry address overflow: base={table_base}, offset={offset}")
    })
}

fn entry_frame_addr(entry: u64) -> Result<u64, String> {
    Ok(entry & ENTRY_FRAME_MASK)
}
