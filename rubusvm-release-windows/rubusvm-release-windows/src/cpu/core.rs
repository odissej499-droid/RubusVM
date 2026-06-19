use crate::cpu::smm::SmmState;
use crate::platform::apic::LocalApic;
use crate::platform::gpr_bank::{RegisterBank, RegisterIndex};
use crate::platform::pci::PciBus;
use crate::platform::pic::Pic;
use crate::platform::system_bus::{SystemBus, TlbStats};
use crate::platform::timer::HardwareTimer;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub const MSR_EFER: u32 = 0xC000_0080;
pub const MSR_STAR: u32 = 0xC000_0081;
pub const MSR_LSTAR: u32 = 0xC000_0082;
pub const MSR_FMASK: u32 = 0xC000_0084;
pub const EFER_SCE: u64 = 1;
pub const EFER_LME: u64 = 1_u64 << 8;
pub const EFER_NXE: u64 = 1_u64 << 11;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugAccess {
    Execute,
    ReadWrite,
    Write,
}

const RAM_SIZE: u64 = 4 * 1024 * 1024;

pub struct CpuCore {
    pub(super) registers: RegisterBank,
    pub(super) bus: SystemBus,
    pub(super) local_apic: Arc<Mutex<LocalApic>>,
    pub(super) halted: bool,
    pub cpl: u8,
    pub(super) smm: SmmState,
    pub(super) external_timer: Option<Arc<Mutex<HardwareTimer>>>,
    pub(super) external_pic: Option<Arc<Mutex<Pic>>>,
    pub(super) external_interrupt_in_flight: bool,
    pub(super) interrupt_return_cpl: Option<u8>,
    pub(super) interrupt_old_rsp: Option<u64>,
    dr: [u64; 4],
    dr6: u64,
    dr7: u64,
    pub(super) msr: HashMap<u32, u64>,
}

impl CpuCore {
    pub fn new(bus: SystemBus, registers: RegisterBank) -> Self {
        let local_apic = bus.local_apic_arc();
        let mut core = Self {
            registers,
            bus,
            local_apic,
            halted: false,
            smm: SmmState::new(),
            cpl: 0,
            external_timer: None,
            external_pic: None,
            external_interrupt_in_flight: false,
            interrupt_return_cpl: None,
            interrupt_old_rsp: None,
            dr: [0; 4],
            dr6: 0,
            dr7: 0,
            msr: HashMap::new(),
        };

        core.registers
            .write(RegisterIndex::Rip, 0)
            .expect("Rip is a valid register index");
        core.registers
            .write(RegisterIndex::Cs, 0x08)
            .expect("Cs is a valid register index");
        core.registers
            .write(RegisterIndex::Ds, 0x10)
            .expect("Ds is a valid register index");
        core.registers
            .write(RegisterIndex::Ss, 0x10)
            .expect("Ss is a valid register index");
        core.registers
            .write(RegisterIndex::Es, 0x10)
            .expect("Es is a valid register index");
        core.registers
            .write(RegisterIndex::Fs, 0x10)
            .expect("Fs is a valid register index");
        core.registers
            .write(RegisterIndex::Gs, 0x10)
            .expect("Gs is a valid register index");
        core.msr.insert(MSR_EFER, 0);
        core.msr.insert(MSR_STAR, 0);
        core.msr.insert(MSR_LSTAR, 0);
        core.msr.insert(MSR_FMASK, 0);

        if core.registers.read(RegisterIndex::Rsp) == 0 {
            core.registers
                .write(RegisterIndex::Rsp, RAM_SIZE)
                .expect("Rsp is a valid register index");
        }

        core
    }

    pub fn registers(&self) -> &RegisterBank {
        &self.registers
    }

    pub fn registers_mut(&mut self) -> &mut RegisterBank {
        &mut self.registers
    }

    pub fn set_rip(&mut self, rip: u64) -> Result<(), String> {
        self.registers.write(RegisterIndex::Rip, rip)
    }

