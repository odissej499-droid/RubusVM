use super::ram_storage::RamStorage;
use std::collections::HashMap;

pub const IOMMU_PAGE_SIZE: u64 = 0x1000;
pub const IOMMU_GENERAL_PROTECTION_VECTOR: u8 = 13;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DmaAccess {
    Read,
    Write,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IommuPageEntry {
    pub iova_page: u64,
    pub physical_page: u64,
    pub readable: bool,
    pub writable: bool,
    pub present: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IommuContextEntry {
    pub domain_id: u16,
    pub enabled: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InterruptRemapEntry {
    pub source_id: u16,
    pub requested_vector: u8,
    pub allowed_vector: u8,
    pub destination_apic_id: u32,
    pub enabled: bool,
}

#[derive(Clone, Debug)]
pub struct Iommu {
    contexts: HashMap<u16, IommuContextEntry>,
    domains: HashMap<u16, Vec<IommuPageEntry>>,
    interrupt_remap: HashMap<u16, InterruptRemapEntry>,
    last_error: Option<String>,
    fault_vector: u8,
}

impl Iommu {
    pub fn new(fault_vector: u8) -> Self {
        Self {
            contexts: HashMap::new(),
            domains: HashMap::new(),
            interrupt_remap: HashMap::new(),
            last_error: None,
            fault_vector,
        }
    }

    pub fn create_domain(&mut self, domain_id: u16) {
        self.domains.entry(domain_id).or_insert_with(Vec::new);
    }

    pub fn set_context(&mut self, source_id: u16, domain_id: u16, enabled: bool) {
        self.contexts
            .insert(source_id, IommuContextEntry { domain_id, enabled });
    }

    pub fn map_device_page(
        &mut self,
        device_id: u8,
        iova_page: u64,
        physical_page: u64,
        readable: bool,
        writable: bool,
    ) {
        self.create_domain(u16::from(device_id));
        let entries = self.domains.get_mut(&u16::from(device_id)).unwrap();
        if let Some(entry) = entries
            .iter_mut()
            .find(|entry| entry.iova_page == (iova_page & !(IOMMU_PAGE_SIZE - 1)))
        {
            *entry = IommuPageEntry {
                iova_page: iova_page & !(IOMMU_PAGE_SIZE - 1),
                physical_page: physical_page & !(IOMMU_PAGE_SIZE - 1),
                readable,
                writable,
                present: true,
            };
        } else {
            entries.push(IommuPageEntry {
                iova_page: iova_page & !(IOMMU_PAGE_SIZE - 1),
                physical_page: physical_page & !(IOMMU_PAGE_SIZE - 1),
                readable,
                writable,
                present: true,
            });
        }
    }

    pub fn remap_interrupt(
        &mut self,
        source_id: u16,
        requested_vector: u8,
        allowed_vector: u8,
        destination_apic_id: u32,
        enabled: bool,
    ) {
        self.interrupt_remap.insert(
            source_id,
            InterruptRemapEntry {
                source_id,
                requested_vector,
                allowed_vector,
                destination_apic_id,
                enabled,
            },
        );
    }

    pub fn translate_interrupt(
        &mut self,
        source_id: u16,
        requested_vector: u8,
    ) -> Result<u8, String> {
        let entry = self
            .interrupt_remap
            .get(&source_id)
            .copied()
            .ok_or_else(|| {
                self.record_error(format!(
                    "IOMMU interrupt remap #GP: source 0x{source_id:04X} has no remap entry"
                ))
            })?;

        if !entry.enabled || entry.requested_vector != requested_vector {
            return Err(self.record_error(format!(
                "IOMMU interrupt remap #GP: source 0x{source_id:04X} vector 0x{requested_vector:02X} is not authorized"
            )));
        }

        Ok(entry.allowed_vector)
    }

    pub fn translate(
        &mut self,
        device_id: u8,
        iova: u64,
        access: DmaAccess,
    ) -> Result<u64, String> {
        let iova_page = iova & !(IOMMU_PAGE_SIZE - 1);
        let source_id = u16::from(device_id);
        let context = self.contexts.get(&source_id).copied().ok_or_else(|| {
            self.record_error(format!(
                "IOMMU #GP: device {device_id} has no enabled context"
            ))
        })?;

        if !context.enabled {
            return Err(
                self.record_error(format!("IOMMU #GP: device {device_id} context is disabled"))
            );
        }

        let entry = self
            .domains
            .get(&context.domain_id)
            .and_then(|entries| {
                entries
                    .iter()
                    .find(|entry| entry.present && entry.iova_page == iova_page)
                    .copied()
            })
            .ok_or_else(|| {
                self.record_error(format!(
                    "IOMMU #GP: device {device_id} IOVA 0x{iova:X} is not mapped in domain {}",
                    context.domain_id
                ))
            })?;

        match access {
            DmaAccess::Read if !entry.readable => {
                return Err(self.record_error(format!(
                    "IOMMU #GP: device {device_id} read denied for protected IOVA 0x{iova:X}"
                )))
            }
            DmaAccess::Write if !entry.writable => {
                return Err(self.record_error(format!(
                    "IOMMU #GP: device {device_id} write denied for protected IOVA 0x{iova:X}"
                )))
            }
            _ => {}
        }

        Ok(entry.physical_page | (iova & (IOMMU_PAGE_SIZE - 1)))
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn has_error(&self) -> bool {
        self.last_error.is_some()
    }

    pub fn fault_vector(&self) -> u8 {
        self.fault_vector
    }

    pub fn clear_error(&mut self) {
        self.last_error = None;
    }

    fn record_error(&mut self, message: String) -> String {
        self.last_error = Some(message.clone());
        message
    }
}

#[derive(Clone, Debug)]
pub struct DmaController {
    iommu: Iommu,
}

impl DmaController {
    pub fn new(iommu: Iommu) -> Self {
        Self { iommu }
    }

    pub fn read_block(
        &mut self,
        device_id: u8,
        iova: u64,
        len: usize,
        ram: &RamStorage,
    ) -> Result<Vec<u8>, String> {
        let mut bytes = Vec::with_capacity(len);
        for offset in 0..len {
            let current_iova = iova
                .checked_add(offset as u64)
                .ok_or_else(|| format!("DMA IOVA overflow: iova={iova}, offset={offset}"))?;
            let physical = self
                .iommu
                .translate(device_id, current_iova, DmaAccess::Read)?;
            let byte = ram
                .read_byte(physical as usize)
                .ok_or_else(|| format!("DMA read out of RAM bounds: physical=0x{physical:X}"))?;
            bytes.push(byte);
        }
        Ok(bytes)
    }

    pub fn write_block(
        &mut self,
        device_id: u8,
        iova: u64,
        bytes: &[u8],
        ram: &mut RamStorage,
    ) -> Result<(), String> {
        for (offset, byte) in bytes.iter().copied().enumerate() {
            let current_iova = iova
                .checked_add(offset as u64)
                .ok_or_else(|| format!("DMA IOVA overflow: iova={iova}, offset={offset}"))?;
            let physical = self
                .iommu
                .translate(device_id, current_iova, DmaAccess::Write)?;
            ram.write_byte(physical as usize, byte)?;
        }
        Ok(())
    }

    pub fn iommu(&self) -> &Iommu {
        &self.iommu
    }

    pub fn iommu_mut(&mut self) -> &mut Iommu {
        &mut self.iommu
    }
}
