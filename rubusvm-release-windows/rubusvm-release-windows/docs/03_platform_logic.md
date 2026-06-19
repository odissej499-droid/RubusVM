# RubusVM Platform Logic

This chapter describes the hardware platformehind RubusVM: memory map, PCIe, APIC, IOMMU, ACPI, RTC, buses, keyboard controllers, firmware, and boot flow.

## 1. Platform overview

RubusVM is a software-hardware virtualization platform. It emulates a protected x86_64 machine with:

- CPU core
- General-purpose and system registers
- Segmentation
- Paging
- TLB
- Caches
- MTRR/PAT-style memory types
- ACPI tables
- CMOS RTC
- Local APIC
- IO-APIC
- x2APIC MSR path
- PCIe ECAM
- 64-bit BAR
- MSI/MSI-X
- IOMMU
- TPM 2.0 presence
- PS/2 keyboard controller
- USB xHCI keyboard controller
- I2C/I2P keyboard controller
- VGA text UI
- BIOS/Firmware
- Virtual disk

The platform is intentionally designed with isolation boundaries. Guest code cannot access host memory, SMRAM, protected page tables, or device ranges without going through RubusVM checks.

## 2. Memory map

Core physical memory map:

| Range | Purpose |
| --- | --- |
| `0x00000000`-RAM | Guest RAM |
| `0x000F0000` | BIOS/Firmware area |
| `0x00100000` | Default boot image address |
| `0x00300000` | TSS |
| `0x00301000` | Stack top |
| `0x0050000` | PML4 |
| `0x0051000` | PDPT |
| `0x0052000` | PD |
| `0x0053000` | PT |
| `0x0060000` | Test program |
| `0x0070000` | User return target |
| `0x008000` | Syscall handler |
| `0x008100` | Invalid opcode handler |
| `0xD0000000` | NVMe BAR |
| `0xE0000000` | PCIe ECAM |
| `0xE1000000` | USB xHCI keyboard MMIO |
| `0xE1010000` | I2C/I2P keyboard MMIO |
| `0xFEC00000` | IO-APIC |
| `0xFEE00000` | Local APIC |
| `0x000A0000` | SMRAM |

## 3. ACPI tables

ACPI generation is implemented in `src/platform/acpi.rs`.

Generated tables:

- RSDP
- XSDT
- FADT
- MADT
- DMAR

Constants:

| Table | Address |
| --- | --- |
| RSDP | `0x000F0000` |
| XSDT | `0x000F1000` |
| FADT | `0x000F2000` |
| MADT | `0x000F3000` |
| DMAR | `0x000F4000` |

The MADT contains Local APIC and IO-APIC structures. DMAR describes the IOMMU remapping hardware unit.

## 4. CMOS RTC

CMOS RTC is exposed at `0x70`.

It stores:

- Seconds
- Minutes
- Hours

The RTC values are BCD-encoded and read by the firmware self-test.

## 5. PCIe ECAM

PCIe ECAM base:

```text
0xE0000000
```

Region size:

```text
0x10000000
```

Bus stride:

```text
1 MiB
```

Device stride:

```text
32 KiB
```

Function stride:

```text
4 KiB
```

`PciBus::ecam_address(bdf, offset)` calculates the ECAM address for a PCI bus/device/function tuple.

## 6. PCI devices

Implemented PCI device kinds:

- Timer
- VGA
- NVMe
- Generic

NVMe test device:

```text
BDF: 00:02.0
Vendor ID: 0x144D
Device ID: 0xA804
```

BAR0:

```text
0xD0000000
Size: 0x4000
64-bit: yes
Prefetchable: yes
```

## 7. BAR handling

RubusVM supports:

- Memory BAR
- IO BAR
- 64-bit memory BAR
- Prefetchable BAR
- Dynamic BAR reassignment
- MMIO registration when a BAR is mapped

BAR changes return `PciBarChange`, containing:

- Old base
- New MMIO registration

This allows the system bus to register or unregister MMIO ranges when firmware or drivers reprogram BARs.

## 8. MSI and MSI-X

PCI MSI is enabled through `PciBus::enable_msi`.

PCI MSI-X is enabled through `PciBus::enable_msix`.

MSI-X vectors contain:

- Vector number
- Address
- Mask bit

Triggering MSI-X checks:

- Device exists
- MSI-X is enabled
- Vector exists
- Vector is not masked
- Local APIC is accessible

## 9. Local APIC and x2APIC

Local APIC base:

```text
0xFEE00000
```

Region size:

```text
0x400
```

Implemented registers:

- APIC ID
- APIC version
- Task priority
- EOI
- Logical destination
- Spurious interrupt
- Error status
- ICR low/high
- TMR
- ISR
- Current count
- Divide configuration

x2APIC MSR base:

```text
0x800
```

Important x2APIC MSRs:

| MSR | Meaning |
| --- | --- |
| `0x802` | APIC ID |
| `0x803` | Version |
| `0x808` | Task priority |
| `0x80B` | EOI |
| `0x80D` | Logical destination |
| `0x80F` | Error status |
| `0x830` | Interrupt command |

