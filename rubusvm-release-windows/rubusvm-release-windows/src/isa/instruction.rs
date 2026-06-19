use crate::platform::gpr_bank::RegisterIndex;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JumpCondition {
    Always,
    Zero,
    NotZero,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Instruction {
    Halt,
    Nop,
    Invlpg {
        addr_reg: RegisterIndex,
    },

    MovRegReg {
        dst: RegisterIndex,
        src: RegisterIndex,
    },
    MovRegImm {
        dst: RegisterIndex,
        imm: u64,
    },
    LoadQword {
        dst: RegisterIndex,
        addr_reg: RegisterIndex,
    },
    StoreQword {
        src: RegisterIndex,
        addr_reg: RegisterIndex,
    },

    Add {
        dst: RegisterIndex,
        src: RegisterIndex,
    },
    Sub {
        dst: RegisterIndex,
        src: RegisterIndex,
    },
    Mul {
        dst: RegisterIndex,
        src: RegisterIndex,
    },
    Div {
        dst: RegisterIndex,
        src: RegisterIndex,
    },
    Inc {
        reg: RegisterIndex,
    },
    Dec {
        reg: RegisterIndex,
    },

    And {
        dst: RegisterIndex,
        src: RegisterIndex,
    },
    Or {
        dst: RegisterIndex,
        src: RegisterIndex,
    },
    Xor {
        dst: RegisterIndex,
        src: RegisterIndex,
    },
    Not {
        reg: RegisterIndex,
    },
    Shl {
        reg: RegisterIndex,
        count: u8,
    },
    Shr {
        reg: RegisterIndex,
        count: u8,
    },

    Jmp {
        condition: JumpCondition,
        target: u64,
    },
    PushReg {
        src: RegisterIndex,
    },
    PopReg {
        dst: RegisterIndex,
    },
    Call {
        target: u64,
    },
    Ret,
    MovRegCr {
        dst: RegisterIndex,
        src_cr: RegisterIndex,
    },
    MovCrReg {
        dst_cr: RegisterIndex,
        src: RegisterIndex,
    },
    Int {
        vector: u8,
    },
    Iret,
    Rdmsr,
    Wrmsr,
    Syscall,
    Sysret,
    Rsm,
    Cmp {
        lhs: RegisterIndex,
        rhs: RegisterIndex,
    },
}
