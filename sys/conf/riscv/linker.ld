/*
 * SPDX-License-Identifier: BSD-3-Clause
 * SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
 */

/*
 * The kernel is a static PIE linked at 0. Firmware loads the flat image
 * (objcopy -O binary) anywhere, and _start clears .bss, which isn't in the
 * image, then applies the relocations between __rela_start and __rela_end.
 *
 * The image is in three parts, each starting on a page, which mmu::bootstrap
 * maps with only the permissions it needs:
 *
 *	__image_start..__text_end	code: read and execute
 *	__text_end..__rodata_end	read-only data: read
 *	__rodata_end..__image_end	writable data: read and write
 *
 * The read-only part includes the data the relocations fix up (RELRO):
 * _start applies them before the remap, and nothing writes them after.
 * image-layout.awk checks at build time that each section is in the part its
 * flags call for.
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

    . = ALIGN(4096);
    __text_end = .;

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

    /*
     * Left for the linker to place, these would land anywhere it finds room
     * for read-only data; name them so they stay in this part.
     */
    .dynsym : { *(.dynsym) }
    .gnu.hash : { *(.gnu.hash) }
    .hash : { *(.hash) }
    .dynstr : { *(.dynstr) }

    /* RELRO: writable until _start has applied the relocations. */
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

    . = ALIGN(4096);
    __rodata_end = .;

    .data : {
        *(.data .data.*)
        *(.sdata .sdata.*)
    }

    .bss : ALIGN(8) {
        __bss_start = .;
        *(.sbss .sbss.*)
        *(.bss .bss.*)

        /*
         * The boot stack, above a page that's left unmapped, so an overflow
         * faults instead of overwriting .bss.
         */
        . = ALIGN(4096);
        __boot_stack_guard = .;
        . += 4096;
        . += 0x10000;
        __boot_stack_pointer = .;

        /*
         * Tables for remapping the image in 4 KiB pages: one for each 2 MiB
         * page it's mapped in. The extra one covers the pool itself crossing
         * into another 2 MiB page.
         */
        . = ALIGN(4096);
        __image_ptables_start = .;
        . += ((. + 0x1fffff) / 0x200000 + 1) * 0x1000;
        __image_ptables_end = .;

        __bss_end = .;
    }

    __image_end = .;

    ASSERT(__image_ptables_end - __image_ptables_start >=
        (__image_end + 0x1fffff) / 0x200000 * 0x1000,
        "too few tables to remap the image in 4 KiB pages")
}
