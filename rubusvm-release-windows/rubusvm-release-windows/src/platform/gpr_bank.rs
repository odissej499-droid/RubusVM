use std::convert::TryFrom;

const REGISTER_COUNT: usize = 31;

pub const CF_BIT: u8 = 0;
pub const ZF_BIT: u8 = 6;
pub const SF_BIT: u8 = 7;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(u8)]
pub enum RegisterIndex {
    Rax = 0,
    Rbx = 1,
    Rcx = 2,
    Rdx = 3,
    Rsi = 4,
    Rdi = 5,
    Rbp = 6,
    Rsp = 7,
    R8 = 8,
    R9 = 9,
    R10 = 10,
    R11 = 11,
    R12 = 12,
    R13 = 13,
    R14 = 14,
    R15 = 15,
    Rip = 16,
    Rflags = 17,
    Cr0 = 18,
    Cr2 = 19,
    Cr3 = 20,
    Cr4 = 21,
    Gdtr = 22,
    Idtr = 23,
    Tr = 24,
    Es = 25,
    Cs = 26,
    Ss = 27,
    Ds = 28,
    Fs = 29,
    Gs = 30,
}

impl RegisterIndex {
    pub const fn as_usize(self) -> usize {
        self as usize
    }

    pub const fn from_usize(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::Rax),
            1 => Some(Self::Rbx),
            2 => Some(Self::Rcx),
            3 => Some(Self::Rdx),
            4 => Some(Self::Rsi),
            5 => Some(Self::Rdi),
            6 => Some(Self::Rbp),
            7 => Some(Self::Rsp),
            8 => Some(Self::R8),
            9 => Some(Self::R9),
            10 => Some(Self::R10),
            11 => Some(Self::R11),
            12 => Some(Self::R12),
            13 => Some(Self::R13),
            14 => Some(Self::R14),
            15 => Some(Self::R15),
            16 => Some(Self::Rip),
            17 => Some(Self::Rflags),
            18 => Some(Self::Cr0),
            19 => Some(Self::Cr2),
            20 => Some(Self::Cr3),
            21 => Some(Self::Cr4),
            22 => Some(Self::Gdtr),
            23 => Some(Self::Idtr),
            24 => Some(Self::Tr),
            25 => Some(Self::Es),
            26 => Some(Self::Cs),
            27 => Some(Self::Ss),
            28 => Some(Self::Ds),
            29 => Some(Self::Fs),
            30 => Some(Self::Gs),
            _ => None,
        }
    }
}

impl TryFrom<u64> for RegisterIndex {
    type Error = String;

    fn try_from(index: u64) -> Result<Self, Self::Error> {
        let index =
            usize::try_from(index).map_err(|_| format!("invalid register index: {index}"))?;

        Self::from_usize(index).ok_or_else(|| format!("invalid register index: {index}"))
    }
}

pub struct RegisterBank {
    registers: [u64; REGISTER_COUNT],
}

impl RegisterBank {
    pub const CF_BIT: u8 = 0;
    pub const ZF_BIT: u8 = 6;
    pub const SF_BIT: u8 = 7;

    pub const fn new() -> Self {
        Self {
            registers: [0; REGISTER_COUNT],
        }
    }

    pub fn read(&self, index: RegisterIndex) -> u64 {
        self.registers[index.as_usize()]
    }

    pub fn write(&mut self, index: RegisterIndex, value: u64) -> Result<(), String> {
        let slot = self
            .registers
            .get_mut(index.as_usize())
            .ok_or_else(|| format!("invalid register index: {index:?}"))?;

        *slot = value;
        Ok(())
    }

    pub fn try_read(&self, index: u64) -> Result<u64, String> {
        Ok(self.read(RegisterIndex::try_from(index)?))
    }

    pub fn try_write(&mut self, index: u64, value: u64) -> Result<(), String> {
        self.write(RegisterIndex::try_from(index)?, value)
    }

    pub fn registers(&self) -> &[u64; REGISTER_COUNT] {
        &self.registers
    }

    pub fn set_flag(&mut self, flag_bit: u8, value: bool) {
        let Some(mask) = Self::flag_mask(flag_bit) else {
            return;
        };

        let flags_index = RegisterIndex::Rflags.as_usize();
        let flags = self.registers[flags_index];
        self.registers[flags_index] = if value { flags | mask } else { flags & !mask };
    }

    pub fn get_flag(&self, flag_bit: u8) -> bool {
        let Some(mask) = Self::flag_mask(flag_bit) else {
            return false;
        };

        self.registers[RegisterIndex::Rflags.as_usize()] & mask != 0
    }

    const fn flag_mask(flag_bit: u8) -> Option<u64> {
        if flag_bit < 64 {
            Some(1_u64 << flag_bit)
        } else {
            None
        }
    }
}

impl Default for RegisterBank {
    fn default() -> Self {
        Self::new()
    }
}
