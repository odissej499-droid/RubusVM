use super::apic::LocalApic;
use super::device::MmioDevice;
use super::timer::HardwareTimer;
use super::vga_screen::VgaTextScreen;
use std::sync::{Arc, Mutex};

pub const PCI_CONFIG_ADDRESS_PORT: u16 = 0xCF8;
pub const PCI_CONFIG_DATA_PORT: u16 = 0xCFC;
pub const PCI_CONFIG_ENABLE_BIT: u32 = 1_u32 << 31;
pub const PCI_BAR_MEMORY_SPACE_FLAG: u32 = 1;
pub const PCI_BAR_PREFETCHABLE_FLAG: u32 = 0x08;
pub const PCI_ECAM_BASE_ADDRESS: u64 = 0xE000_0000;
pub const PCI_ECAM_REGION_SIZE: u64 = 0x1000_0000;
pub const PCI_ECAM_BUS_STRIDE: u64 = 1024 * 1024;

const PCI_VENDOR_DEVICE_OFFSET: u64 = 0x00;
const PCI_COMMAND_STATUS_OFFSET: u64 = 0x04;
const PCI_BAR0_OFFSET: u64 = 0x10;
const PCI_LAST_BAR_OFFSET: u64 = PCI_BAR0_OFFSET + 5 * 4;
const PCI_MSI_ADDRESS_OFFSET: u64 = 0x50;
const PCI_MSI_DATA_OFFSET: u64 = 0x54;
const PCI_MSI_FLAGS_OFFSET: u64 = 0x58;
const PCI_MSIX_MESSAGE_CONTROL_OFFSET: u64 = 0xB0;
const PCI_MSIX_TABLE_OFFSET: u64 = 0xB4;
const PCI_MSIX_PBA_OFFSET: u64 = 0xB8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PciDeviceKind {
    Timer,
    Vga,
    Nvme,
    Generic,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PciBdf {
    pub bus: u8,
    pub device: u8,
    pub function: u8,
}

impl PciBdf {
    pub fn new(bus: u8, device: u8, function: u8) -> Self {
        Self {
            bus,
            device,
            function,
        }
    }

    pub fn address(&self) -> u32 {
        PCI_CONFIG_ENABLE_BIT
            | (u32::from(self.bus) << 16)
            | (u32::from(self.device) << 11)
            | (u32::from(self.function) << 8)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PciBar {
    pub size: u64,
    pub value: u64,
    pub memory_mapped: bool,
    pub sixty_four_bit: bool,
    pub prefetchable: bool,
}

impl PciBar {
    pub fn memory(base: u64, size: u64) -> Self {
        Self {
            size,
            value: base | u64::from(PCI_BAR_MEMORY_SPACE_FLAG),
            memory_mapped: true,
            sixty_four_bit: false,
            prefetchable: false,
        }
    }

    pub fn memory_64(base: u64, size: u64, prefetchable: bool) -> Self {
        Self {
            size,
            value: (base & 0xFFFF_FFFF) | 0b11,
            memory_mapped: true,
            sixty_four_bit: true,
            prefetchable,
        }
    }

    pub fn io(base: u64, size: u64) -> Self {
        Self {
            size,
            value: base,
            memory_mapped: false,
            sixty_four_bit: false,
            prefetchable: false,
        }
    }

    pub fn base(&self) -> Option<u64> {
        if self.memory_mapped {
            Some(self.value & !0xFFF)
        } else {
            None
        }
    }
}

pub struct PciMmioRegistration {
    pub base: u64,
    pub size: u64,
    pub device: Box<dyn MmioDevice>,
}

pub struct PciBarChange {
    pub old_base: Option<u64>,
    pub registration: Option<PciMmioRegistration>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NvmeMmio;

impl MmioDevice for NvmeMmio {
    fn read(&self, _offset: u64) -> u64 {
        0
    }

    fn write(&mut self, _offset: u64, _value: u64) {}
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MsixVector {
    pub vector: u16,
    pub address: u64,
    pub masked: bool,
}

#[derive(Clone, Debug)]

struct PciDevice {
    bdf: PciBdf,
    vendor_id: u16,
    device_id: u16,
    command: u16,
    status: u16,
    bars: [PciBar; 6],
    msi_enabled: bool,
    msi_address: u64,
    msi_data: u16,
    msix_enabled: bool,
    msix_vectors: Vec<MsixVector>,
    kind: PciDeviceKind,
    registered_base: Option<u64>,
}

impl PciDevice {
    fn new(
        bdf: PciBdf,
        vendor_id: u16,
        device_id: u16,
        kind: PciDeviceKind,
        bars: [PciBar; 6],
    ) -> Self {
        Self {
            bdf,
            vendor_id,
            device_id,
            command: 0,
            status: 0x0290,
            bars,
            msi_enabled: false,
            msi_address: 0,
            msi_data: 0,
            msix_enabled: false,
            msix_vectors: Vec::new(),
            kind,
            registered_base: None,
        }
    }

    fn read_u32(&self, offset: u64) -> u32 {
        match offset {
            PCI_VENDOR_DEVICE_OFFSET => {
                u32::from(self.vendor_id) | (u32::from(self.device_id) << 16)
            }
            PCI_COMMAND_STATUS_OFFSET => u32::from(self.command) | (u32::from(self.status) << 16),
            PCI_BAR0_OFFSET..=PCI_LAST_BAR_OFFSET => {
                let bar_index = ((offset - PCI_BAR0_OFFSET) / 4) as usize;
                self.read_bar(bar_index, offset)
            }
            PCI_MSI_ADDRESS_OFFSET => (self.msi_address & 0xFFFF_FFFF) as u32,
            PCI_MSI_DATA_OFFSET => u64::from(self.msi_data) as u32,
            PCI_MSI_FLAGS_OFFSET => {
                if self.msi_enabled {
                    0x0001
                } else {
                    0
                }
            }
            PCI_MSIX_MESSAGE_CONTROL_OFFSET => {
                if self.msix_enabled {
                    0x8000
                } else {
                    0
                }
            }
            PCI_MSIX_TABLE_OFFSET => 0,
            PCI_MSIX_PBA_OFFSET => 0,
            _ => 0,
        }
    }

    fn read_bar(&self, bar_index: usize, offset: u64) -> u32 {
        let bar = &self.bars[bar_index];
        let low = (bar.value & 0xFFFF_FFFF) as u32;
        if bar.sixty_four_bit && offset == PCI_BAR0_OFFSET + (bar_index as u64 + 1) * 4 {
            ((bar.value >> 32) & 0xFFFF_FFFF) as u32
        } else {
            low
        }
    }

    fn write_u32(&mut self, offset: u64, value: u32) -> Result<Option<PciBarChange>, String> {
        match offset {
            PCI_COMMAND_STATUS_OFFSET => {
                self.command = (value & 0xFFFF) as u16;
                Ok(None)
            }
            PCI_BAR0_OFFSET..=PCI_LAST_BAR_OFFSET => {
                let bar_index = ((offset - PCI_BAR0_OFFSET) / 4) as usize;
                self.write_bar(bar_index, offset, u64::from(value))
            }
            PCI_MSI_ADDRESS_OFFSET => {
                self.msi_address =
                    (self.msi_address & 0xFFFF_FFFF_0000_0000) | u64::from(value & 0xFFFF_FFFC);
                Ok(None)
            }
            PCI_MSI_DATA_OFFSET => {
                self.msi_data = (value & 0xFFFF) as u16;
                Ok(None)
            }
            PCI_MSI_FLAGS_OFFSET => {
                self.msi_enabled = (value & 0x0001) != 0;
                Ok(None)
            }
            PCI_MSIX_MESSAGE_CONTROL_OFFSET => {
                self.msix_enabled = (value & 0x8000) != 0;
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    fn write_bar(
        &mut self,
        bar_index: usize,
        offset: u64,
        value: u64,
    ) -> Result<Option<PciBarChange>, String> {
        let bar = self
            .bars
            .get_mut(bar_index)
            .ok_or_else(|| format!("PCI BAR index out of range: {bar_index}"))?;
        let old_base = self.registered_base;

        if value == 0xFFFF_FFFF {
            bar.value = bar.size | if bar.memory_mapped { 1 } else { 0 };
            return Ok(None);
        }

        if bar.memory_mapped {
            if bar.sixty_four_bit && offset == PCI_BAR0_OFFSET + (bar_index as u64 + 1) * 4 {
                bar.value = (bar.value & 0xFFFF_FFFF) | (value << 32);
            } else {
                bar.value = (value & 0xFFFF_FFFF) | (bar.value & 0xFFFF_FFFF_0000_0000);
                if !bar.sixty_four_bit {
                    bar.value |= 1;
                }
            }
        } else {
            bar.value = value & !0b11;
        }

        let new_base = bar.base();
        if old_base == new_base {
            return Ok(None);
        }

        self.registered_base = new_base;
        let registration = match (self.kind, new_base) {
            (PciDeviceKind::Timer, Some(base)) => Some(PciMmioRegistration {
                base,
                size: self.bars[bar_index].size,
                device: Box::new(self.timer_device()),
            }),
            (PciDeviceKind::Vga, Some(base)) => Some(PciMmioRegistration {
                base,
                size: self.bars[bar_index].size,
                device: Box::new(self.vga_device()),
            }),
            (PciDeviceKind::Nvme, Some(base)) => Some(PciMmioRegistration {
                base,
                size: self.bars[bar_index].size,
                device: Box::new(NvmeMmio::default()),
            }),
            _ => None,
        };

        Ok(Some(PciBarChange {
            old_base,
            registration,
        }))
    }

    fn timer_device(&self) -> Arc<Mutex<HardwareTimer>> {
        Arc::new(Mutex::new(HardwareTimer::new(0)))
    }

    fn vga_device(&self) -> VgaTextScreen {
        VgaTextScreen::new()
    }
}

#[derive(Clone)]
pub struct PciBus {
    devices: Vec<PciDevice>,
    local_apic: Arc<Mutex<LocalApic>>,
}

impl PciBus {
    pub fn new(local_apic: Arc<Mutex<LocalApic>>) -> Self {
        Self {
            devices: Vec::new(),
            local_apic,
        }
    }

    pub fn add_timer(&mut self, bdf: PciBdf, bar_base: u64, size: u64) -> usize {
        self.push_device(PciDevice::new(
            bdf,
            0x1AF4,
            0x1044,
            PciDeviceKind::Timer,
            [
                PciBar::memory_64(bar_base, size, false),
                PciBar::io(0, 0),
                PciBar::io(0, 0),
                PciBar::io(0, 0),
                PciBar::io(0, 0),
                PciBar::io(0, 0),
            ],
        ))
    }

    pub fn add_vga(&mut self, bdf: PciBdf, bar_base: u64, size: u64) -> usize {
        self.push_device(PciDevice::new(
            bdf,
            0x1234,
            0x1111,
            PciDeviceKind::Vga,
            [
                PciBar::memory(bar_base, size),
                PciBar::io(0, 0),
                PciBar::io(0, 0),
                PciBar::io(0, 0),
                PciBar::io(0, 0),
                PciBar::io(0, 0),
            ],
        ))
    }

    pub fn add_nvme(&mut self, bdf: PciBdf, bar_base: u64, size: u64) -> usize {
        let index = self.push_device(PciDevice::new(
            bdf,
            0x144D,
            0xA804,
            PciDeviceKind::Nvme,
            [
                PciBar::memory_64(bar_base, size, true),
                PciBar::io(0, 0),
                PciBar::io(0, 0),
                PciBar::io(0, 0),
                PciBar::io(0, 0),
                PciBar::io(0, 0),
            ],
        ));
        self.devices[index].msix_vectors = vec![
            MsixVector {
                vector: 0x60,
                address: super::apic::LAPIC_BASE_ADDRESS,
                masked: false,
            },
            MsixVector {
                vector: 0x61,
                address: super::apic::LAPIC_BASE_ADDRESS,
                masked: false,
            },
        ];
        index
    }

    pub fn add_generic(
        &mut self,
        bdf: PciBdf,
        vendor_id: u16,
        device_id: u16,
        bar_base: u64,
        size: u64,
    ) -> usize {
        self.push_device(PciDevice::new(
            bdf,
            vendor_id,
            device_id,
            PciDeviceKind::Generic,
            [
                PciBar::memory(bar_base, size),
                PciBar::io(0, 0),
                PciBar::io(0, 0),
                PciBar::io(0, 0),
                PciBar::io(0, 0),
                PciBar::io(0, 0),
            ],
        ))
    }

    pub fn device_count(&self) -> usize {
        self.devices.len()
    }

    pub fn read_config_u32(&self, address: u32) -> Result<u32, String> {
        if (address & PCI_CONFIG_ENABLE_BIT) == 0 {
            return Ok(0xFFFF_FFFF);
        }

        let device_index = self.device_index_from_address(address)?;
        let offset = u64::from(address & 0xFC);
        Ok(self.devices[device_index].read_u32(offset))
    }

    pub fn write_config_u32(
        &mut self,
        address: u32,
        value: u32,
    ) -> Result<Option<PciBarChange>, String> {
        if (address & PCI_CONFIG_ENABLE_BIT) == 0 {
            return Ok(None);
        }

        let device_index = self.device_index_from_address(address)?;
        let offset = u64::from(address & 0xFC);
        self.devices[device_index].write_u32(offset, value)
    }

    pub fn read_ecam_u32(&self, addr: u64) -> Result<u32, String> {
        let bdf = Self::ecam_bdf(addr)?;
        let offset = Self::ecam_offset(addr);
        let device_index = self.device_index(bdf)?;
        Ok(self.devices[device_index].read_u32(offset))
    }

    pub fn write_ecam_u32(
        &mut self,
        addr: u64,
        value: u32,
    ) -> Result<Option<PciBarChange>, String> {
        let bdf = Self::ecam_bdf(addr)?;
        let offset = Self::ecam_offset(addr);
        let device_index = self.device_index(bdf)?;
        self.devices[device_index].write_u32(offset, value)
    }

    pub fn ecam_address(bdf: PciBdf, offset: u64) -> u64 {
        PCI_ECAM_BASE_ADDRESS
            + u64::from(bdf.bus) * PCI_ECAM_BUS_STRIDE
            + u64::from(bdf.device) * 32 * 1024
            + u64::from(bdf.function) * 4096
            + (offset & 0xFFF)
    }

    pub fn enumerate(&self) -> Vec<PciBdf> {
        self.devices.iter().map(|device| device.bdf).collect()
    }

    pub fn trigger_msi(&mut self, device_index: usize) -> Result<(), String> {
        let device = self
            .devices
            .get(device_index)
            .ok_or_else(|| format!("PCI device index out of range: {device_index}"))?;

        if !device.msi_enabled {
            return Err(format!(
                "PCI device {}:{} MSI is not enabled",
                device.bdf.bus, device.bdf.device
            ));
        }

        if device.msi_address != 0 && device.msi_address != super::apic::LAPIC_BASE_ADDRESS {
            return Err(format!(
                "PCI device {}:{} MSI address is not local APIC: 0x{:X}",
                device.bdf.bus, device.bdf.device, device.msi_address
            ));
        }

        self.local_apic
            .lock()
            .map_err(|_| "failed to lock local APIC".to_string())?
            .deliver(device.msi_data as u8);
        Ok(())
    }

    pub fn trigger_msix(&mut self, device_index: usize, vector_index: usize) -> Result<(), String> {
        let device = self
            .devices
            .get(device_index)
            .ok_or_else(|| format!("PCI device index out of range: {device_index}"))?;
        if !device.msix_enabled {
            return Err(format!(
                "PCI device {}:{} MSI-X is not enabled",
                device.bdf.bus, device.bdf.device
            ));
        }
        let vector = device
            .msix_vectors
            .get(vector_index)
            .ok_or_else(|| format!("MSI-X vector index out of range: {vector_index}"))?;
        if vector.masked {
            return Err(format!("MSI-X vector {vector_index} is masked"));
        }
        self.local_apic
            .lock()
            .map_err(|_| "failed to lock local APIC".to_string())?
            .deliver(vector.vector as u8);
        Ok(())
    }

    pub fn enable_msi(
        &mut self,
        device_index: usize,
        address: u64,
        data: u16,
    ) -> Result<(), String> {
        let device = self
            .devices
            .get_mut(device_index)
            .ok_or_else(|| format!("PCI device index out of range: {device_index}"))?;
        device.msi_enabled = true;
        device.msi_address = address;
        device.msi_data = data;
        Ok(())
    }

    pub fn enable_msix(&mut self, device_index: usize) -> Result<(), String> {
        let device = self
            .devices
            .get_mut(device_index)
            .ok_or_else(|| format!("PCI device index out of range: {device_index}"))?;
        device.msix_enabled = true;
        Ok(())
    }

    fn push_device(&mut self, device: PciDevice) -> usize {
        let index = self.devices.len();
        self.devices.push(device);
        index
    }

    fn device_index_from_address(&self, address: u32) -> Result<usize, String> {
        let bdf = PciBdf {
            bus: ((address >> 16) & 0xFF) as u8,
            device: ((address >> 11) & 0x1F) as u8,
            function: ((address >> 8) & 0x07) as u8,
        };
        self.device_index(bdf)
    }

    fn device_index(&self, bdf: PciBdf) -> Result<usize, String> {
        self.devices
            .iter()
            .position(|device| device.bdf == bdf)
            .ok_or_else(|| {
                format!(
                    "PCI device is not present: bus={}, device={}, function={}",
                    bdf.bus, bdf.device, bdf.function
                )
            })
    }

    fn ecam_bdf(addr: u64) -> Result<PciBdf, String> {
        if addr < PCI_ECAM_BASE_ADDRESS || addr >= PCI_ECAM_BASE_ADDRESS + PCI_ECAM_REGION_SIZE {
            return Err(format!("address is outside PCIe ECAM: 0x{addr:X}"));
        }
        let offset = addr - PCI_ECAM_BASE_ADDRESS;
        Ok(PciBdf {
            bus: ((offset / PCI_ECAM_BUS_STRIDE) & 0xFF) as u8,
            device: ((offset / (32 * 1024)) & 0x1F) as u8,
            function: ((offset / 4096) & 0x07) as u8,
        })
    }

    fn ecam_offset(addr: u64) -> u64 {
        (addr - PCI_ECAM_BASE_ADDRESS) & 0xFFF
    }
}
