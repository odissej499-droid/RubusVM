use super::device::MmioDevice;
use std::sync::{Arc, Mutex};

pub const PIC_BASE_ADDRESS: u64 = 0x40000;
pub const PIC_REGION_SIZE: u64 = 16;
pub const PIC_EOI_COMMAND: u64 = 0x20;

#[derive(Clone, Debug)]
pub struct Pic {
    pending_irq: Option<u8>,
    vector_offset: u8,
}

impl Pic {
    pub fn new(vector_offset: u8) -> Self {
        Self {
            pending_irq: None,
            vector_offset,
        }
    }

    pub fn pending_irq(&self) -> Option<u8> {
        self.pending_irq
    }

    pub fn vector_offset(&self) -> u8 {
        self.vector_offset
    }

    pub fn raise_irq(&mut self, irq: u8) {
        self.pending_irq = Some(irq);
    }

    pub fn check_interrupt(&self) -> Option<u8> {
        self.pending_irq
            .and_then(|irq| self.vector_offset.checked_add(irq))
    }
}

impl MmioDevice for Pic {
    fn read(&self, offset: u64) -> u64 {
        match offset {
            0 => self.pending_irq.map(u64::from).unwrap_or(0),
            1 => u64::from(self.vector_offset),
            _ => 0,
        }
    }

    fn write(&mut self, offset: u64, value: u64) {
        if offset == 0 && value & 0xFF == PIC_EOI_COMMAND {
            self.pending_irq = None;
        }
    }
}

impl MmioDevice for Arc<Mutex<Pic>> {
    fn read(&self, offset: u64) -> u64 {
        self.lock().expect("failed to lock PIC").read(offset)
    }

    fn write(&mut self, offset: u64, value: u64) {
        self.lock()
            .expect("failed to lock PIC")
            .write(offset, value);
    }
}
