use super::core::{CpuCore, DebugAccess};
use crate::isa::decoder::InstructionDecoder;
use crate::isa::instruction::{Instruction, JumpCondition};
use crate::platform::gpr_bank::{RegisterBank, RegisterIndex};

const MAX_INSTRUCTION_BYTES: usize = 10;
const QWORD_SIZE: u64 = 8;

impl CpuCore {
    pub fn step(&mut self) -> Result<(), String> {
        if self.halted {
            return Ok(());
        }

        let rip = self.registers.read(RegisterIndex::Rip);
        if self.check_debug_breakpoint(rip, DebugAccess::Execute) {
            self.raise_exception_with_vector(1)?;
            return Ok(());
        }
        let memory_len = self.bus.len() as u64;

        if rip >= memory_len {
            return Err(format!(
                "RIP out of bounds: rip={rip}, memory_len={memory_len}"
            ));
        }

        let fetch_len = (MAX_INSTRUCTION_BYTES as u64).min(memory_len - rip) as usize;
        let fetched = match self
            .bus
            .read_bytes(rip, fetch_len, &mut self.registers, self.cpl)
        {
            Ok(bytes) => bytes,
            Err(error) => {
                self.note_page_fault_for_cpl(&error);
                return Err(error);
            }
        };

        if self.cpl == 3 && Self::is_privileged_opcode(fetched[0]) {
            self.raise_exception(13)?;
            return Ok(());
        }

        let (instruction, bytes_read) = InstructionDecoder::decode(&fetched)?;

        if bytes_read > fetched.len() {
            return Err(format!(
                "decoded instruction exceeds fetched bytes: bytes_read={bytes_read}, fetched_len={}",
                fetched.len()
            ));
        }

        let next_rip = rip
            .checked_add(bytes_read as u64)
            .ok_or_else(|| format!("RIP overflow: rip={rip}, bytes_read={bytes_read}"))?;
        let return_rip = next_rip;
        self.registers.write(RegisterIndex::Rip, next_rip)?;

        // CR0.PE bit 0 is reserved as the future Protected Mode translation gate.

        match instruction {
            Instruction::Halt => {
                self.halted = true;
                Ok(())
            }
            Instruction::Nop => Ok(()),
            Instruction::MovRegReg { dst, src } => {
                let value = self.registers.read(src);
                self.registers.write(dst, value)
            }
            Instruction::MovRegImm { dst, imm } => self.registers.write(dst, imm),
            Instruction::LoadQword { dst, addr_reg } => {
                let addr = self.registers.read(addr_reg);
                if self.check_debug_breakpoint(addr, DebugAccess::ReadWrite) {
                    self.raise_exception_with_vector(1)?;
                    return Ok(());
                }
                let value = match self.bus.read_qword(addr, &mut self.registers, self.cpl) {
                    Ok(value) => value,
                    Err(error) => {
                        self.note_page_fault_for_cpl(&error);
                        return Err(error);
                    }
                };

                self.registers.write(dst, value)
            }
            Instruction::StoreQword { src, addr_reg } => {
                let addr = self.registers.read(addr_reg);
                if self.check_debug_breakpoint(addr, DebugAccess::Write) {
                    self.raise_exception_with_vector(1)?;
                    return Ok(());
                }
                let value = self.registers.read(src);

                match self
                    .bus
                    .write_qword(addr, value, &mut self.registers, self.cpl)
                {
                    Ok(()) => Ok(()),
                    Err(error) => {
                        self.note_page_fault_for_cpl(&error);
                        Err(error)
                    }
                }
            }
            Instruction::Add { dst, src } => {
                let lhs = self.registers.read(dst);
                let rhs = self.registers.read(src);
                let (result, overflow) = lhs.overflowing_add(rhs);

                self.registers.write(dst, result)?;
                self.update_arithmetic_flags(result, overflow);

                Ok(())
            }
            Instruction::Sub { dst, src } => {
                let lhs = self.registers.read(dst);
                let rhs = self.registers.read(src);
                let (result, borrow) = (lhs.overflowing_sub(rhs), lhs < rhs);

                self.registers.write(dst, result.0)?;
                self.update_arithmetic_flags(result.0, borrow);

                Ok(())
            }
            Instruction::Mul { dst, src } => {
                let lhs = self.registers.read(dst);
                let rhs = self.registers.read(src);
                let (result, overflow) = lhs.overflowing_mul(rhs);

                self.registers.write(dst, result)?;
                self.update_arithmetic_flags(result, overflow);

                Ok(())
            }
            Instruction::Div { dst, src } => {
                let lhs = self.registers.read(dst);
                let rhs = self.registers.read(src);

                if rhs == 0 {
                    self.trigger_interrupt(0)?;
                    return Ok(());
                }

                let quotient = lhs / rhs;
                self.registers.write(dst, quotient)?;
                self.update_logic_flags(quotient);

                Ok(())
            }
            Instruction::Inc { reg } => {
                let value = self.registers.read(reg);
                let (result, _) = value.overflowing_add(1);

                self.registers.write(reg, result)?;
                self.registers.set_flag(RegisterBank::ZF_BIT, result == 0);
                self.registers
                    .set_flag(RegisterBank::SF_BIT, (result >> 63) != 0);

                Ok(())
            }
            Instruction::Dec { reg } => {
                let value = self.registers.read(reg);
                let (result, _) = value.overflowing_sub(1);

                self.registers.write(reg, result)?;
                self.registers.set_flag(RegisterBank::ZF_BIT, result == 0);
                self.registers
                    .set_flag(RegisterBank::SF_BIT, (result >> 63) != 0);

                Ok(())
            }
            Instruction::Cmp { lhs, rhs } => {
                let lhs_value = self.registers.read(lhs);
                let rhs_value = self.registers.read(rhs);
                let (result, _) = lhs_value.overflowing_sub(rhs_value);

                self.update_arithmetic_flags(result, lhs_value < rhs_value);

                Ok(())
            }
            Instruction::And { dst, src } => {
                let lhs = self.registers.read(dst);
                let rhs = self.registers.read(src);
                let result = lhs & rhs;

                self.registers.write(dst, result)?;
                self.update_logic_flags(result);

                Ok(())
            }
            Instruction::Or { dst, src } => {
                let lhs = self.registers.read(dst);
                let rhs = self.registers.read(src);
                let result = lhs | rhs;

                self.registers.write(dst, result)?;
                self.update_logic_flags(result);

                Ok(())
            }
            Instruction::Xor { dst, src } => {
                let lhs = self.registers.read(dst);
                let rhs = self.registers.read(src);
                let result = lhs ^ rhs;

                self.registers.write(dst, result)?;
                self.update_logic_flags(result);

                Ok(())
            }
            Instruction::Not { reg } => {
                let value = self.registers.read(reg);
                self.registers.write(reg, !value)
            }
            Instruction::Shl { reg, count } => {
                if count == 0 {
                    return Ok(());
                }

                let value = self.registers.read(reg);
                let effective_count = count.min(64);
                let result = if effective_count == 64 {
                    0
                } else {
                    value << effective_count
                };
                let carry = if effective_count == 64 {
                    (value & 1) != 0
                } else {
                    ((value >> (64 - effective_count)) & 1) != 0
                };

                self.registers.write(reg, result)?;
                self.update_shift_flags(result, carry);

                Ok(())
            }
            Instruction::Shr { reg, count } => {
                if count == 0 {
                    return Ok(());
                }

                let value = self.registers.read(reg);
                let effective_count = count.min(64);
                let result = if effective_count == 64 {
                    0
                } else {
                    value >> effective_count
                };
                let carry = if effective_count == 64 {
                    ((value >> 63) & 1) != 0
                } else {
                    ((value >> (effective_count - 1)) & 1) != 0
                };

                self.registers.write(reg, result)?;
                self.update_shift_flags(result, carry);

                Ok(())
            }
            Instruction::Jmp { condition, target } => {
                let should_jump = match condition {
                    JumpCondition::Always => true,
                    JumpCondition::Zero => self.registers.get_flag(RegisterBank::ZF_BIT),
                    JumpCondition::NotZero => !self.registers.get_flag(RegisterBank::ZF_BIT),
                };

                if should_jump {
                    self.registers.write(RegisterIndex::Rip, target)?;
                }

                Ok(())
            }
            Instruction::PushReg { src } => {
                let value = self.registers.read(src);
                self.push_qword(value)
            }
            Instruction::PopReg { dst } => {
                let value = self.pop_qword()?;
                self.registers.write(dst, value)
            }
            Instruction::Call { target } => {
                let return_rip = self.registers.read(RegisterIndex::Rip);
                self.push_qword(return_rip)?;
                self.registers.write(RegisterIndex::Rip, target)
            }
            Instruction::Ret => {
                let return_rip = self.pop_qword()?;
                self.registers.write(RegisterIndex::Rip, return_rip)
            }
            Instruction::Invlpg { addr_reg } => {
                let addr = self.registers.read(addr_reg);
                self.bus.invalidate_tlb_page(addr & !0xFFF);
                Ok(())
            }
            Instruction::MovRegCr { dst, src_cr } => {
                let value = self.registers.read(src_cr);
                self.registers.write(dst, value)
            }
            Instruction::MovCrReg { dst_cr, src } => {
                let value = self.registers.read(src);
                self.registers.write(dst_cr, value)?;

                if dst_cr == RegisterIndex::Cr3 {
                    self.bus.invalidate_all_tlb();
                }

                Ok(())
            }
            Instruction::Int { vector } => self.trigger_interrupt(vector),
            Instruction::Rdmsr => self.rdmsr(),
            Instruction::Wrmsr => self.wrmsr(),
            Instruction::Syscall => self.syscall(return_rip),
            Instruction::Sysret => self.sysret(),
            Instruction::Rsm => self.execute_rsm(),
            Instruction::Iret => {
                let rsp = self.registers.read(RegisterIndex::Rsp);
                let candidate_user_rsp = match self.bus.read_qword_with_segment(
                    rsp,
                    &mut self.registers,
                    self.cpl,
                    RegisterIndex::Ss,
                ) {
                    Ok(value) => value,
                    Err(error) => {
                        self.note_page_fault_for_cpl(&error);
                        return Err(error);
                    }
                };
                let return_cpl = self.interrupt_return_cpl.take();

                if self.cpl == 0 && candidate_user_rsp > rsp + QWORD_SIZE * 2 {
                    let user_rsp = self.pop_qword()?;
                    let saved_rflags = self.pop_qword()?;
                    let return_rip = self.pop_qword()?;

                    self.registers.write(RegisterIndex::Rsp, user_rsp)?;
                    self.registers.write(RegisterIndex::Rflags, saved_rflags)?;
                    self.registers.write(RegisterIndex::Rip, return_rip)?;
                    self.cpl = return_cpl.unwrap_or(3);
                    self.external_interrupt_in_flight = false;
                    Ok(())
                } else {
                    let return_rip = self.pop_qword()?;
                    let saved_rflags = self.pop_qword()?;

                    if let Some(old_cpl) = return_cpl {
                        if let Some(old_rsp) = self.interrupt_old_rsp.take() {
                            self.registers.write(RegisterIndex::Rsp, old_rsp)?;
                        }
                        self.cpl = old_cpl;
                    }

                    self.registers.write(RegisterIndex::Rip, return_rip)?;
                    self.registers.write(RegisterIndex::Rflags, saved_rflags)?;
                    self.external_interrupt_in_flight = false;
                    Ok(())
                }
            }
        }
    }

