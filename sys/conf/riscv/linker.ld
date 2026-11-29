/*
 * SPDX-License-Identifier: BSD-3-Clause
 * SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
 */

/*
 * The kernel is a static PIE linked at 0. Firmware loads the flat image
 * (objcopy -O binary) anywhere, and _start clears .bss, which isn't in the
 * image, then applies the relocations between __rela_start and __rela_end.
 */

OUTPUT_ARCH(riscv)
ENTRY(_start)

SECTIONS {
    . = 0;
    __image_start = .;

    .text : {
        *(.text._start)
        *(.text .text.*)
    }
    .rodata : {
        *(.rodata .rodata.*)
        *(.srodata .srodata.*)
    }
    .eh_frame : { *(.eh_frame) }

    .rela.dyn : ALIGN(8) {
        __rela_start = .;
        *(.rela .rela.*)
        __rela_end = .;
    }

    .data.rel.ro : { *(.data.rel.ro .data.rel.ro.*) }

    /*
     * Kernel tests (kern::ktest), only in a kernel built for them. Nothing
     * refers to the entries by name, so KEEP them from --gc-sections.
     */
    .ktest : ALIGN(8) {
        __ktest_start = .;
        KEEP(*(.ktest))
        __ktest_end = .;
    }
    .dynamic : { *(.dynamic) }
    .got : { *(.got) }
    .data : {
        *(.data .data.*)
        *(.sdata .sdata.*)
    }

    .bss : ALIGN(8) {
        __bss_start = .;
        *(.sbss .sbss.*)
        *(.bss .bss.*)
        . = ALIGN(16);
        . += 0x10000;
        __boot_stack_pointer = .;
        . = ALIGN(8);
        __bss_end = .;
    }

    __image_end = .;
}
