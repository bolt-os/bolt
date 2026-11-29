// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

use core::{arch::global_asm, fmt, mem::offset_of};

use super::ipl;
use crate::{
    arch::riscv::csr::{Cause, Interrupt, Scause, Sip, Sstatus},
    kern::{
        self,
        cpu::{self, Cpu},
    },
};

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


    .macro load_trapframe from_user
        ld          t0, {TF_sstatus}(sp)
        ld          t1, {TF_sepc}(sp)
        csrw        sstatus, t0
        csrw        sepc, t1
    .set n, 0
    .rept 32
    .if n != 0 && n != 2 && (n != 3 || \from_user)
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
    // In the kernel, `tp` is the current thread and `gp` the current CPU's
    // `Cpu`. `sscratch` is 0 while in the kernel, and holds this CPU's `Cpu`
    // while in user mode, which tells us which mode we came from. It's per
    // hart, like the `Cpu`, so its value never goes stale when a thread
    // migrates.
    r#"
        csrrw       gp, sscratch, gp
        beqz        gp, .Ltrap_kernel
    "#,
    // The trap came from user mode, so `gp` is now the `Cpu`, and `sscratch`
    // holds the user's `gp`. Park the user's `sp` in the `Cpu` and switch to
    // the current thread's kernel stack. `store_trapframe` saves the user's
    // `tp` with the other registers, but saves the `Cpu` pointer as `gp`, so
    // the user's `gp` is put in its place afterwards.
    r#"
    .Ltrap_user:
        sd          sp, {cpu_scratch}(gp)
        ld          sp, {cpu_kstack}(gp)
        addi        sp, sp, -{sizeof_trapframe}
        store_trapframe
        ld          t0, {cpu_scratch}(gp)
        sd          t0, {TF_sp}(sp)
        csrrw       t0, sscratch, zero
        sd          t0, {TF_gp}(sp)
        ld          tp, {cpu_curthread}(gp)
        mv          a0, sp
        li          a1, 1
        call        {trap_dispatch}
    "#,
    // `trap_dispatch` must return with interrupts disabled. Once `sscratch`
    // is nonzero, a trap taken in the kernel would look as if it came from
    // user mode. The thread may have migrated, so `gp` is the `Cpu` it's on
    // now.
    r#"
        csrw        sscratch, gp
        load_trapframe 1
        ld          sp, {TF_sp}(sp)
        sret
    "#,
    // The trap came from supervisor mode. Swap the `Cpu` pointer back into
    // `gp` and 0 back into `sscratch`; `tp` is still the current thread.
    //
    // `gp` is left alone on the way out: if the thread was preempted in
    // `trap_dispatch` and resumed on another CPU, the `gp` it trapped with
    // belongs to the old CPU, and the one it has now is right.
    r#"
    .Ltrap_kernel:
        csrrw       gp, sscratch, gp
        addi        sp, sp, -{sizeof_trapframe}
        store_trapframe
        li          t0, {SUM}
        csrc        sstatus, t0
        addi        t0, sp, {sizeof_trapframe}
        sd          t0, {TF_sp}(sp)
        mv          a0, sp
        li          a1, 0
        call        {trap_dispatch}
        load_trapframe 0
        addi        sp, sp, {sizeof_trapframe}
        sret

    .size trap_handler, . - trap_handler
    .popsection
    .noaltmacro
    "#,
    // Placeholders until `Cpu` defines these fields.
    cpu_scratch = const offset_of!(Cpu, scratch),
    cpu_kstack = const offset_of!(Cpu, kstackp),
    cpu_curthread = const offset_of!(Cpu, current_thread),
    sizeof_trapframe = const size_of::<TrapFrame>(),
    TF_sp = const offset_of!(TrapFrame, gpr) + 2 * 8,
    TF_gp = const offset_of!(TrapFrame, gpr) + 3 * 8,
    TF_sstatus = const offset_of!(TrapFrame, sstatus),
    TF_sepc = const offset_of!(TrapFrame, sepc),
    TF_scause = const offset_of!(TrapFrame, scause),
    TF_stval = const offset_of!(TrapFrame, stval),
    SUM = const Sstatus::SUM.bits(),
    trap_dispatch = sym trap_dispatch,
);

/// Handles a trap, called by `trap_handler` with the trap frame it saved.
/// Returning resumes the trapped code with the frame's registers, `sepc`
/// and `sstatus`.
///
/// # Safety
///
/// Only `trap_handler` calls this. It must return with interrupts disabled:
/// see the exit path in `trap_handler`.
unsafe extern "C" fn trap_dispatch(tf: &mut TrapFrame, from_user: bool) {
    let cause = Scause::from_bits(tf.scause).cause();

    // An interrupt the IPL holds off is masked until the IPL drops, and
    // taken then.
    if let Cause::Interrupt(intr) = cause {
        // SAFETY: This is the trap path, with interrupts disabled, and the
        // interrupt arrived on this CPU.
        if unsafe { ipl::defer(intr) } {
            return;
        }
        if interrupt(intr) {
            return;
        }
    }

    let mode = if from_user { "user" } else { "kernel" };
    panic!(
        "unhandled trap from {mode} mode: {cause} (scause {:#x})\n{tf}",
        tf.scause
    );
}

/// Handles an interrupt the IPL doesn't hold off, at the interrupt's level.
/// Returns `false` for one nothing handles yet.
fn interrupt(intr: Interrupt) -> bool {
    let _ipl = kern::ipl::raise(ipl::level(intr));
    match intr {
        Interrupt::SOFTWARE => {
            // SAFETY: Clearing `SSIP` acknowledges the interrupt; the next
            // IPI sets it again.
            unsafe { Sip::clear(Sip::SSIP) };
            let md = &cpu::current().md;
            md.soft_interrupts.set(md.soft_interrupts.get() + 1);
            true
        }
        _ => false,
    }
}

/// The registers' ABI names, by number.
const GPR_NAMES: [&str; 32] = [
    "zero", "ra", "sp", "gp", "tp", "t0", "t1", "t2", "s0", "s1", "a0", "a1", "a2", "a3", "a4",
    "a5", "a6", "a7", "s2", "s3", "s4", "s5", "s6", "s7", "s8", "s9", "s10", "s11", "t3", "t4",
    "t5", "t6",
];

impl fmt::Display for TrapFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "    sepc {:#018x}  stval {:#018x}  sstatus {:#018x}",
            self.sepc, self.stval, self.sstatus
        )?;
        // `x0` is never saved: it's always 0. No newline after the last row,
        // so the caller decides what follows.
        for (n, name) in GPR_NAMES.iter().enumerate().skip(1) {
            write!(f, "    {name:>4} {:#018x}", self.gpr[n])?;
            if n % 4 == 3 && n != 31 {
                writeln!(f)?;
            }
        }
        Ok(())
    }
}
