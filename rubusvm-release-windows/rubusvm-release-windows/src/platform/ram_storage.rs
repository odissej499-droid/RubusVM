const PHYSICAL_MEMORY_SIZE: usize = 4 * 1024 * 1024;

pub struct RamStorage {
    bytes: Vec<u8>,
}

impl RamStorage {
    pub fn new() -> Self {
        Self {
            bytes: vec![0; PHYSICAL_MEMORY_SIZE],
        }
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn read_byte(&self, addr: usize) -> Option<u8> {
        self.bytes.get(addr).copied()
    }

    pub fn write_byte(&mut self, addr: usize, value: u8) -> Result<(), String> {
        let slot = self
            .bytes
            .get_mut(addr)
            .ok_or_else(|| format!("byte access out of bounds: addr={addr}"))?;

        *slot = value;
        Ok(())
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub(crate) fn bytes_mut(&mut self) -> &mut [u8] {
        &mut self.bytes
    }
}

impl Default for RamStorage {
    fn default() -> Self {
        Self::new()
    }
}
