# RubusVM Memory Subsystem

RubusVM memory is a protected physical address space backed by `RamStorage`, hardware tables, MMIO devices, SMRAM, PCI ECAM, APIC regions, IOMMU translation, and CPU paging state.

## 1. Physical RAM

RAM is implemented in `src/platform/ram_storage.rs`.

Default size:

```text
4 MiB
```

Access checks:

- Byte reads and writes are bounds-checked.
- Qword reads and writes are bounds-checked.
- Out-of-range accesses return errors instead of panicking or touching host memory.

## 2. MemoryMap

`MemoryMap` is the central physical memory abstraction in `src/platform/memory_map.rs`.

It contains:

- RAM
- SMRAM
- MMIO devices
- ACPI tables
- CMOS RTC
- Local APIC
- IO-APIC
- PCIe ECAM
- PCI BAR MMIO registrations

Access rules:

1. MMIO ranges are checked before RAM.
2. MMIO access size is checked against the registered range.
3. RAM access is checked against physical RAM length.
4. SMRAM has a separate hidden buffer and is not reachable through normal RAM access.

## 3. SMRAM

SMRAM is a protected firmware memory area used by System Management Mode.

Base:

```text
0x000A0000
```

Size:

```text
128 KiB
```

SMRAM is not part of normal RAM. It is accessed through `MemoryMap::read_smm/write_smm` and through the SMM context save/restore logic.

## 4. Four-level paging

RubusVM models x86_64 four-level paging:

```text
Linear address
  -> PML4 index
  -> PDPT index
  -> PD index
  -> PT index
  -> physical page
```

Page table entry flags:

| Flag | Bit | Meaning |
| --- | --- | --- |
| Present | 0 | Page is mapped |
| Read/Write | 1 | Writable when set |
| User/Supervisor | 2 | User accessible when set |
| NX | 63 | Execute disabled when set |

Frame mask:

```text
0x000F_FFFF_FFFF_F000
```

Page offset mask:

```text
0xFFF
```

## 5. Page fault handling

A page fault is raised when:

- Page is not present.
- CPL is higher than allowed by U/S.
- Write occurs to a read-only page.
- Execute occurs on an NX page.
- Reserved bits are invalid.

Faulting address is written to `CR2`. The IDT entry for vector 14 is used as the page fault handler.

## 6. TLB

The system bus contains a bounded TLB in `src/platform/system_bus.rs`.

TLB fields:

- Virtual page
- Physical page
- Present bit

Stats:

- Hits
- Misses
- Invalidations

`INVLPG` invalidates a single virtual page. Full TLB invalidation is also implemented.

## 7. Caches and cache lines

RubusVM models cache hierarchy for architectural tests and self-tests:

| Cache | Size |
| --- | --- |
| L1 | 32 KiB |
| L2 | 256 KiB |
| L3 | 2 MiB |

Cache line size:

```text
64 bytes
```

The cache model records hits and misses. It is intentionally deterministic and bounded.

## 8. MTRR and PAT

Memory types are represented by `MemoryType`:

- `WriteBack`
- `Uncacheable`

MTRR ranges are registered through `SystemBus::register_mtrr_range`.

The current implementation models WB/UC behavior for architectural validation. PAT can be extended by adding PAT entry tables with the same bounded lookup model.

## 9. Memory-mapped I/O

MMIO devices implement `MmioDevice` from `src/platform/device.rs`.

Implemented MMIO regions:

| Device | Address |
| --- | --- |
| Local APIC | `0xFEE00000` |
| IO-APIC | `0xFEC00000` |
| PCIe ECAM | `0xE0000000` |
| CMOS RTC | `0x70` |
| USB xHCI keyboard | `0xE1000000` |
| I2C/I2P keyboard | `0xE1010000` |
| PCI BAR devices | dynamic |

Every MMIO access is checked against its registered range.

## 10. IOMMU isolation

The IOMMU is implemented in `src/platform/iommu.rs`.

It contains:

- Context table
- Domain table
- Page table entries
- Interrupt remap table
- Fault vector
- Last error

IOMMU purpose:

- Translate device IOVA to physical addresses.
- Block unauthorized DMA.
- Remap MSI/MSI-X interrupts.
- Record faults instead of allowing raw DMA writes.

DMA attacks against protected pages such as PML4 are blocked and logged.

## 11. PCI BAR memory

PCI devices expose BARs through ECAM. RubusVM supports:

- 32-bit memory BAR
- 64-bit memory BAR
- IO BAR
- Prefetchable BAR
- Dynamic MMIO registration on BAR change

BAR flags:

```text
Bit 0: memory space
Bit 3: prefetchable
Bit 1: 64-bit BAR when set with bit 0
```

## 12. Firmware memory layout

Firmware is fixed in the upper firmware area.

Important constants in `src/platform/firmware.rs`:

| Region | Address |
| --- | --- |
| BIOS/Firmware base | `0x000F0000` |
| Firmware size | `0x10000` |
| Default boot address | `0x00100000` |
| Virtual disk staging | `0x00100000` |
| Virtual disk size | `4 MiB` |

The BIOS copies the selected `.bin` image into RAM and transfers control by setting `RIP`.