## 10. IO-APIC

IO-APIC base:

```text
0xFEC00000
```

Region size:

```text
0x100
```

The IO-APIC redirection table has 24 entries. Each entry stores:

- Vector
- Delivery mode
- Destination mode
- Delivery status
- Polarity
- Remote IRR
- Trigger mode
- Masked bit
- Destination

IRQ11 is used for the keyboard controller and maps to vector `0x50`.

## 11. IOMMU

IOMMU implementation is in `src/platform/iommu.rs`.

It models Intel VT-d-style structures:

- Context table
- Domain table
- Page table
- Interrupt remap table

IOMMU protects against:

- Unauthorized DMA reads
- Unauthorized DMA writes
- DMA to page tables
- DMA to firmware regions
- Unmapped IOVA ranges
- Unapproved interrupt remapping

Fault vector:

```text
0x51
```

## 12. Keyboard buses

Keyboard controller implementation is in `src/devices/input.rs`.

The keyboard is connected to three buses simultaneously:

1. PS/2 legacy controller
2. USB xHCI controller
3. I2C/I2P controller

### PS/2

Ports:

| Port | Purpose |
| --- | --- |
| `0x60` | Data |
| `0x64` | Status |

Status bit:

```text
0x01 = output full
```

The PS/2 buffer is bounded to 64 scancodes. Attempts to overflow it return an error.

### USB xHCI

MMIO base:

```text
0xE1000000
```

Region size:

```text
0x1000
```

Registers:

| Offset | Purpose |
| --- | --- |
| `0x00` | Event register |
| `0x04` | Event mask |

### I2C/I2P

MMIO base:

```text
0xE1010000
```

Region size:

```text
0x1000
```

Registers:

| Offset | Purpose |
| --- | --- |
| `0x00` | Event register |
| `0x04` | Event mask |

### Interrupt path

Keyboard IRQ:

```text
IRQ11
```

Keyboard vector:

```text
0x50
```

Injection path:

```text
Host key event
  -> PS/2/USB/I2P controller buffer
  -> IO-APIC IRQ11
  -> Local APIC vector 0x50
  -> CPU interrupt pipeline
```

## 13. VGA text UI

VGA text screen is implemented in `src/platform/vga_screen.rs`.

Buffer size:

```text
4096 bytes
```

The UI layer in `src/ui/mod.rs` renders:

- BIOS boot menu
- Selected item with magenta neon animation
- Terminal screen
- Boot transfer screen

Terminal prompt:

```text
&$>
```

Terminal command:

```text
/help
```

## 14. Firmware/BIOS

Firmware implementation is in `src/platform/firmware.rs`.

Firmware base:

```text
0x000F0000
```

Firmware size:

```text
0x10000
```

Default boot address:

```text
0x00100000
```

POST sequence:

1. Start BIOS POST
2. Generate ACPI RSDP/XSDT/FADT/MADT/DMAR
3. Initialize Local APIC and x2APIC
4. Initialize IOMMU domain/context/page table
5. Check TPM 2.0 presence
6. Validate MemoryMap integrity
7. Enumerate PCIe ECAM/NVMe device
8. Enable MSI-X
9. Find `.bin` file on virtual disk
10. Copy `.bin` bytes into RAM
11. Initialize `RIP`, `RSP`, `CR3`, and segment selectors
12. Transfer control to boot image

## 15. Virtual disk

Virtual disk is implemented through `VirtualDisk`.

Supported operations:

- Add file
- Load binary from host path
- List `.bin` files
- Find `.bin` file
- Copy file into RAM
- Boot first `.bin`

The BIOS does not execute arbitrary host files. It copies bytes into guest RAM and transfers control only after POST and memory checks pass.

## 16. CLI launch modes

CLI parser is implemented in `src/cli/parser.rs`.

Modes:

| Mode | Behavior |
| --- | --- |
| `direct` | Copy `--bin` into RAM and boot immediately |
| `interactive` | Open VGA menu and select `.bin` image |

Flags:

```text
--cpu x86_64
--mode direct|interactive
--bin ./my_code.bin
--disk ./disk
--verbose
--help
```

The parser normalizes flags to lowercase and ignores extra spaces.

## 17. Build and release automation

`build.rs` copies the compiled executable to:

```text
target/releases/<DD.MM.yy_HH:mm>.exe
```

Example:

```text
target/releases/19.06.26_14:46.exe
```

The timestamp is generated from the host system clock.

## 18. Hardware self-test

The executable self-test covers:

- Firmware POST
- ACPI tables
- CMOS RTC
- PCIe ECAM
- 64-bit BAR
- MSI-X
- Local APIC
- x2APIC
- IO-APIC
- Keyboard IRQ11 path
- PS/2 buffer
- USB xHCI MMIO
- I2C/I2P MMIO
- IOMMU DMA allow/block
- Interrupt remapping
- EFER/SYSCALL/SYSRET
- SMM/SMRAM
- Paging and TLB invalidation
- VGA menu rendering
- Terminal `/help`
