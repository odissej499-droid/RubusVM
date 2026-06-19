use super::instruction::{Instruction, JumpCondition};
use super::opcode::Opcode;
use crate::platform::gpr_bank::RegisterIndex;
use std::convert::TryFrom;

const OPCODE_SIZE: usize = 1;
const REG_SIZE: usize = 1;
const U64_SIZE: usize = 8;

pub struct InstructionDecoder;

impl InstructionDecoder {
    pub fn decode(bytes: &[u8]) -> Result<(Instruction, usize), String> {
        decode(bytes)
    }
}

pub fn decode(bytes: &[u8]) -> Result<(Instruction, usize), String> {
    let opcode = read_opcode(bytes, 0)?;

    match opcode {
        Opcode::HALT => Ok((Instruction::Halt, 1)),
        Opcode::NOP => Ok((Instruction::Nop, 1)),
        Opcode::INVLPG => {
            decode_one_register(bytes, |addr_reg| Ok((Instruction::Invlpg { addr_reg }, 2)))
        }
        Opcode::SYSCALL => Ok((Instruction::Syscall, 1)),
        Opcode::SYSRET => Ok((Instruction::Sysret, 1)),
        Opcode::RSM => Ok((Instruction::Rsm, 1)),

        Opcode::MOV_REG_REG => decode_two_registers(bytes, |dst, src| {
            Ok((Instruction::MovRegReg { dst, src }, 3))
        }),
        Opcode::MOV_REG_IMM => {
            let dst = read_register(bytes, OPCODE_SIZE, "mov_reg_imm destination register")?;
            let imm = read_u64_le(bytes, OPCODE_SIZE + REG_SIZE, "mov_reg_imm immediate value")?;

            Ok((Instruction::MovRegImm { dst, imm }, 10))
        }
        Opcode::LOAD_QWORD => decode_two_registers(bytes, |dst, addr_reg| {
            Ok((Instruction::LoadQword { dst, addr_reg }, 3))
        }),
        Opcode::STORE_QWORD => decode_two_registers(bytes, |src, addr_reg| {
            Ok((Instruction::StoreQword { src, addr_reg }, 3))
        }),

        Opcode::ADD => {
            decode_two_registers(bytes, |dst, src| Ok((Instruction::Add { dst, src }, 3)))
        }
        Opcode::SUB => {
            decode_two_registers(bytes, |dst, src| Ok((Instruction::Sub { dst, src }, 3)))
        }
        Opcode::MUL => {
            decode_two_registers(bytes, |dst, src| Ok((Instruction::Mul { dst, src }, 3)))
        }
        Opcode::DIV => {
            decode_two_registers(bytes, |dst, src| Ok((Instruction::Div { dst, src }, 3)))
        }
        Opcode::INC => decode_one_register(bytes, |reg| Ok((Instruction::Inc { reg }, 2))),
        Opcode::DEC => decode_one_register(bytes, |reg| Ok((Instruction::Dec { reg }, 2))),

        Opcode::AND => {
            decode_two_registers(bytes, |dst, src| Ok((Instruction::And { dst, src }, 3)))
        }
        Opcode::OR => decode_two_registers(bytes, |dst, src| Ok((Instruction::Or { dst, src }, 3))),
        Opcode::XOR => {
            decode_two_registers(bytes, |dst, src| Ok((Instruction::Xor { dst, src }, 3)))
        }
        Opcode::NOT => decode_one_register(bytes, |reg| Ok((Instruction::Not { reg }, 2))),
        Opcode::SHL => {
            decode_register_and_u8(bytes, |reg, count| Ok((Instruction::Shl { reg, count }, 3)))
        }
        Opcode::SHR => {
            decode_register_and_u8(bytes, |reg, count| Ok((Instruction::Shr { reg, count }, 3)))
        }

        Opcode::JMP => decode_jump(bytes, JumpCondition::Always, "jmp target"),
        Opcode::JZ => decode_jump(bytes, JumpCondition::Zero, "jz target"),
        Opcode::JNZ => decode_jump(bytes, JumpCondition::NotZero, "jnz target"),
        Opcode::PUSH_REG => decode_one_register(bytes, |src| Ok((Instruction::PushReg { src }, 2))),
        Opcode::POP_REG => decode_one_register(bytes, |dst| Ok((Instruction::PopReg { dst }, 2))),
        Opcode::CALL => decode_call(bytes),
        Opcode::RET => Ok((Instruction::Ret, 1)),
        Opcode::MOV_REG_CR => decode_control_register_pair(bytes, |dst, src_cr| {
            Ok((Instruction::MovRegCr { dst, src_cr }, 3))
        }),
        Opcode::MOV_CR_REG => decode_cr_register_pair(bytes, |dst_cr, src| {
            Ok((Instruction::MovCrReg { dst_cr, src }, 3))
        }),
        Opcode::INT => {
            let vector = read_byte(bytes, OPCODE_SIZE, "interrupt vector")?;
            Ok((Instruction::Int { vector }, 2))
        }
        Opcode::IRET => Ok((Instruction::Iret, 1)),
        Opcode::RDMSR => Ok((Instruction::Rdmsr, 1)),
        Opcode::WRMSR => Ok((Instruction::Wrmsr, 1)),
        Opcode::CMP => {
            decode_two_registers(bytes, |lhs, rhs| Ok((Instruction::Cmp { lhs, rhs }, 3)))
        }
    }
}