    fn trigger_interrupt(&mut self, vector: u8) -> Result<(), String> {
        self.raise_interrupt_vector(vector)
    }

    fn raise_interrupt_vector(&mut self, vector: u8) -> Result<(), String> {
        let target_cpl = self.bus.interrupt_target_cpl(&self.registers)?;
        self.interrupt_return_cpl = Some(self.cpl);
        if self.cpl > target_cpl {
            let old_rsp = self.registers.read(RegisterIndex::Rsp);
            self.bus
                .switch_to_ring_stack(&mut self.registers, target_cpl)?;
            self.cpl = target_cpl;
            self.interrupt_old_rsp = Some(old_rsp);
        }
        self.bus.trigger_interrupt(vector, &mut self.registers)
    }

    fn rdmsr(&mut self) -> Result<(), String> {
        if self.cpl != 0 {
            self.raise_exception(13)?;
            return Ok(());
        }

        let index = u32::try_from(self.registers.read(RegisterIndex::Rcx) & 0xFFFF_FFFF)
            .map_err(|_| "MSR index overflow".to_string())?;
        let value = self
            .msr
            .get(&index)
            .copied()
            .ok_or_else(|| format!("unknown MSR index: 0x{index:08X}"))?;

        self.registers.write(RegisterIndex::Rax, value)?;
        self.registers.write(RegisterIndex::Rdx, value >> 32)
    }

