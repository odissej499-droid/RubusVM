use super::device::MmioDevice;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

pub const LAPIC_BASE_ADDRESS: u64 = 0xFEE0_0000;
pub const LAPIC_REGION_SIZE: u64 = 0x400;
pub const IO_APIC_BASE_ADDRESS: u64 = 0xFEC0_0000;
pub const IO_APIC_REGION_SIZE: u64 = 0x100;

const APIC_ID_OFFSET: u64 = 0x020;
const APIC_VERSION_OFFSET: u64 = 0x030;
const APIC_TASK_PRIORITY_OFFSET: u64 = 0x080;
const APIC_EOI_OFFSET: u64 = 0x0B0;
const APIC_LDR_OFFSET: u64 = 0x0D0;
const APIC_SPURIOUS_OFFSET: u64 = 0x0F0;
const APIC_ESR_OFFSET: u64 = 0x280;
const APIC_ICR_LOW_OFFSET: u64 = 0x300;
const APIC_ICR_HIGH_OFFSET: u64 = 0x310;
const APIC_TMR_OFFSET: u64 = 0x320;
const APIC_ISR_OFFSET: u64 = 0x380;
const APIC_CURRENT_COUNT_OFFSET: u64 = 0x390;
const APIC_DIVIDE_CONFIG_OFFSET: u64 = 0x3E0;

pub const X2APIC_MSR_BASE: u32 = 0x800;
pub const X2APIC_MSR_ID: u32 = 0x802;
pub const X2APIC_MSR_VERSION: u32 = 0x803;
pub const X2APIC_MSR_TPR: u32 = 0x808;
pub const X2APIC_MSR_EOI: u32 = 0x80B;
pub const X2APIC_MSR_LDR: u32 = 0x80D;
pub const X2APIC_MSR_ESR: u32 = 0x80F;
pub const X2APIC_MSR_ICR: u32 = 0x830;

const IO_APIC_VERSION_REGISTER: u64 = 0x01;
const IO_APIC_VERSION_VALUE: u64 = 0x1100_0017;
const IO_APIC_INDEX_OFFSET: u64 = 0x00;
const IO_APIC_WINDOW_OFFSET: u64 = 0x10;
const IO_APIC_EOIR_OFFSET: u64 = 0x40;
const IO_APIC_REDIR_ENTRY_SIZE: u64 = 2;
const IO_APIC_REDIRECTION_ENTRIES: usize = 24;

#[derive(Clone, Debug)]
pub struct LocalApic {
    apic_id: u32,
    x2apic_enabled: bool,
    pending: VecDeque<u8>,
    isr: [bool; 256],
    tmr: [bool; 256],
    icr_high: u32,
    last_icr_low: u32,
    esr: u32,
    divide_config: u32,
}

impl Default for LocalApic {
    fn default() -> Self {
        Self {
            apic_id: 0,
            x2apic_enabled: false,
            pending: VecDeque::new(),
            isr: [false; 256],
            tmr: [false; 256],
            icr_high: 0,
            last_icr_low: 0,
            esr: 0,
            divide_config: 0,
        }
    }
}

impl LocalApic {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_apic_id(apic_id: u32) -> Self {
        let mut apic = Self::new();
        apic.apic_id = apic_id;
        apic
    }

    pub fn apic_id(&self) -> u32 {
        self.apic_id
    }

    pub fn set_apic_id(&mut self, apic_id: u32) {
        self.apic_id = apic_id;
    }

    pub fn enable_x2apic(&mut self) {
        self.x2apic_enabled = true;
    }

    pub fn x2apic_enabled(&self) -> bool {
        self.x2apic_enabled
    }

    pub fn read_msr(&self, msr: u32) -> Option<u64> {
        match msr {
            X2APIC_MSR_ID => Some(u64::from(self.apic_id)),
            X2APIC_MSR_VERSION => Some(0x0005_0014),
            X2APIC_MSR_TPR => Some(0),
            X2APIC_MSR_EOI => Some(0),
            X2APIC_MSR_LDR => Some(u64::from(1_u32 << (self.apic_id & 31))),
            X2APIC_MSR_ICR => Some((u64::from(self.icr_high) << 32) | u64::from(self.last_icr_low)),
            _ => None,
        }
    }

    pub fn write_msr(&mut self, msr: u32, value: u64) {
        match msr {
            X2APIC_MSR_ID => self.apic_id = (value & 0xFFFF_FFFF) as u32,
            X2APIC_MSR_TPR => {}
            X2APIC_MSR_EOI => self.eoi(),
            X2APIC_MSR_LDR => {}
            X2APIC_MSR_ICR => {
                self.icr_high = ((value >> 32) & 0xFFFF_FFFF) as u32;
                self.write(APIC_ICR_LOW_OFFSET, value & 0xFFFF_FFFF);
            }
            _ => {}
        }
    }

