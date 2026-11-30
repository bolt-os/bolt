# SPDX-License-Identifier: BSD-3-Clause
# SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>
#
# Checks that each section of the kernel image is in the part that
# mmu::bootstrap maps with the permissions its flags call for (see
# linker.ld): code below __text_end, read-only data below __rodata_end, and
# writable data above it. The RELRO sections are writable, but only until
# _start has relocated the image, so they belong with the read-only data.
#
# Input: llvm-nm's output for the kernel, a line "--", then
# `llvm-readobj --elf-output-style=GNU --sections`. Exits 1, naming each
# section in the wrong part, if there is one.

# A hex string as a number. awk has no strtonum everywhere; the addresses
# fit in a double.
function hex(s,    i, n) {
	s = tolower(s)
	n = 0
	for (i = 1; i <= length(s); i++)
		n = n * 16 + index("0123456789abcdef", substr(s, i, 1)) - 1
	return n
}

function check(lo, hi, part) {
	if (start < lo || end > hi) {
		printf("kernel: %s (flags %s, %#x-%#x) isn't in the %s part " \
		    "(%#x-%#x)\n", name, flags, start, end, part, lo, hi) \
		    > "/dev/stderr"
		bad = 1
	}
}

BEGIN {
	relro["data.rel.ro"]; relro["ktest"]; relro["dynamic"]; relro["got"]
}

$0 == "--" {
	sections = 1
	if (!("__text_end" in sym) || !("__rodata_end" in sym) ||
	    !("__image_end" in sym)) {
		print "kernel: the linker script's part symbols are missing" \
		    > "/dev/stderr"
		exit 1
	}
	next
}

!sections {
	sym[$3] = hex($1)
	next
}

# "  [ 1] .text  PROGBITS  0000000000000000 001000 00248a 00  AX  0  0  4"
# Sections without flags have one field fewer; none of them is loaded.
/^ *\[ *[0-9]+\]/ {
	sub(/^ *\[ *[0-9]+\] */, "")
	if (NF != 10 || index($7, "A") == 0)
		next
	name = $1
	flags = $7
	start = hex($3)
	end = start + hex($5)
	if (start == end)
		next

	if (index(flags, "X"))
		check(sym["__image_start"], sym["__text_end"], "code")
	else if (!index(flags, "W") || substr(name, 2) in relro)
		check(sym["__text_end"], sym["__rodata_end"], "read-only")
	else
		check(sym["__rodata_end"], sym["__image_end"], "writable")
}

END {
	exit bad
}
