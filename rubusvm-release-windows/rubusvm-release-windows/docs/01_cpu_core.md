# RubusVM CPU Core Architecture

RubusVM implements a protected x86_64-oriented virtual CPU core with explicit hardware boundaries between user code, supervisor code, interrupt handling, debug monitoring, and system management mode.

## 1. CPU identity and protection model

RubusVM exposes the following CPU privilege model:

| Level | Name | Usage |
| --- | --- | --- |
| Ring -2 | SMM | System Management Mode, hidden from normal software |
| Ring 0 | Kernel | Firmware, interrupt handlers, privileged CPU instructions |
| Ring 1 | Reserved | Optional hypervisor/service layer |
| Ring 2 | Reserved | Optional isolated driver layer |
| Ring 3 | User | Unprivileged guest applications |

The active privilege level is stored in `CpuCore::cpl`. Ring 3 code cannot execute privileged opcodes. When a privileged opcode is executed from Ring 3, RubusVM raises `#UD`/`#GP` through the IDT path instead of allowing direct access to host resources.

## 2. Register bank

General-purpose and system registers are implemented in `src/platform/gpr_bank.rs`.

Registers:

- `RAX`
- `RBX`
- `RCX`
- `RDX`
- `RSI`
- `RDI`
- `RBP`
- `RSP`
- `R8`-`R15`
- `RIP`
- `RFLAGS`
- `CR0`
- `CR2`
- `CR3`
- `CR4`
- `GDTR`
- `IDTR`
- `TR`
- `ES`
- `CS`
- `SS`
- `DS`
- `FS`
- `GS`

Segment registers are explicitly modelled so that RubusVM can validate selector-based memory access and future GDT/LDT behavior.

## 3. ALU instruction set

The instruction decoder and executor are located in `src/isa/`. The current RubusVM instruction set contains 20 core operations:

1. `HALT`
2. `NOP`
3. `MOV reg, reg`
4. `MOV reg, imm`
5. `LOAD qword`
6. `STORE qword`
7. `ADD`
8. `SUB`
9. `MUL`
10. `DIV`
11. `INC`
12. `DEC`
13. `CMP`
14. `AND`
15. `OR`
16. `XOR`
17. `NOT`
18. `SHL`
19. `SHR`
20. `JMP/Jcc`

The executor updates `ZF`, `SF`, and arithmetic overflow state where required. Page faults and privileged instruction violations are reported through the same exception path used by hardware.

## 4. Debug registers DR0-DR7

RubusVM models hardware breakpoints through debug registers:

- `DR0`-`DR3`: breakpoint addresses
- `DR6`: debug status
- `DR7`: debug control

The current public API exposes `set_debug_register(index, value)` and `debug_register(index)`. Values outside the supported debug register set return an error. When execution reaches a configured breakpoint, the CPU raises `#DB` vector 1.

## 5. Exceptions

RubusVM implements the core exception path used by firmware, paging, segmentation, and instruction execution.

Important exceptions:

| Vector | Exception | Source |
| --- | --- | --- |
| 0 | `#DE` Divide Error | division by zero |
| 1 | `#DB` Debug | DR0-DR7 breakpoint |
| 6 | `#UD` Invalid Opcode | unknown or privileged opcode |
| 13 | `#GP` General Protection | segmentation, IOMMU, privilege violation |
| 14 | `#PF` Page Fault | paging violation |

`CR2` records the faulting linear address for `#PF`. The IDT gate descriptor writer in `src/platform/idt.rs` encodes interrupt and trap gates.

## 6. Paging and privilege

Paging is enabled through `CR0.PG` and `CR3`. The system bus translates linear addresses through a four-level page table model:

1. PML4
2. PDPT
3. PD
4. PT

Page flags include:

- Present
- Read/Write
- User/Supervisor
- NX

The system bus maintains a bounded TLB with statistics. `INVLPG` invalidates one page and resets the relevant TLB entry. Full TLB invalidation is also supported.

## 7. SMM and SMRAM

System Management Mode is implemented in `src/cpu/smm.rs`.

SMM is treated as Ring -2. Entering SMM saves the current RIP, CPL, and core context into hidden SMRAM. Normal guest code cannot read or write SMRAM through ordinary memory access. Exiting SMM is performed with `RSM`, restoring the saved context.

SMRAM base constant:

```text
0x000A0000
```

SMRAM size:

```text
0x20000
```

## 8. MSRs and x2APIC

RubusVM implements core MSRs:

- `EFER`
- `STAR`
- `LSTAR`
- `FMASK`
- x2APIC MSR range

`EFER.SCE` enables `SYSCALL`. `LSTAR` stores the syscall target. `SYSRET` returns from Ring 0 syscall handling to Ring 3.

The x2APIC MSR path is implemented through `LocalApic::read_msr/write_msr`.

## 9. Interrupt delivery

Interrupts enter the CPU through:

- Local APIC pending queue
- IO-APIC redirection table
- PCI MSI
- PCI MSI-X
- Keyboard IRQ11 path
- IOMMU interrupt remapping

The CPU can poll the Local APIC and receive the next pending vector. IO-APIC IRQ11 is reserved for the isolated keyboard controller.

## 10. Hardware self-test coverage

The executable self-test verifies:

- ACPI and CMOS RTC initialization
- PCIe ECAM and 64-bit BAR mapping
- APIC/x2APIC/IO-APIC/MSI-X delivery
- EFER/SYSCALL/SYSRET transition
- SMM/SMRAM save and restore
- IOMMU VT-d-style DMA isolation
- Firmware POST and virtual disk boot image transfer
- PS/2, USB xHCI, and I2C/I2P keyboard interrupt delivery
