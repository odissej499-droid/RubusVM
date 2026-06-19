# RubusVM

RubusVM is a Russian authorial software-hardware platform for protected x86_64 virtualization. The project implements CPU core logic, paging, segmentation, ACPI, APIC/x2APIC, IO-APIC, PCIe ECAM, 64-bit BAR, MSI/MSI-X, IOMMU, TPM 2.0 presence, firmware/BIOS, virtual disk boot, VGA menu, terminal UI, and isolated keyboard input through PS/2, USB xHCI, and I2C/I2P buses.

## Legal notice

Read `LICENSE_RU.md` and `LICENSE_EN.md` before using, modifying, or publishing RubusVM. Commercial sale, rental, commercial services, commercial contracts, and false authorship claims are prohibited. Personal and educational use is allowed. Free open-source publication of modifications is allowed only with attribution and without commercial benefit.

## Project structure

```text
src/
  cli/
    parser.rs        robust CLI parser
  cpu/
    core.rs          protected CPU core
    execute.rs       ALU and instruction executor
    smm.rs           SMM/SMRAM context save and restore
  devices/
    input.rs         PS/2, USB xHCI, I2C/I2P keyboard stack
  isa/
    decoder.rs       instruction decoder
    instruction.rs   instruction model
    opcode.rs        opcode constants
  platform/
    acpi.rs          RSDP/XSDT/FADT/MADT/DMAR and CMOS RTC
    apic.rs          Local APIC, x2APIC, IO-APIC
    firmware.rs      BIOS/Firmware and virtual disk boot
    gpr_bank.rs      general-purpose, control, debug, segment registers
    iommu.rs         VT-d-style DMA and interrupt isolation
    memory_map.rs    RAM, MMIO, SMRAM abstraction
    pci.rs           PCIe ECAM, BAR, MSI/MSI-X
    ram_storage.rs   bounded guest RAM
    segmentation.rs  x86-style segment descriptors
    system_bus.rs    paging, TLB, caches, MTRR, bus access
    timer.rs         hardware timer
    tpm.rs           TPM 2.0 presence model
    vga_screen.rs    VGA text buffer
  ui/
    mod.rs           VGA menu, animation, terminal
  main.rs            total hardware self-test and launcher
docs/
  01_cpu_core.md
  02_memory_subsystem.md
  03_platform_logic.md
LICENSE_RU.md
LICENSE_EN.md
README.md
build.rs
```

## Build

RubusVM uses Cargo.

```bash
cargo build
```

The build script automatically copies the compiled executable to a timestamped release file under `target/releases/`.

Example output file:

```text
target/releases/19.06.26_14:46.exe
```

The timestamp format is:

```text
DD.MM.yy_HH:mm
```

For an optimized release build:

```bash
cargo build --release
```

The same timestamped `.exe` copy logic is applied by `build.rs`.

## Run the hardware self-test

Run the executable without arguments:

```bash
cargo run
```

The self-test initializes the full platform and verifies:

- Firmware POST
- ACPI RSDP/XSDT/FADT/MADT/DMAR
- CMOS RTC
- PCIe ECAM
- 64-bit prefetchable NVMe BAR
- MSI-X
- Local APIC
- x2APIC
- IO-APIC
- Keyboard IRQ11 delivery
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

Expected final line:

```text
final architectural hardware self-test: PASS
```

## CLI usage

Run help:

```bash
lkgr_vm --help
```

Direct mode with a `.bin` image:

```bash
lkgr_vm --mode direct --bin ./my_code.bin
```

Direct mode with explicit CPU flag:

```bash
lkgr_vm --cpu x86_64 --mode direct --bin ./kernel.bin
```

Interactive VGA menu mode:

```bash
lkgr_vm --mode interactive
```

Optional virtual disk directory or image:

```bash
lkgr_vm --mode interactive --disk ./virtual_disk
```

Verbose mode:

```bash
lkgr_vm --mode direct --bin ./boot.bin --verbose
```

The parser accepts flags with dashes, extra spaces, and case-insensitive flag names.

Supported flags:

