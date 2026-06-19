use super::device::MmioDevice;
use sha2::{Digest, Sha256};
use std::cell::Cell;

pub const TPM_BASE_ADDRESS: u64 = 0xFE00_0000;
pub const TPM_REGION_SIZE: u64 = 0x1000;

const TPM_ACCESS: u64 = 0x00;
const TPM_STS: u64 = 0x08;
const TPM_DATA_FIFO: u64 = 0x10;

const TPM_STS_READY: u64 = 1;
const TPM_STS_WORKING: u64 = 2;

#[derive(Clone, Debug)]
pub struct TpmModule {
    access: u64,
    status: u64,
    input: Vec<u8>,
    output: Vec<u8>,
    output_offset: Cell<usize>,
}

impl TpmModule {
    pub fn new() -> Self {
        Self {
            access: 1,
            status: TPM_STS_READY,
            input: Vec::new(),
            output: Vec::new(),
            output_offset: Cell::new(0),
        }
    }

    fn run_command(&mut self) {
        if self.input.is_empty() {
            self.status = TPM_STS_READY;
            return;
        }

        self.status = TPM_STS_WORKING;
        let digest = Sha256::digest(&self.input);
        self.output = digest.to_vec();
        self.output_offset.set(0);
        self.input.clear();
        self.status = TPM_STS_READY;
    }
}

impl MmioDevice for TpmModule {
    fn read(&self, offset: u64) -> u64 {
        match offset {
            TPM_ACCESS => self.access,
            TPM_STS => self.status,
            TPM_DATA_FIFO => {
                let offset = self.output_offset.get();
                if offset >= self.output.len() {
                    return 0;
                }

                let mut bytes = [0_u8; 8];
                let available = (self.output.len() - offset).min(8);
                bytes[..available].copy_from_slice(&self.output[offset..offset + available]);
                self.output_offset.set(offset + available);
                u64::from_le_bytes(bytes)
            }
            _ => 0,
        }
    }

    fn write(&mut self, offset: u64, value: u64) {
        match offset {
            TPM_ACCESS => {
                self.access = value & 0xFF;
            }
            TPM_DATA_FIFO => {
                self.input.extend(value.to_le_bytes());
                self.run_command();
            }
            _ => {}
        }
    }
}
