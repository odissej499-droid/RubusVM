use super::device::MmioDevice;
use std::io::{self, Write};
use std::sync::{Arc, Mutex};

const VGA_TEXT_BUFFER_SIZE: usize = 4096;

pub type SharedVgaBuffer = Arc<Mutex<Vec<u8>>>;

#[derive(Clone)]
pub struct VgaTextScreen {
    buffer: SharedVgaBuffer,
}

impl VgaTextScreen {
    pub fn new() -> Self {
        Self::with_buffer(Self::shared_buffer())
    }

    pub fn with_buffer(buffer: SharedVgaBuffer) -> Self {
        Self { buffer }
    }

    pub fn shared_buffer() -> SharedVgaBuffer {
        Arc::new(Mutex::new(vec![0; VGA_TEXT_BUFFER_SIZE]))
    }

    pub fn buffer_snapshot(&self) -> Vec<u8> {
        self.buffer
            .lock()
            .expect("failed to lock VGA buffer")
            .clone()
    }
}

impl Default for VgaTextScreen {
    fn default() -> Self {
        Self::new()
    }
}

impl MmioDevice for VgaTextScreen {
    fn read(&self, offset: u64) -> u64 {
        let offset = offset as usize;
        let buffer = self.buffer.lock().expect("failed to lock VGA buffer");

        if offset >= buffer.len() {
            return 0;
        }

        buffer[offset] as u64
    }

    fn write(&mut self, offset: u64, value: u64) {
        let offset = offset as usize;
        let mut buffer = self.buffer.lock().expect("failed to lock VGA buffer");

        if offset >= buffer.len() {
            return;
        }

        let byte = (value & 0xFF) as u8;
        buffer[offset] = byte;

        if byte != 0 {
            print!("{}", byte as char);
            io::stdout().flush().expect("failed to flush stdout");
        }
    }
}