    fn wrmsr(&mut self) -> Result<(), String> {
        if self.cpl != 0 {
            self.raise_exception(13)?;
            return Ok(());
        }

        let index = u32::try_from(self.registers.read(RegisterIndex::Rcx) & 0xFFFF_FFFF)
            .map_err(|_| "MSR index overflow".to_string())?;
        let low = self.registers.read(RegisterIndex::Rax) & 0xFFFF_FFFF;
        let high = (self.registers.read(RegisterIndex::Rdx) & 0xFFFF_FFFF) << 32;
        self.msr.insert(index, low | high);
        Ok(())
    }

    fn syscall(&mut self, return_rip: u64) -> Result<(), String> {
        if !self.efer_sce_enabled() {
            self.raise_exception(6)?;
            return Ok(());
        }

        let lstar = self
            .msr
            .get(&crate::cpu::core::MSR_LSTAR)
            .copied()
            .ok_or_else(|| "MSR LSTAR is not initialized".to_string())?;
        let fmask = self
            .msr
            .get(&crate::cpu::core::MSR_FMASK)
            .copied()
            .unwrap_or(0);

        self.registers.write(RegisterIndex::Rcx, return_rip)?;
        self.registers.write(
            RegisterIndex::R11,
            self.registers.read(RegisterIndex::Rflags),
        )?;
        self.registers.write(
            RegisterIndex::Rflags,
            self.registers.read(RegisterIndex::Rflags) & !fmask,
        )?;
        self.cpl = 0;
        self.registers.write(RegisterIndex::Rip, lstar)
    }