fn decode_one_register(
    bytes: &[u8],
    build: impl FnOnce(RegisterIndex) -> Result<(Instruction, usize), String>,
) -> Result<(Instruction, usize), String> {
    let reg = read_register(bytes, OPCODE_SIZE, "single-register operand")?;
    build(reg)
}

fn decode_two_registers(
    bytes: &[u8],
    build: impl FnOnce(RegisterIndex, RegisterIndex) -> Result<(Instruction, usize), String>,
) -> Result<(Instruction, usize), String> {
    let first = read_register(bytes, OPCODE_SIZE, "first register operand")?;
    let second = read_register(bytes, OPCODE_SIZE + REG_SIZE, "second register operand")?;

    build(first, second)
}

fn decode_control_register_pair(
    bytes: &[u8],
    build: impl FnOnce(RegisterIndex, RegisterIndex) -> Result<(Instruction, usize), String>,
) -> Result<(Instruction, usize), String> {
    let first = read_register(bytes, OPCODE_SIZE, "general register operand")?;
    let control_register =
        read_register(bytes, OPCODE_SIZE + REG_SIZE, "control register operand")?;

    if !is_control_register(control_register) {
        return Err(format!(
            "invalid control register operand: {control_register:?}"
        ));
    }

    build(first, control_register)
}

fn decode_cr_register_pair(
    bytes: &[u8],
    build: impl FnOnce(RegisterIndex, RegisterIndex) -> Result<(Instruction, usize), String>,
) -> Result<(Instruction, usize), String> {
    let control_register = read_register(bytes, OPCODE_SIZE, "control register operand")?;
    let general_register =
        read_register(bytes, OPCODE_SIZE + REG_SIZE, "general register operand")?;

    if !is_control_register(control_register) {
        return Err(format!(
            "invalid control register operand: {control_register:?}"
        ));
    }

    build(control_register, general_register)
}

fn decode_register_and_u8(
    bytes: &[u8],
    build: impl FnOnce(RegisterIndex, u8) -> Result<(Instruction, usize), String>,
) -> Result<(Instruction, usize), String> {
    let reg = read_register(bytes, OPCODE_SIZE, "shift register operand")?;
    let count = read_byte(bytes, OPCODE_SIZE + REG_SIZE, "shift count")?;

    build(reg, count)
}

fn decode_jump(
    bytes: &[u8],
    condition: JumpCondition,
    name: &str,
) -> Result<(Instruction, usize), String> {
    let target = read_u64_le(bytes, OPCODE_SIZE, name)?;

    Ok((Instruction::Jmp { condition, target }, 9))
}

fn decode_call(bytes: &[u8]) -> Result<(Instruction, usize), String> {
    let target = read_u64_le(bytes, OPCODE_SIZE, "call target")?;

    Ok((Instruction::Call { target }, 9))
}

fn is_control_register(register: RegisterIndex) -> bool {
    matches!(
        register,
        RegisterIndex::Cr0
            | RegisterIndex::Cr2
            | RegisterIndex::Cr3
            | RegisterIndex::Cr4
            | RegisterIndex::Gdtr
    )
}

fn read_opcode(bytes: &[u8], offset: usize) -> Result<Opcode, String> {
    let byte = read_byte(bytes, offset, "opcode")?;
    Opcode::try_from(byte)
}

fn read_register(bytes: &[u8], offset: usize, name: &str) -> Result<RegisterIndex, String> {
    let raw = read_byte(bytes, offset, name)?;
    RegisterIndex::try_from(u64::from(raw))
}

fn read_byte(bytes: &[u8], offset: usize, name: &str) -> Result<u8, String> {
    bytes.get(offset).copied().ok_or_else(|| {
        format!(
            "{name} out of bounds: offset={offset}, length={}",
            bytes.len()
        )
    })
}

fn read_u64_le(bytes: &[u8], offset: usize, name: &str) -> Result<u64, String> {
    let end = offset
        .checked_add(U64_SIZE)
        .ok_or_else(|| format!("{name} range overflow: offset={offset}"))?;

    if end > bytes.len() {
        return Err(format!(
            "{name} out of bounds: offset={offset}, size={U64_SIZE}, length={}",
            bytes.len()
        ));
    }

    let mut value = [0_u8; U64_SIZE];
    value.copy_from_slice(&bytes[offset..end]);
    Ok(u64::from_le_bytes(value))
}
