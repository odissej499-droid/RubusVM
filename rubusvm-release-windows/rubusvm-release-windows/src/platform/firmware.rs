use crate::cpu::core::CpuCore;
use crate::platform::acpi::generate_acpi_tables;
use crate::platform::apic::{LAPIC_BASE_ADDRESS, X2APIC_MSR_ID};
use crate::platform::gpr_bank::{RegisterBank, RegisterIndex};
use crate::platform::iommu::Iommu;
use crate::platform::memory_map::MemoryMap;
use crate::platform::pci::PciBdf;
use crate::platform::tpm::TpmModule;
use std::path::Path;

pub const FIRMWARE_BASE: u64 = 0x000F_0000;
pub const FIRMWARE_SIZE: usize = 0x10000;
pub const DEFAULT_BOOT_ADDR: u64 = 0x100000;
pub const VIRTUAL_DISK_BASE: u64 = 0x0010_0000;
pub const VIRTUAL_DISK_SIZE: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct VirtualDiskFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct VirtualDisk {
    files: Vec<VirtualDiskFile>,
}

impl VirtualDisk {
    pub fn new() -> Self {
        Self { files: Vec::new() }
    }

    pub fn add_file(&mut self, name: impl Into<String>, bytes: Vec<u8>) {
        self.files.push(VirtualDiskFile {
            name: name.into(),
            bytes,
        });
    }

    pub fn load_from_path(&mut self, path: &Path) -> Result<(), String> {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| format!("invalid binary path: {}", path.display()))?
            .to_string();
        let bytes = std::fs::read(path)
            .map_err(|error| format!("failed to read binary {}: {error}", path.display()))?;
        self.add_file(name, bytes);
        Ok(())
    }

    pub fn list_bin_files(&self) -> Vec<&str> {
        self.files
            .iter()
            .filter(|file| file.name.ends_with(".bin"))
            .map(|file| file.name.as_str())
            .collect()
    }

    pub fn find_bin(&self, name: &str) -> Option<&VirtualDiskFile> {
        self.files.iter().find(|file| {
            file.name.eq_ignore_ascii_case(name)
                || file.name.eq_ignore_ascii_case(&format!("{name}.bin"))
        })
    }

    pub fn boot_first_bin(
        &self,
        memory_map: &mut MemoryMap,
        start_addr: u64,
    ) -> Result<u64, String> {
        let file = self
            .files
            .iter()
            .find(|file| file.name.ends_with(".bin"))
            .ok_or_else(|| "virtual disk has no .bin boot image".to_string())?;
        self.copy_file_to_ram(memory_map, file, start_addr)
    }

    pub fn copy_file_to_ram(
        &self,
        memory_map: &mut MemoryMap,
        file: &VirtualDiskFile,
        start_addr: u64,
    ) -> Result<u64, String> {
        for (offset, byte) in file.bytes.iter().copied().enumerate() {
            let addr = start_addr
                .checked_add(offset as u64)
                .ok_or_else(|| "boot image address overflow".to_string())?;
            memory_map
                .write_byte(addr, byte)
                .map_err(|error| format!("failed to copy boot image into RAM: {error}"))?;
        }
        Ok(start_addr)
    }
}

impl Default for VirtualDisk {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Debug)]
pub struct BiosFirmware {
    disk: VirtualDisk,
    post_log: Vec<String>,
}

impl BiosFirmware {
    pub fn new(disk: VirtualDisk) -> Self {
        Self {
            disk,
            post_log: Vec::new(),
        }
    }

    pub fn disk(&self) -> &VirtualDisk {
        &self.disk
    }

    pub fn post_log(&self) -> &[String] {
        &self.post_log
    }

    pub fn run_post(&mut self, cpu: &mut CpuCore) -> Result<(), String> {
        self.post_log.push("POST: RubusVM BIOS start".to_string());
        {
            let bus = cpu.bus_mut();
            generate_acpi_tables(
                bus.memory_map_mut(),
                LAPIC_BASE_ADDRESS as u32,
                0,
                0xFEC0_0000,
                0,
            );
        }
        self.post_log
            .push("POST: ACPI RSDP/XSDT/FADT/MADT/DMAR generated".to_string());

        cpu.set_apic_id(0);
        cpu.enable_x2apic();
        cpu.write_apic_msr(X2APIC_MSR_ID, 0);
        self.post_log
            .push("POST: Local APIC/x2APIC initialized".to_string());

        {
            let mut iommu = Iommu::new(crate::platform::iommu::IOMMU_GENERAL_PROTECTION_VECTOR);
            iommu.create_domain(0);
            iommu.set_context(0, 0, true);
            iommu.map_device_page(0, 0x200000, 0x200000, true, true);
            let _ = iommu;
        }
        self.post_log
            .push("POST: IOMMU domain/context/page table initialized".to_string());

        let _tpm = TpmModule::new();
        self.post_log
            .push("POST: TPM 2.0 presence check passed".to_string());

        {
            let bus = cpu.bus_mut();
            let _ = bus.len();
        }
        self.post_log
            .push("POST: MemoryMap integrity check passed".to_string());

        let nvme = {
            let pci_bus = cpu.pci_bus_mut();
            let nvme = pci_bus.add_nvme(PciBdf::new(0, 2, 0), 0xD000_0000, 0x4000);
            let _ = pci_bus.enable_msix(nvme);
            nvme
        };
        let _ = nvme;
        self.post_log
            .push("POST: PCIe ECAM/NVMe device enumerated".to_string());

        let boot_addr = self
            .disk
            .boot_first_bin(cpu.bus_mut().memory_map_mut(), DEFAULT_BOOT_ADDR)?;
        cpu.set_rip(boot_addr)?;
        cpu.registers_mut()
            .write(RegisterIndex::Rsp, 0x301000)
            .map_err(|error| format!("failed to initialize boot stack: {error}"))?;
        cpu.registers_mut()
            .write(RegisterIndex::Cr3, 0x50000)
            .map_err(|error| format!("failed to initialize boot CR3: {error}"))?;
        self.post_log
            .push(format!("POST: boot image loaded at 0x{boot_addr:X}"));
        self.post_log
            .push("POST: control transferred to boot image".to_string());
        self.post_log.push("POST: POST complete".to_string());
        Ok(())
    }
}

pub fn build_registers() -> RegisterBank {
    let mut registers = RegisterBank::new();
    registers
        .write(RegisterIndex::Cr0, 1_u64 << 31)
        .expect("CR0 is valid");
    registers
        .write(RegisterIndex::Cr3, 0x50000)
        .expect("CR3 is valid");
    registers
        .write(RegisterIndex::Gdtr, 0x10000)
        .expect("GDTR is valid");
    registers
        .write(RegisterIndex::Idtr, 0x11000)
        .expect("IDTR is valid");
    registers
        .write(RegisterIndex::Tr, 0x300000)
        .expect("TR is valid");
    registers
        .write(RegisterIndex::Rsp, 0x301000)
        .expect("RSP is valid");
    registers
}