| Flag | Description |
| --- | --- |
| `--cpu x86_64` | CPU architecture. Only `x86_64` is supported. |
| `--mode direct` | Copy `--bin` into RAM and transfer control through BIOS. |
| `--mode interactive` | Open VGA menu when no binary is provided. |
| `--bin path` | Boot image for direct mode. |
| `--disk path` | Optional virtual disk directory or image. |
| `--verbose` | Print POST and launch diagnostics. |
| `--help` | Print CLI help. |

## Direct boot mode

Direct mode performs the following pipeline:

1. Parse CLI arguments.
2. Create a virtual disk.
3. Add `--bin` as a `.bin` file.
4. Run BIOS/Firmware POST.
5. Generate ACPI tables.
6. Initialize APIC/x2APIC.
7. Initialize IOMMU.
8. Check TPM 2.0 presence.
9. Validate MemoryMap.
10. Enumerate PCIe ECAM/NVMe.
11. Copy the `.bin` image into RAM at `0x00100000`.
12. Set `RIP`, `RSP`, `CR3`, and segment selectors.
13. Transfer control to the boot image.

Example:

```bash
cargo run -- --mode direct --bin ./boot.bin
```

## Interactive VGA menu

Interactive mode opens an emulated VGA text UI.

Menu controls:

| Key | Action |
| --- | --- |
| Up arrow | Move selection up |
| Down arrow | Move selection down |
| Enter | Boot selected `.bin` file |
| `T` | Open virtual terminal |
| `Esc` | Return from terminal to menu |

The selected item is animated with a magenta neon highlight. The highlight alternates between bright magenta shades while the menu is active.

The menu shows all `.bin` files available on the virtual disk. If no `.bin` files are present, the menu displays a clear empty-disk message.

## Virtual terminal

Press `T` in the VGA menu to open the virtual terminal.

Prompt:

```text
&$>
```

Mandatory command:

```text
/help
```

Other useful commands:

```text
/disks
/irq
/settings
/post
/exit
```

Example terminal output:

```text
commands: /help, /disks, /irq, /settings, /post, /exit
```

The terminal reports available `.bin` files, IRQ11 routing, CPU settings, ACPI/PCIe/IOMMU settings, and POST status.

## Keyboard input architecture

RubusVM implements an isolated keyboard stack connected to three buses:

1. PS/2 legacy controller
2. USB xHCI controller
3. I2C/I2P low-level system bus

Host key injection produces a scancode event. The event is stored in the selected controller buffer and delivered as:

```text
IRQ11 -> IO-APIC vector 0x50 -> Local APIC -> CPU interrupt pipeline
```

PS/2 ports:

| Port | Purpose |
| --- | --- |
| `0x60` | keyboard data |
| `0x64` | keyboard status |

USB xHCI keyboard MMIO:

| Base | Size |
| --- | --- |
| `0xE1000000` | `0x1000` |

I2C/I2P keyboard MMIO:

| Base | Size |
| --- | --- |
| `0xE1010000` | `0x1000` |

The PS/2 buffer is bounded to 64 scancodes. Overflow attempts are rejected instead of corrupting memory.

## Firmware and virtual disk

Firmware is fixed at:

```text
0x000F0000
```

Default boot image address:

```text
0x00100000
```

Virtual disk size:

```text
4 MiB
```

The BIOS searches the virtual disk for `.bin` files, copies the selected binary into RAM, initializes CPU state, and transfers control by setting `RIP`.

## Hardware self-test log

A successful run prints one final architectural hardware self-test result:

```text
final architectural hardware self-test: PASS
```

Detailed test sections include:

```text
acpi / cmos rtc test: PASS
pcie ecam & 64-bit bar test: PASS
multi-apic / x2apic / io-apic / msix test: PASS
efter/syscall/sysret test: PASS
smm / smram test: PASS
iommu tables & nvme dma test: PASS
```

## Documentation

Full architecture documentation is in `docs/`:

- `docs/01_cpu_core.md` — CPU core, ALU, debug registers, exceptions, SMM, interrupts.
- `docs/02_memory_subsystem.md` — RAM, MemoryMap, paging, TLB, caches, MTRR/PAT, MMIO, IOMMU.
- `docs/03_platform_logic.md` — MemoryMap, PCIe ECAM, APIC, IOMMU, ACPI, RTC, keyboard buses, firmware, CLI, build automation.
