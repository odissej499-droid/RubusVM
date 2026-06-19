use super::device::MmioDevice;
use super::ram_storage::RamStorage;

pub struct MemoryMap {
    ram: RamStorage,
    smram: Vec<u8>,
    devices: Vec<(u64, u64, Box<dyn MmioDevice>)>,
}

impl MemoryMap {
    pub fn new(ram: RamStorage) -> Self {
        Self {
            ram,
            smram: vec![0; 0x20000],
            devices: Vec::new(),
        }
    }

    pub fn register_device(&mut self, base_address: u64, size: u64, device: Box<dyn MmioDevice>) {
        self.devices.push((base_address, size, device));
    }

    pub fn unregister_device(&mut self, base_address: u64, size: u64) -> bool {
        let original_len = self.devices.len();
        self.devices
            .retain(|(registered_base, registered_size, _)| {
                *registered_base != base_address || *registered_size != size
            });
        self.devices.len() != original_len
    }

    pub fn has_device_range(&self, base_address: u64, size: u64) -> bool {
        self.devices
            .iter()
            .any(|(registered_base, registered_size, _)| {
                *registered_base == base_address && *registered_size == size
            })
    }

    pub fn len(&self) -> usize {
        self.ram.len()
    }

    pub fn device_count(&self) -> usize {
        self.devices.len()
    }

    pub fn read_smm(&self, offset: usize) -> Option<u8> {
        self.smram.get(offset).copied()
    }

    pub fn write_smm(&mut self, offset: usize, value: u8) -> Result<(), String> {
        let slot = self
            .smram
            .get_mut(offset)
            .ok_or_else(|| format!("SMRAM write out of bounds: offset={offset}"))?;
        *slot = value;
        Ok(())
    }

    pub fn read_qword(&self, phys_addr: u64) -> Result<u64, String> {
        if let Some((base_address, _, device)) = self.find_device(phys_addr, 8)? {
            return Ok(device.read(phys_addr - base_address));
        }

        if self.is_ram_addr(phys_addr, 8) {
            return self.read_qword_ram(phys_addr);
        }

        Err(format!(
            "physical read out of bounds: addr={phys_addr}, size=8, memory_len={}",
            self.ram.len()
        ))
    }

    pub fn write_qword(&mut self, phys_addr: u64, value: u64) -> Result<(), String> {
        if let Some((base_address, _, device)) = self.find_device_mut(phys_addr, 8)? {
            device.write(phys_addr - *base_address, value);
            return Ok(());
        }

        if self.is_ram_addr(phys_addr, 8) {
            return self.write_qword_ram(phys_addr, value);
        }

        Err(format!(
            "physical write out of bounds: addr={phys_addr}, size=8, memory_len={}",
            self.ram.len()
        ))
    }

    pub fn read_byte(&self, phys_addr: u64) -> Result<u8, String> {
        if let Some((base_address, _, device)) = self.find_device(phys_addr, 1)? {
            return Ok((device.read(phys_addr - base_address) & 0xFF) as u8);
        }

        if self.is_ram_addr(phys_addr, 1) {
            return self
                .ram
                .read_byte(phys_addr as usize)
                .ok_or_else(|| format!("RAM byte read out of bounds: addr={phys_addr}"));
        }

        Err(format!(
            "physical byte read out of bounds: addr={phys_addr}, memory_len={}",
            self.ram.len()
        ))
    }

    pub fn write_byte(&mut self, phys_addr: u64, value: u8) -> Result<(), String> {
        if let Some((base_address, _, device)) = self.find_device_mut(phys_addr, 1)? {
            device.write(phys_addr - *base_address, value as u64);
            return Ok(());
        }

        if self.is_ram_addr(phys_addr, 1) {
            return self.ram.write_byte(phys_addr as usize, value);
        }

        Err(format!(
            "physical byte write out of bounds: addr={phys_addr}, memory_len={}",
            self.ram.len()
        ))
    }

    fn is_ram_addr(&self, addr: u64, size: u64) -> bool {
        addr.checked_add(size)
            .map_or(false, |end| end <= self.ram.len() as u64)
    }

    fn read_qword_ram(&self, addr: u64) -> Result<u64, String> {
        let start = addr as usize;
        let end = start + 8;
        let mut bytes = [0_u8; 8];

        bytes.copy_from_slice(&self.ram.bytes()[start..end]);
        Ok(u64::from_le_bytes(bytes))
    }

    fn write_qword_ram(&mut self, addr: u64, value: u64) -> Result<(), String> {
        let start = addr as usize;
        let end = start + 8;

        self.ram.bytes_mut()[start..end].copy_from_slice(&value.to_le_bytes());
        Ok(())
    }

    fn find_device(
        &self,
        phys_addr: u64,
        size: u64,
    ) -> Result<Option<&(u64, u64, Box<dyn MmioDevice>)>, String> {
        for device in &self.devices {
            let (base_address, device_size, _) = device;
            let end = base_address.checked_add(*device_size).ok_or_else(|| {
                format!("MMIO range overflow: base={base_address}, size={device_size}")
            })?;
            let access_end = phys_addr
                .checked_add(size)
                .ok_or_else(|| format!("MMIO access overflow: addr={phys_addr}, size={size}"))?;

            if phys_addr >= *base_address && access_end <= end {
                return Ok(Some(device));
            }
        }

        Ok(None)
    }

    fn find_device_mut(
        &mut self,
        phys_addr: u64,
        size: u64,
    ) -> Result<Option<&mut (u64, u64, Box<dyn MmioDevice>)>, String> {
        for device in &mut self.devices {
            let (base_address, device_size, _) = device;
            let end = base_address.checked_add(*device_size).ok_or_else(|| {
                format!("MMIO range overflow: base={base_address}, size={device_size}")
            })?;
            let access_end = phys_addr
                .checked_add(size)
                .ok_or_else(|| format!("MMIO access overflow: addr={phys_addr}, size={size}"))?;

            if phys_addr >= *base_address && access_end <= end {
                return Ok(Some(device));
            }
        }

        Ok(None)
    }
}