    pub fn deliver(&mut self, vector: u8) {
        self.pending.push_back(vector);
        self.isr[usize::from(vector)] = true;
    }

    pub fn take_interrupt(&mut self) -> Option<u8> {
        let vector = self.pending.pop_front()?;
        self.isr[usize::from(vector)] = false;
        Some(vector)
    }

    pub fn eoi(&mut self) {
        if let Some(index) = self.isr.iter().rposition(|entry| *entry) {
            self.isr[index] = false;
        }
    }

    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    pub fn isr_active(&self, vector: u8) -> bool {
        self.isr[usize::from(vector)]
    }

    pub fn read(&self, offset: u64) -> u64 {
        match offset {
            APIC_ID_OFFSET if self.x2apic_enabled => u64::from(self.apic_id),
            APIC_ID_OFFSET => u64::from(self.apic_id >> 24),
            APIC_VERSION_OFFSET => 0x0005_0014,
            APIC_TASK_PRIORITY_OFFSET => 0,
            APIC_EOI_OFFSET => 0,
            APIC_LDR_OFFSET => u64::from(1_u32 << (self.apic_id & 31)),
            APIC_SPURIOUS_OFFSET => 0x100,
            APIC_ESR_OFFSET => u64::from(self.esr),
            APIC_ICR_LOW_OFFSET => u64::from(self.last_icr_low),
            APIC_ICR_HIGH_OFFSET => u64::from(self.icr_high),
            APIC_TMR_OFFSET => self
                .tmr
                .iter()
                .enumerate()
                .filter(|(_, active)| **active)
                .map(|(index, _)| 1_u64 << index)
                .fold(0, |acc, value| acc | value),
            APIC_ISR_OFFSET => self
                .isr
                .iter()
                .enumerate()
                .filter(|(_, active)| **active)
                .map(|(index, _)| 1_u64 << index)
                .fold(0, |acc, value| acc | value),
            APIC_CURRENT_COUNT_OFFSET => 0,
            APIC_DIVIDE_CONFIG_OFFSET => u64::from(self.divide_config),
            _ => 0,
        }
    }

    pub fn write(&mut self, offset: u64, value: u64) {
        match offset {
            APIC_EOI_OFFSET => self.eoi(),
            APIC_ESR_OFFSET => self.esr = 0,
            APIC_ICR_LOW_OFFSET => {
                let vector = (value & 0xFF) as u8;
                if vector != 0 {
                    self.deliver(vector);
                }
                self.last_icr_low = (value & 0xFFFF_FFFF) as u32;
            }
            APIC_ICR_HIGH_OFFSET => self.icr_high = (value & 0xFFFF_FFFF) as u32,
            APIC_TMR_OFFSET => self.update_trigger_bits(value),
            APIC_DIVIDE_CONFIG_OFFSET => self.divide_config = (value & 0x0B) as u32,
            _ => {}
        }
    }

    fn update_trigger_bits(&mut self, value: u64) {
        for index in 0..256 {
            self.tmr[index] = ((value >> index) & 1) != 0;
        }
    }
}

impl MmioDevice for LocalApic {
    fn read(&self, offset: u64) -> u64 {
        LocalApic::read(self, offset)
    }

    fn write(&mut self, offset: u64, value: u64) {
        LocalApic::write(self, offset, value);
    }
}

impl MmioDevice for Arc<Mutex<LocalApic>> {
    fn read(&self, offset: u64) -> u64 {
        self.lock().expect("failed to lock local APIC").read(offset)
    }

