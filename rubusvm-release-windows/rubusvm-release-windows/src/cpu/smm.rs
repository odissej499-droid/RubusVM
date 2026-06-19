use crate::platform::gpr_bank::{RegisterBank, RegisterIndex};

pub const SMRAM_BASE_ADDRESS: u64 = 0x000A_0000;
pub const SMRAM_SIZE: usize = 0x20000;
pub const SMI_HANDLER_OFFSET: u64 = 0x8000;

#[derive(Clone, Debug)]
pub struct SavedSmmContext {
    registers: [u64; 31],
    cpl: u8,
    rip: u64,
}

impl SavedSmmContext {
    pub fn saved_rip(&self) -> u64 {
        self.rip
    }
}

#[derive(Clone, Debug)]
pub struct SmmState {
    smm_mode: bool,
    saved_context: Option<SavedSmmContext>,
}

impl SmmState {
    pub fn new() -> Self {
        Self {
            smm_mode: false,
            saved_context: None,
        }
    }

    pub fn smm_mode(&self) -> bool {
        self.smm_mode
    }

    pub fn enter(
        &mut self,
        registers: &mut RegisterBank,
        cpl: u8,
        handler: u64,
    ) -> SavedSmmContext {
        let mut saved_registers = [0_u64; 31];
        for index in 0..31 {
            if let Some(register) = RegisterIndex::from_usize(index) {
                saved_registers[index] = registers.read(register);
            }
        }

        let context = SavedSmmContext {
            registers: saved_registers,
            cpl,
            rip: registers.read(RegisterIndex::Rip),
        };
        self.saved_context = Some(context.clone());
        self.smm_mode = true;
        registers
            .write(RegisterIndex::Rip, SMRAM_BASE_ADDRESS + handler)
            .expect("Rip is a valid register index");
        context
    }

    pub fn exit(&mut self, registers: &mut RegisterBank, cpl: &mut u8) -> Result<(), String> {
        let context = self
            .saved_context
            .take()
            .ok_or_else(|| "SMM context is not saved".to_string())?;

        for index in 0..31 {
            if let Some(register) = RegisterIndex::from_usize(index) {
                registers.write(register, context.registers[index])?;
            }
        }
        *cpl = context.cpl;
        self.smm_mode = false;
        Ok(())
    }
}

impl Default for SmmState {
    fn default() -> Self {
        Self::new()
    }
}
