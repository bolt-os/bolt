// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

use core::{arch::global_asm, mem::offset_of};

use crate::arch::riscv::csr::Sstatus;

#[repr(C)]
pub struct TrapFrame {
    gpr: [usize; 32],
    sstatus: usize,
    sepc: usize,
    scause: usize,
    stval: usize,
}

global_asm!(
    r#"
    .altmacro

    .macro store_reg n
        sd          x\n, (8 * \n)(sp)
    .endm
    .macro load_reg n
        ld          x\n, (8 * \n)(sp)
    .endm


    .macro store_trapframe
    .set n, 0
    .rept 32
    .if n != 0 && n != 2
        store_reg   %n
    .endif
    .set n, n + 1
    .endr
        csrr        t0, sstatus
        csrr        t1, sepc
        csrr        t2, scause
        csrr        t3, stval
        sd          t0, {TF_sstatus}(sp)
        sd          t1, {TF_sepc}(sp)
        sd          t2, {TF_scause}(sp)
        sd          t3, {TF_stval}(sp)
    .endm


    .macro load_trapframe
        ld          t0, {TF_sstatus}(sp)
        ld          t1, {TF_sepc}(sp)
        csrw        sstatus, t0
        csrw        sepc, t1
    .set n, 0
    .rept 32
    .if n != 0 && n != 2
        load_reg    %n
    .endif
    .set n, n + 1
    .endr
    .endm
    "#,

    r#"
    .pushsection .text.trap_handler, "ax", @progbits
    .type trap_handler, @function
    .global trap_handler
    .p2align 2
    trap_handler:
    "#,
    // `sscratch` is null while executing in supervisor mode, and contains
    // the current threads `Thread` pointer while executin in user mode.
    // We use this to determine which mode we came from.
    r#"
        csrrw       tp, sscratch, tp
        beqz        tp, .Ltrap_kernel
    "#,
    // The trap came from user mode. We need to switch to the kernel's stack.
    r#"
    .Ltrap_user:
        sd          sp, {thread_scratch}(tp)
        ld          sp, {thread_kstackp}(tp)
        addi        sp, sp, -{sizeof_trapframe}
        store_trapframe
        ld          t0, {thread_scratch}(tp)
        sd          t0, {TF_sp}(sp)
        csrrw       t0, sscratch, zero
        sd          t0, {TF_tp}(sp)
    .option push
    .option norelax
        lla         gp, __global_pointer$
    .option pop
        mv          a0, sp
        li          a1, 1
        call        {trap_dispatch}
        csrw        sscratch, tp
        load_trapframe
        ld          sp, {TF_sp}(sp)
        sret
    "#,
    // The trap came from supervisor mode. Get our thread pointer back in `tp`.
    r#"
    .Ltrap_kernel:
        csrrw       tp, sscratch, tp
        addi        sp, sp, -{sizeof_trapframe}
        store_trapframe
        li          t0, {SUM}
        csrc        sstatus, t0
        addi        t0, sp, {sizeof_trapframe}
        sd          t0, {TF_sp}(sp)
        mv          a0, sp
        li          a1, 0
        call        {trap_dispatch}
        load_trapframe
        addi        sp, sp, {sizeof_trapframe}
        sret

    .size trap_handler, . - trap_handler
    .popsection
    .noaltmacro
    "#,
    thread_scratch = const 0,
    thread_kstackp = const 0,
    sizeof_trapframe = const size_of::<TrapFrame>(),
    TF_sp = const offset_of!(TrapFrame, gpr) + 2 * 8,
    TF_tp = const offset_of!(TrapFrame, gpr) + 4 * 8,
    TF_sstatus = const offset_of!(TrapFrame, sstatus),
    TF_sepc = const offset_of!(TrapFrame, sepc),
    TF_scause = const offset_of!(TrapFrame, scause),
    TF_stval = const offset_of!(TrapFrame, stval),
    SUM = const Sstatus::SUM.bits(),
    trap_dispatch = sym trap_dispatch,
);

unsafe extern "C" fn trap_dispatch(_tf: *const TrapFrame, _from_userspace: bool) {
    todo!();
}
