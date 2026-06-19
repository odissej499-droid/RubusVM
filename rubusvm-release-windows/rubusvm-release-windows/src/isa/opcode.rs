use std::convert::TryFrom;

#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(u8)]
pub enum Opcode {
    HALT = 0x00,
    NOP = 0x01,
    INVLPG = 0x09,
    SYSCALL = 0x0A,
    SYSRET = 0x0B,
    RSM = 0xAA,

    MOV_REG_REG = 0x10,
    MOV_REG_IMM = 0x11,
    LOAD_QWORD = 0x12,
    STORE_QWORD = 0x13,

    ADD = 0x20,
    SUB = 0x21,
    MUL = 0x22,
    DIV = 0x23,
    INC = 0x24,
    DEC = 0x25,

    AND = 0x30,
    OR = 0x31,
    XOR = 0x32,
    NOT = 0x33,
    SHL = 0x34,
    SHR = 0x35,

    JMP = 0x40,
    CMP = 0x41,
    JZ = 0x42,
    JNZ = 0x43,

    PUSH_REG = 0x50,
    POP_REG = 0x51,
    CALL = 0x52,
    RET = 0x53,

    MOV_REG_CR = 0x60,
    MOV_CR_REG = 0x61,

    INT = 0x70,
    IRET = 0x71,

    RDMSR = 0x82,
    WRMSR = 0x83,
}

impl Opcode {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }
}

impl TryFrom<u8> for Opcode {
    type Error = String;

    fn try_from(byte: u8) -> Result<Self, Self::Error> {
        match byte {
            0x00 => Ok(Self::HALT),
            0x01 => Ok(Self::NOP),
            0x09 => Ok(Self::INVLPG),
            0x0A => Ok(Self::SYSCALL),
            0x0B => Ok(Self::SYSRET),
            0xAA => Ok(Self::RSM),

            0x10 => Ok(Self::MOV_REG_REG),

            0x11 => Ok(Self::MOV_REG_IMM),
            0x12 => Ok(Self::LOAD_QWORD),
            0x13 => Ok(Self::STORE_QWORD),

            0x20 => Ok(Self::ADD),
            0x21 => Ok(Self::SUB),
            0x22 => Ok(Self::MUL),
            0x23 => Ok(Self::DIV),
            0x24 => Ok(Self::INC),
            0x25 => Ok(Self::DEC),

            0x30 => Ok(Self::AND),
            0x31 => Ok(Self::OR),
            0x32 => Ok(Self::XOR),
            0x33 => Ok(Self::NOT),
            0x34 => Ok(Self::SHL),
            0x35 => Ok(Self::SHR),

            0x40 => Ok(Self::JMP),
            0x41 => Ok(Self::CMP),
            0x42 => Ok(Self::JZ),
            0x43 => Ok(Self::JNZ),

            0x50 => Ok(Self::PUSH_REG),
            0x51 => Ok(Self::POP_REG),
            0x52 => Ok(Self::CALL),
            0x53 => Ok(Self::RET),

            0x60 => Ok(Self::MOV_REG_CR),
            0x61 => Ok(Self::MOV_CR_REG),

            0x70 => Ok(Self::INT),
            0x71 => Ok(Self::IRET),
            0x82 => Ok(Self::RDMSR),
            0x83 => Ok(Self::WRMSR),

            unknown => Err(format!("unknown opcode: 0x{unknown:02X}")),
        }
    }
}