    fn write(&mut self, offset: u64, value: u64) {
        self.lock()
            .expect("failed to lock local APIC")
            .write(offset, value);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IoApicRedirectionEntry {
    pub vector: u8,
    pub delivery_mode: u8,
    pub destination_mode: bool,
    pub delivery_status: bool,
    pub polarity: bool,
    pub remote_irr: bool,
    pub trigger_mode: bool,
    pub masked: bool,
    pub destination: u8,
}

impl Default for IoApicRedirectionEntry {
    fn default() -> Self {
        Self {
            vector: 0,
            delivery_mode: 0,
            destination_mode: false,
            delivery_status: false,
            polarity: false,
            remote_irr: false,
            trigger_mode: false,
            masked: true,
            destination: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct IoApic {
    index: u8,
    redirection: Vec<IoApicRedirectionEntry>,
}

impl IoApic {
    pub fn new() -> Self {
        Self {
            index: 0,
            redirection: vec![IoApicRedirectionEntry::default(); IO_APIC_REDIRECTION_ENTRIES],
        }
    }

    pub fn set_redirection_entry(
        &mut self,
        irq: u8,
        vector: u8,
        masked: bool,
    ) -> Result<(), String> {
        let entry = self
            .redirection
            .get_mut(usize::from(irq))
            .ok_or_else(|| format!("IO-APIC IRQ out of range: irq={irq}"))?;

        entry.vector = vector;
        entry.masked = masked;
        Ok(())
    }

    pub fn redirection_entry(&self, irq: u8) -> Option<IoApicRedirectionEntry> {
        self.redirection.get(usize::from(irq)).copied()
    }

    pub fn deliver_irq(&mut self, irq: u8) -> Option<u8> {
        let entry = self.redirection.get(usize::from(irq)).copied()?;
        if entry.masked {
            return None;
        }
        Some(entry.vector)
    }

    pub fn read(&self, offset: u64) -> u64 {
        match offset {
            IO_APIC_INDEX_OFFSET => u64::from(self.index),
            IO_APIC_VERSION_REGISTER => IO_APIC_VERSION_VALUE,
            IO_APIC_WINDOW_OFFSET => self.read_window(),
            IO_APIC_EOIR_OFFSET => 0,
            _ => 0,
        }
    }

    pub fn write(&mut self, offset: u64, value: u64) {
        match offset {
            IO_APIC_INDEX_OFFSET => self.index = (value & 0xFF) as u8,
            IO_APIC_WINDOW_OFFSET => self.write_window(value),
            IO_APIC_EOIR_OFFSET => {}
            _ => {}
        }
    }

    fn read_window(&self) -> u64 {
        match self.index {
            0x00 => 0,
            0x01 => IO_APIC_VERSION_VALUE,
            0x02 => 0,
            0x10..=0x3E => {
                let irq = ((self.index - 0x10) / IO_APIC_REDIR_ENTRY_SIZE as u8) as usize;
                let half = if (self.index - 0x10) % 2 == 0 { 0 } else { 1 };
                self.encode_entry(irq, half)
            }
            _ => 0,
        }
    }

    fn write_window(&mut self, value: u64) {
        match self.index {
            0x10..=0x3E => {
                let irq = ((self.index - 0x10) / IO_APIC_REDIR_ENTRY_SIZE as u8) as usize;
                let half = if (self.index - 0x10) % 2 == 0 { 0 } else { 1 };
                self.decode_entry(irq, half, value);
            }
            _ => {}
        }
    }

    fn encode_entry(&self, irq: usize, half: u8) -> u64 {
        let Some(entry) = self.redirection.get(irq) else {
            return 0;
        };

        if half == 0 {
            u64::from(entry.vector)
                | (u64::from(entry.delivery_mode & 0b111) << 8)
                | (u64::from(entry.destination_mode) << 11)
                | (u64::from(entry.delivery_status) << 12)
                | (u64::from(entry.polarity) << 13)
                | (u64::from(entry.remote_irr) << 14)
                | (u64::from(entry.trigger_mode) << 15)
                | (u64::from(entry.masked) << 16)
        } else {
            u64::from(entry.destination) << 24
        }
    }

    fn decode_entry(&mut self, irq: usize, half: u8, value: u64) {
        let Some(entry) = self.redirection.get_mut(irq) else {
            return;
        };

        if half == 0 {
            entry.vector = (value & 0xFF) as u8;
            entry.delivery_mode = ((value >> 8) & 0b111) as u8;
            entry.destination_mode = ((value >> 11) & 1) != 0;
            entry.delivery_status = ((value >> 12) & 1) != 0;
            entry.polarity = ((value >> 13) & 1) != 0;
            entry.remote_irr = ((value >> 14) & 1) != 0;
            entry.trigger_mode = ((value >> 15) & 1) != 0;
            entry.masked = ((value >> 16) & 1) != 0;
        } else {
            entry.destination = ((value >> 24) & 0xFF) as u8;
        }
    }
}

impl Default for IoApic {
    fn default() -> Self {
        Self::new()
    }
}

impl MmioDevice for IoApic {
    fn read(&self, offset: u64) -> u64 {
        IoApic::read(self, offset)
    }

    fn write(&mut self, offset: u64, value: u64) {
        IoApic::write(self, offset, value);
    }
}

impl MmioDevice for Arc<Mutex<IoApic>> {
    fn read(&self, offset: u64) -> u64 {
        self.lock().expect("failed to lock IO-APIC").read(offset)
    }

    fn write(&mut self, offset: u64, value: u64) {
        self.lock()
            .expect("failed to lock IO-APIC")
            .write(offset, value);
    }
}