    pub fn set_cpl(&mut self, cpl: u8) {
        self.cpl = cpl & 0b11;
    }

    pub fn pci_bus_mut(&mut self) -> &mut PciBus {
        self.bus.pci_bus_mut()
    }

    pub fn bus_mut(&mut self) -> &mut SystemBus {
        &mut self.bus
    }

    pub fn local_apic_arc_for_firmware(&self) -> Arc<Mutex<LocalApic>> {
        self.local_apic.clone()
    }

    pub fn trigger_pci_msi(&mut self, device_index: usize) -> Result<(), String> {
        self.bus.trigger_pci_msi(device_index)
    }

    pub fn trigger_pci_msix(
        &mut self,
        device_index: usize,
        vector_index: usize,
    ) -> Result<(), String> {
        self.bus
            .pci_bus_mut()
            .trigger_msix(device_index, vector_index)
    }

    pub fn set_io_apic_redirection(
        &mut self,
        irq: u8,
        vector: u8,
        masked: bool,
    ) -> Result<(), String> {
        self.bus.set_io_apic_redirection(irq, vector, masked)
    }

    pub fn io_apic_redirection(
        &self,
        irq: u8,
    ) -> Option<crate::platform::apic::IoApicRedirectionEntry> {
        self.bus.io_apic_redirection(irq)
    }

    pub fn deliver_io_apic_irq(&mut self, irq: u8) -> Result<Option<u8>, String> {
        self.bus.deliver_io_apic_irq(irq)
    }

    pub fn local_apic_pending_count(&self) -> usize {
        self.local_apic
            .lock()
            .map_err(|_| "failed to lock local APIC".to_string())
            .map(|apic| apic.pending_count())
            .unwrap_or(0)
    }

    pub fn take_local_apic_interrupt(&mut self) -> Result<Option<u8>, String> {
        self.local_apic
            .lock()
            .map_err(|_| "failed to lock local APIC".to_string())
            .map(|mut apic| apic.take_interrupt())
    }

    pub fn set_apic_id(&mut self, apic_id: u32) {
        self.local_apic
            .lock()
            .expect("failed to lock local APIC")
            .set_apic_id(apic_id);
    }

    pub fn enable_x2apic(&mut self) {
        self.local_apic
            .lock()
            .expect("failed to lock local APIC")
            .enable_x2apic();
    }

    pub fn read_apic_msr(&self, msr: u32) -> Option<u64> {
        self.local_apic
            .lock()
            .ok()
            .and_then(|apic| apic.read_msr(msr))
    }

    pub fn write_apic_msr(&mut self, msr: u32, value: u64) {
        self.local_apic
            .lock()
            .expect("failed to lock local APIC")
            .write_msr(msr, value);
    }

    pub fn smm_mode(&self) -> bool {
        self.smm.smm_mode()
    }

    pub fn trigger_smi(&mut self, handler_offset: u64) -> crate::cpu::smm::SavedSmmContext {
        let context = self
            .smm
            .enter(&mut self.registers, self.cpl, handler_offset)
            .clone();
        self.cpl = 0;
        context
    }

    pub fn rsm(&mut self) -> Result<(), String> {
        self.smm.exit(&mut self.registers, &mut self.cpl)
    }

    pub fn set_segment_selector(
        &mut self,
        index: RegisterIndex,
        selector: u16,
    ) -> Result<(), String> {
        self.registers.write(index, u64::from(selector))
    }

    pub fn segment_selector(&self, index: RegisterIndex) -> u16 {
        (self.registers.read(index) & 0xFFFF) as u16
    }

    pub fn write_raw_qword(&mut self, addr: u64, value: u64) -> Result<(), String> {
        self.bus.write_qword_raw(addr, value)
    }

    pub fn read_raw_qword(&mut self, addr: u64) -> Result<u64, String> {
        self.bus.read_qword_raw(addr)
    }

