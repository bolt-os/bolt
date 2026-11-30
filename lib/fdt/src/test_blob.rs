// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2026 xvanc <xvanc@trpn.cc>

//! Device tree blobs built for tests, so a test can make exactly the tree,
//! or the malformed blob, it needs.

use std::vec::Vec;

use crate::Fdt;

const FDT_MAGIC: u32 = 0xd00d_feed;
const HEADER_SIZE: usize = 40;

/// The header's fields, as byte offsets, for tests that break them.
pub(crate) mod header {
    pub const TOTAL_SIZE: usize = 4;
    pub const STRUCT_OFFSET: usize = 8;
    pub const RSVMAP_OFFSET: usize = 16;
    pub const STRUCT_SIZE: usize = 36;
}

const BEGIN_NODE: u32 = 1;
const END_NODE: u32 = 2;
const PROP: u32 = 3;
const END: u32 = 9;

/// A blob being built: its memory reservations, structure block and strings
/// block, written out by [`finish`](Builder::finish).
pub(crate) struct Builder {
    reservations: Vec<(u64, u64)>,
    structure: Vec<u32>,
    strings: Vec<u8>,
    pub version: u32,
    pub last_compatible_version: u32,
}

impl Builder {
    pub fn new() -> Self {
        Self {
            reservations: Vec::new(),
            structure: Vec::new(),
            strings: Vec::new(),
            version: 17,
            last_compatible_version: 16,
        }
    }

    /// Opens a node, closed by [`end`](Builder::end).
    pub fn begin(&mut self, name: &str) -> &mut Self {
        self.structure.push(BEGIN_NODE);
        self.push_bytes(name.as_bytes(), true);
        self
    }

    pub fn end(&mut self) -> &mut Self {
        self.structure.push(END_NODE);
        self
    }

    /// Adds a property with `value` as its bytes.
    pub fn prop(&mut self, name: &str, value: &[u8]) -> &mut Self {
        let nameoff = self.string(name);
        self.structure.push(PROP);
        self.structure.push(value.len() as u32);
        self.structure.push(nameoff);
        self.push_bytes(value, false);
        self
    }

    /// Adds a property of big-endian cells.
    pub fn cells(&mut self, name: &str, cells: &[u32]) -> &mut Self {
        let bytes: Vec<u8> = cells.iter().flat_map(|cell| cell.to_be_bytes()).collect();
        self.prop(name, &bytes)
    }

    /// Adds a string property, NUL-terminated.
    pub fn string_prop(&mut self, name: &str, value: &str) -> &mut Self {
        let mut bytes = value.as_bytes().to_vec();
        bytes.push(0);
        self.prop(name, &bytes)
    }

    pub fn reserve(&mut self, addr: u64, size: u64) -> &mut Self {
        self.reservations.push((addr, size));
        self
    }

    /// Writes the blob: the header, the reservations with their terminating
    /// entry, the structure block ended by FDT_END, then the strings.
    pub fn finish(&self) -> Blob {
        let mut structure = self.structure.clone();
        structure.push(END);

        let rsvmap_offset = HEADER_SIZE;
        let struct_offset = rsvmap_offset + (self.reservations.len() + 1) * 16;
        let struct_size = structure.len() * 4;
        let strings_offset = struct_offset + struct_size;
        let total_size = strings_offset + self.strings.len();

        let mut bytes = Vec::with_capacity(total_size);
        for field in [
            FDT_MAGIC,
            total_size as u32,
            struct_offset as u32,
            strings_offset as u32,
            rsvmap_offset as u32,
            self.version,
            self.last_compatible_version,
            0,
            self.strings.len() as u32,
            struct_size as u32,
        ] {
            bytes.extend(field.to_be_bytes());
        }
        for &(addr, size) in self.reservations.iter().chain([&(0, 0)]) {
            bytes.extend(addr.to_be_bytes());
            bytes.extend(size.to_be_bytes());
        }
        for cell in structure {
            bytes.extend(cell.to_be_bytes());
        }
        bytes.extend(&self.strings);
        Blob::new(&bytes)
    }

    /// The offset of `name` in the strings block, adding it if it's new.
    fn string(&mut self, name: &str) -> u32 {
        let mut offset = 0;
        for s in self.strings.split(|&b| b == 0) {
            if s == name.as_bytes() {
                return offset as u32;
            }
            offset += s.len() + 1;
        }
        let offset = self.strings.len();
        self.strings.extend(name.as_bytes());
        self.strings.push(0);
        offset as u32
    }

    /// Pushes `bytes` as cells, followed by a NUL if `nul` is set, and padded
    /// with zeros to the next cell.
    fn push_bytes(&mut self, bytes: &[u8], nul: bool) {
        let mut bytes = bytes.to_vec();
        if nul {
            bytes.push(0);
        }
        for chunk in bytes.chunks(4) {
            let mut cell = [0; 4];
            cell[..chunk.len()].copy_from_slice(chunk);
            self.structure.push(u32::from_be_bytes(cell));
        }
    }
}

/// A blob's bytes, 8-byte aligned, as firmware must place it.
pub(crate) struct Blob {
    words: Vec<u64>,
    len: usize,
}

impl Blob {
    pub fn new(bytes: &[u8]) -> Self {
        let mut blob = Self {
            words: std::vec![0; bytes.len().div_ceil(8)],
            len: bytes.len(),
        };
        blob.bytes_mut().copy_from_slice(bytes);
        blob
    }

    pub fn bytes(&self) -> &[u8] {
        &bytemuck::cast_slice(&self.words)[..self.len]
    }

    pub fn bytes_mut(&mut self) -> &mut [u8] {
        &mut bytemuck::cast_slice_mut(&mut self.words)[..self.len]
    }

    /// Reads the 32-bit big-endian value at byte `offset`.
    pub fn get(&self, offset: usize) -> u32 {
        u32::from_be_bytes(self.bytes()[offset..offset + 4].try_into().unwrap())
    }

    /// Overwrites the 32-bit big-endian value at byte `offset`, to break the
    /// blob in some way.
    pub fn set(&mut self, offset: usize, value: u32) {
        self.bytes_mut()[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
    }

    /// Parses the blob, which the test expects to succeed.
    pub fn fdt(&self) -> Fdt<'_> {
        Fdt::new(self.bytes()).expect("the blob parses")
    }
}
