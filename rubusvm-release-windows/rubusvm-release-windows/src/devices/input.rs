use crate::platform::apic::{IoApic, LocalApic};
use std::collections::VecDeque;

pub const KEYBOARD_IRQ11: u8 = 11;
pub const KEYBOARD_VECTOR: u8 = 0x50;
pub const PS2_DATA_PORT: u16 = 0x60;
pub const PS2_STATUS_PORT: u16 = 0x64;
pub const PS2_STATUS_OUTPUT_FULL: u8 = 0x01;
pub const USB_XHCI_BASE: u64 = 0xE100_0000;
pub const USB_XHCI_REGION_SIZE: u64 = 0x1000;
pub const I2P_BASE: u64 = 0xE101_0000;
pub const I2P_REGION_SIZE: u64 = 0x1000;
pub const USB_EVENT_OFFSET: u64 = 0x00;
pub const USB_EVENT_MASK_OFFSET: u64 = 0x04;
pub const I2P_EVENT_OFFSET: u64 = 0x00;
pub const I2P_EVENT_MASK_OFFSET: u64 = 0x04;
const MAX_SCANCODES: usize = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyboardBus {
    Ps2,
    UsbXhci,
    I2p,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KeyboardScanCode {
    pub bus: KeyboardBus,
    pub code: u8,
    pub make: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KeyboardEvent {
    pub scancode: KeyboardScanCode,
    pub vector: u8,
}

#[derive(Clone, Debug)]
pub struct KeyboardController {
    ps2_buffer: VecDeque<u8>,
    usb_event: u32,
    usb_mask: u32,
    i2p_event: u32,
    i2p_mask: u32,
    delivered_interrupts: Vec<KeyboardEvent>,
}

impl Default for KeyboardController {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyboardController {
    pub fn new() -> Self {
        Self {
            ps2_buffer: VecDeque::with_capacity(MAX_SCANCODES),
            usb_event: 0,
            usb_mask: 0,
            i2p_event: 0,
            i2p_mask: 0,
            delivered_interrupts: Vec::new(),
        }
    }

    pub fn inject(
        &mut self,
        bus: KeyboardBus,
        code: u8,
        make: bool,
    ) -> Result<KeyboardEvent, String> {
        let scancode = KeyboardScanCode { bus, code, make };
        let event = KeyboardEvent {
            scancode,
            vector: KEYBOARD_VECTOR,
        };

        match bus {
            KeyboardBus::Ps2 => {
                if self.ps2_buffer.len() >= MAX_SCANCODES {
                    return Err("PS/2 keyboard buffer overflow prevented".to_string());
                }
                self.ps2_buffer.push_back(code);
            }
            KeyboardBus::UsbXhci => {
                self.usb_event |= 1_u32 << (code & 31);
            }
            KeyboardBus::I2p => {
                self.i2p_event |= 1_u32 << (code & 31);
            }
        }

        self.delivered_interrupts.push(event.clone());
        Ok(event)
    }

    pub fn read_ps2_status(&self) -> Result<u8, String> {
        Ok(if self.ps2_buffer.is_empty() {
            0
        } else {
            PS2_STATUS_OUTPUT_FULL
        })
    }

    pub fn read_ps2_data(&mut self) -> Result<u8, String> {
        self.ps2_buffer
            .pop_front()
            .ok_or_else(|| "PS/2 keyboard data register empty".to_string())
    }

    pub fn write_ps2_data(&mut self, _value: u8) -> Result<(), String> {
        Err("PS/2 keyboard data port is read-only for host input".to_string())
    }

    pub fn read_usb_mmio(&self, offset: u64) -> Result<u64, String> {
        check_mmio(offset, USB_XHCI_REGION_SIZE)?;
        Ok(match offset {
            USB_EVENT_OFFSET => u64::from(self.usb_event),
            USB_EVENT_MASK_OFFSET => u64::from(self.usb_mask),
            _ => 0,
        })
    }

    pub fn write_usb_mmio(&mut self, offset: u64, value: u64) -> Result<(), String> {
        check_mmio(offset, USB_XHCI_REGION_SIZE)?;
        match offset {
            USB_EVENT_MASK_OFFSET => self.usb_mask = (value & 0xFFFF_FFFF) as u32,
            USB_EVENT_OFFSET => self.usb_event &= !(value as u32),
            _ => {}
        }
        Ok(())
    }

    pub fn read_i2p_mmio(&self, offset: u64) -> Result<u64, String> {
        check_mmio(offset, I2P_REGION_SIZE)?;
        Ok(match offset {
            I2P_EVENT_OFFSET => u64::from(self.i2p_event),
            I2P_EVENT_MASK_OFFSET => u64::from(self.i2p_mask),
            _ => 0,
        })
    }

    pub fn write_i2p_mmio(&mut self, offset: u64, value: u64) -> Result<(), String> {
        check_mmio(offset, I2P_REGION_SIZE)?;
        match offset {
            I2P_EVENT_MASK_OFFSET => self.i2p_mask = (value & 0xFFFF_FFFF) as u32,
            I2P_EVENT_OFFSET => self.i2p_event &= !(value as u32),
            _ => {}
        }
        Ok(())
    }

    pub fn deliver_to_apic(
        &self,
        local_apic: &mut LocalApic,
        io_apic: &mut IoApic,
    ) -> Result<Option<u8>, String> {
        let Some(vector) = io_apic.deliver_irq(KEYBOARD_IRQ11) else {
            return Ok(None);
        };
        local_apic.deliver(vector);
        Ok(Some(vector))
    }

    pub fn delivered_interrupts(&self) -> &[KeyboardEvent] {
        &self.delivered_interrupts
    }

    pub fn pending_ps2_len(&self) -> usize {
        self.ps2_buffer.len()
    }
}

fn check_mmio(offset: u64, size: u64) -> Result<(), String> {
    let end = offset
        .checked_add(8)
        .ok_or_else(|| "MMIO access overflow".to_string())?;
    if end <= size {
        Ok(())
    } else {
        Err(format!(
            "MMIO keyboard access out of bounds: offset={offset}"
        ))
    }
}