    pub fn write_pci_config_address(&mut self, value: u32) -> Result<(), String> {
        self.bus.write_qword_raw(
            u64::from(crate::platform::pci::PCI_CONFIG_ADDRESS_PORT),
            u64::from(value),
        )
    }

    pub fn read_pci_config_data(&mut self) -> Result<u32, String> {
        Ok(self
            .bus
            .read_qword_raw(u64::from(crate::platform::pci::PCI_CONFIG_DATA_PORT))?
            as u32)
    }

    pub fn write_pci_config_data(&mut self, value: u32) -> Result<(), String> {
        self.bus.write_qword_raw(
            u64::from(crate::platform::pci::PCI_CONFIG_DATA_PORT),
            u64::from(value),
        )
    }

    pub fn memory_map_has_device_range(&self, base: u64, size: u64) -> bool {
        self.bus.memory_map.has_device_range(base, size)
    }

    pub fn set_debug_register(&mut self, index: usize, value: u64) -> Result<(), String> {
        match index {
            0..=3 => self.dr[index] = value,
            6 => self.dr6 = value,
            7 => self.dr7 = value,
            _ => return Err(format!("invalid debug register index: {index}")),
        }
        Ok(())
    }

    pub fn debug_register(&self, index: usize) -> Result<u64, String> {
        match index {
            0..=3 => Ok(self.dr[index]),
            6 => Ok(self.dr6),
            7 => Ok(self.dr7),
            _ => Err(format!("invalid debug register index: {index}")),
        }
    }

    pub fn check_debug_breakpoint(&mut self, addr: u64, access: DebugAccess) -> bool {
        let access_code = match access {
            DebugAccess::Execute => 0,
            DebugAccess::Write => 1,
            DebugAccess::ReadWrite => 3,
        };
        let mut hit = None;

        for index in 0..4 {
            let local_enable = (self.dr7 & (1_u64 << (index * 2))) != 0;
            let global_enable = (self.dr7 & (1_u64 << (index * 2 + 1))) != 0;
            if !local_enable && !global_enable {
                continue;
            }

            if self.dr[index] != addr {
                continue;
            }

            let rw_shift = 16 + index * 2;
            let rw = (self.dr7 >> rw_shift) & 0b11;
            let matches = match access_code {
                0 => rw == 0,
                1 => rw == 1 || rw == 3,
                3 => rw == 3,
                _ => false,
            };

            if matches {
                hit = Some(index);
                break;
            }
        }

        if let Some(index) = hit {
            self.dr6 |= 1_u64 << index;
            true
        } else {
            false
        }
    }

    pub fn tlb_stats(&self) -> TlbStats {
        self.bus.tlb_stats()
    }

    pub fn cache_stats(&self) -> crate::platform::system_bus::CacheStats {
        self.bus.cache_stats()
    }

    pub fn register_mtrr_range(
        &mut self,
        base: u64,
        size: u64,
        memory_type: crate::platform::system_bus::MemoryType,
    ) -> Result<(), String> {
        self.bus.register_mtrr_range(base, size, memory_type)
    }

    pub fn read_msr(&self, index: u32) -> Option<u64> {
        self.msr.get(&index).copied()
    }

    pub fn write_msr(&mut self, index: u32, value: u64) {
        self.msr.insert(index, value);
    }

    pub fn efer(&self) -> u64 {
        self.read_msr(MSR_EFER).unwrap_or(0)
    }

    pub fn write_efer(&mut self, value: u64) {
        self.write_msr(MSR_EFER, value);
    }

    pub fn efer_sce_enabled(&self) -> bool {
        (self.efer() & EFER_SCE) != 0
    }

    pub fn set_external_interrupts(
        &mut self,
        timer: Arc<Mutex<HardwareTimer>>,
        pic: Arc<Mutex<Pic>>,
    ) {
        self.external_timer = Some(timer);
        self.external_pic = Some(pic);
    }
}
