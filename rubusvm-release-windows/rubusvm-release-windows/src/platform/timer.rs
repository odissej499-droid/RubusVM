use super::device::MmioDevice;
use std::sync::{Arc, Mutex};

pub const TIMER_BASE_ADDRESS: u64 = 0x41000;
pub const TIMER_REGION_SIZE: u64 = 16;

#[derive(Clone, Debug)]
pub struct HardwareTimer {
    ticks: u64,
    limit: u64,
}

impl HardwareTimer {
    pub fn new(limit: u64) -> Self {
        Self { ticks: 0, limit }
    }

    pub fn ticks(&self) -> u64 {
        self.ticks
    }

    pub fn limit(&self) -> u64 {
        self.limit
    }

    pub fn tick(&mut self) -> bool {
        self.ticks = self.ticks.saturating_add(1);

        if self.ticks >= self.limit {
            self.ticks = 0;
            true
        } else {
            false
        }
    }
}

impl MmioDevice for HardwareTimer {
    fn read(&self, offset: u64) -> u64 {
        match offset {
            0 => self.ticks,
            1 => self.limit,
            _ => 0,
        }
    }

    fn write(&mut self, offset: u64, value: u64) {
        if offset == 1 && value > 0 {
            self.limit = value;
        }
    }
}

impl MmioDevice for Arc<Mutex<HardwareTimer>> {
    fn read(&self, offset: u64) -> u64 {
        self.lock()
            .expect("failed to lock hardware timer")
            .read(offset)
    }

    fn write(&mut self, offset: u64, value: u64) {
        self.lock()
            .expect("failed to lock hardware timer")
            .write(offset, value);
    }
}
