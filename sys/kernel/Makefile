# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
#
# The kernel.
#
#	../../make.py		build kernel (ELF, with debug info) and kernel.bin
#				(the flat image firmware loads)
#	../../make.py run	boot kernel.bin under QEMU
#	../../make.py test	build a kernel with its tests (--cfg ktest), in
#				its own object directory, and run them under
#				QEMU (see src/kern/ktest.rs)
#
# The kernel crate, rooted at src/main.rs. Its code specific to an
# architecture is in src/arch/<family>/, and the build files for it (the
# linker script, and arch.mk, which says how QEMU runs the kernel) in
# sys/conf/<family>/, both named by TARGET_CPUARCH.

.include <bolt.env.mk>

CONFDIR= ${SYSDIR}/conf/${TARGET_CPUARCH}
.if !exists(${CONFDIR}/arch.mk)
.error no kernel for ${TARGET_ARCH} (no sys/conf/${TARGET_CPUARCH}/arch.mk)
.endif
.include "${CONFDIR}/arch.mk"

CRATE_TYPE=	bin
CRATE_DEPS=	bitfield collections elf fdt sync
LDSCRIPT=	${CONFDIR}/linker.ld

# The test kernel: `test` builds it with KTEST=yes in OBJDIR_SUFFIX=ktest.
.if ${KTEST:Uno} == "yes"
RUSTFLAGS+=	--cfg ktest
.endif

.include <bolt.rust.mk>

KERNEL_BIN=	${RUST_OUT}.bin

all: ${KERNEL_BIN}

#
# The entry point applies only KERNEL_RELOCS, so any other relocation would
# leave something unrelocated at run time; catch it here instead. Likewise a
# section outside the part of the image the kernel maps with its permissions
# (see the linker script) would fault, or be writable or executable where it
# shouldn't be.
#
${KERNEL_BIN}: ${RUST_OUT} ${CONFDIR}/image-layout.awk
	${_ECHO} "OBJCOPY ${.TARGET:T}"
	${_Q}rm -f ${.TARGET}
	${_Q}${READOBJ} --relocs ${RUST_OUT} | \
	    ${AWK} '$$2 ~ /^R_/ && $$2 !~ /^(${KERNEL_RELOCS:ts|})$$/ { print; bad = 1 } \
		END { exit bad }' >${.TARGET}.badrelocs || \
	    { echo "${RUST_OUT:T}: relocations the entry point can't apply:"; \
	      cat ${.TARGET}.badrelocs; exit 1; } >&2
	${_Q}rm -f ${.TARGET}.badrelocs
	${_Q}{ ${NM} ${RUST_OUT}; echo --; \
	    ${READOBJ} --elf-output-style=GNU --sections ${RUST_OUT}; } | \
	    ${AWK} -f ${CONFDIR}/image-layout.awk
	${_Q}${OBJCOPY} -O binary ${RUST_OUT} ${.TARGET}

CLEANFILES+= ${KERNEL_BIN} ${KERNEL_BIN}.badrelocs

#
# Running under QEMU. The kernel powers the machine off when it's done, which
# ends QEMU; its exit status says whether the run succeeded.
#
QEMU_LOGDIR?= ${OBJROOT}/logs

QEMUFLAGS=	${QEMU_ARCHFLAGS}
QEMUFLAGS+=	-serial mon:stdio
QEMUFLAGS+=	-display none
QEMUFLAGS+=	-d int,guest_errors
QEMUFLAGS+=	-D '${QEMU_LOGDIR}/qemu.log'

run: .PHONY ${KERNEL_BIN}
	${_Q}mkdir -p ${QEMU_LOGDIR}
	${QEMU} ${QEMUFLAGS} -kernel ${KERNEL_BIN}

#
# Tests. The runner fails the run if any test fails, if the kernel stops
# before reporting them all, or if it takes longer than KTEST_TIMEOUT
# seconds.
#
KTEST_TIMEOUT?=	60

test: .PHONY .MAKE
	${_Q}cd ${.CURDIR} && ${MAKE} KTEST=yes OBJDIR_SUFFIX=ktest ktest-run

.if ${KTEST:Uno} == "yes"
ktest-run: .PHONY ${KERNEL_BIN}
	${_Q}mkdir -p ${QEMU_LOGDIR}
	${_Q}python3 ${SRCTOP}/share/mk/ktest.py ${KTEST_TIMEOUT} \
	    ${QEMU} ${QEMUFLAGS} -kernel ${KERNEL_BIN}
.endif