    fn sysret(&mut self) -> Result<(), String> {
        let target = self.registers.read(RegisterIndex::Rcx);
        let saved_rflags = self.registers.read(RegisterIndex::R11);
        self.registers.write(RegisterIndex::Rflags, saved_rflags)?;
        self.cpl = 3;
        self.registers.write(RegisterIndex::Rip, target)
    }

    fn execute_rsm(&mut self) -> Result<(), String> {
        self.smm.exit(&mut self.registers, &mut self.cpl)
    }

    fn raise_exception(&mut self, vector: u8) -> Result<(), String> {
        self.raise_exception_with_vector(vector)
    }

    fn raise_exception_with_vector(&mut self, vector: u8) -> Result<(), String> {
        let gate = self.bus.interrupt_gate(vector, &self.registers)?;
        self.interrupt_return_cpl = Some(self.cpl);
        if gate.ist != 0 {
            let old_rsp = self.registers.read(RegisterIndex::Rsp);
            self.bus
                .switch_to_ist_stack(&mut self.registers, gate.ist)?;
            self.cpl = gate.dpl;
            self.interrupt_old_rsp = Some(old_rsp);
        } else if self.cpl > 0 {
            self.bus.switch_to_ring0_stack(&mut self.registers)?;
            self.cpl = 0;
        }
        self.bus.trigger_interrupt_raw(vector, &mut self.registers)
    }

    fn note_page_fault_for_cpl(&mut self, error: &str) {
        if error.contains("Page Fault") && self.cpl == 3 {
            self.cpl = 0;
        }
    }

    fn is_privileged_opcode(opcode: u8) -> bool {
        matches!(opcode, 0x00 | 0x09 | 0x60 | 0x61)
    }

    fn update_arithmetic_flags(&mut self, result: u64, overflow: bool) {
        self.update_logic_flags(result);
        self.registers.set_flag(RegisterBank::CF_BIT, overflow);
    }

    fn update_logic_flags(&mut self, result: u64) {
        self.registers.set_flag(RegisterBank::CF_BIT, false);
        self.registers.set_flag(RegisterBank::ZF_BIT, result == 0);
        self.registers
            .set_flag(RegisterBank::SF_BIT, (result >> 63) != 0);
    }

