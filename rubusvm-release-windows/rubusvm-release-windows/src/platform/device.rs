pub trait MmioDevice {
    fn read(&self, offset: u64) -> u64;
    fn write(&mut self, offset: u64, value: u64);
}