    fn update_shift_flags(&mut self, result: u64, carry: bool) {
        self.registers.set_flag(RegisterBank::CF_BIT, carry);
        self.registers.set_flag(RegisterBank::ZF_BIT, result == 0);
        self.registers
            .set_flag(RegisterBank::SF_BIT, (result >> 63) != 0);
    }

    fn push_qword(&mut self, value: u64) -> Result<(), String> {
        let rsp = self.registers.read(RegisterIndex::Rsp);
        let new_rsp = rsp
            .checked_sub(QWORD_SIZE)
            .ok_or_else(|| format!("stack underflow: rsp={rsp}"))?;
        let stack_end = self.bus.len() as u64;

        if new_rsp
            .checked_add(QWORD_SIZE)
            .map_or(true, |end| end > stack_end)
        {
            return Err(format!(
                "stack write out of bounds: addr={new_rsp}, size={QWORD_SIZE}, memory_len={stack_end}"
            ));
        }

        self.registers.write(RegisterIndex::Rsp, new_rsp)?;
        match self.bus.write_qword_with_segment(
            new_rsp,
            value,
            &mut self.registers,
            self.cpl,
            RegisterIndex::Ss,
        ) {
            Ok(()) => Ok(()),
            Err(error) => {
                self.note_page_fault_for_cpl(&error);
                Err(error)
            }
        }
    }

    fn pop_qword(&mut self) -> Result<u64, String> {
        let rsp = self.registers.read(RegisterIndex::Rsp);
        let stack_end = self.bus.len() as u64;

        if rsp
            .checked_add(QWORD_SIZE)
            .map_or(true, |end| end > stack_end)
        {
            return Err(format!(
                "stack read out of bounds: addr={rsp}, size={QWORD_SIZE}, memory_len={stack_end}"
            ));
        }

        let value = match self.bus.read_qword_with_segment(
            rsp,
            &mut self.registers,
            self.cpl,
            RegisterIndex::Ss,
        ) {
            Ok(value) => value,
            Err(error) => {
                self.note_page_fault_for_cpl(&error);
                return Err(error);
            }
        };
        let new_rsp = rsp
            .checked_add(QWORD_SIZE)
            .ok_or_else(|| format!("stack pointer overflow: rsp={rsp}"))?;

        self.registers.write(RegisterIndex::Rsp, new_rsp)?;
        Ok(value)
    }

    pub fn poll_local_apic(&mut self) -> Result<bool, String> {
        let vector = {
            self.local_apic
                .lock()
                .map_err(|_| "failed to lock local APIC".to_string())?
                .take_interrupt()
        };

        if let Some(vector) = vector {
            self.external_interrupt_in_flight = true;
            self.raise_interrupt_vector(vector)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn step_with_external_interrupts(&mut self) -> Result<(), String> {
        self.step()?;

        if !self.halted {
            self.poll_external_interrupts()?;
        }

        Ok(())
    }

    fn poll_external_interrupts(&mut self) -> Result<(), String> {
        let (Some(timer), Some(pic)) = (&self.external_timer, &self.external_pic) else {
            return Ok(());
        };

        let timer_fired = timer
            .lock()
            .map_err(|_| "failed to lock hardware timer".to_string())?
            .tick();

        if timer_fired {
            pic.lock()
                .map_err(|_| "failed to lock PIC".to_string())?
                .raise_irq(0);
        }

        if self.external_interrupt_in_flight {
            return Ok(());
        }

        let vector = pic
            .lock()
            .map_err(|_| "failed to lock PIC".to_string())?
            .check_interrupt();

        if let Some(vector) = vector {
            self.external_interrupt_in_flight = true;
            self.trigger_interrupt(vector)?;
        }

        Ok(())
    }

    pub fn run_limited(&mut self, max_steps: usize) -> Result<usize, String> {
        let mut executed = 0;

        while executed < max_steps && !self.halted {
            self.step_with_external_interrupts()?;
            executed += 1;
        }

        Ok(executed)
    }

    pub fn run(&mut self) -> Result<(), String> {
        while !self.halted {
            self.step_with_external_interrupts()?;
        }

        Ok(())
    }
}
