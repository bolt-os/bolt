// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText:  2023-2026 xvanc <xvanc@trpn.cc>

use crate::{
    Cell, Error, Fdt, Node, Prop, Result,
    node::{CellCounts, NodeOrProp},
};
#[cfg(feature = "alloc")]
use alloc::vec::Vec;
use core::{
    mem::size_of,
    ops::{Deref, DerefMut},
    ptr::NonNull,
};

pub const FDT_BEGIN_NODE: Cell = Cell::new(0x1);
pub const FDT_END_NODE: Cell = Cell::new(0x2);
pub const FDT_PROP: Cell = Cell::new(0x3);
pub const FDT_NOP: Cell = Cell::new(0x4);
pub const FDT_END: Cell = Cell::new(0x9);

pub struct Parser<'dtb> {
    pub(crate) data: &'dtb [Cell],
    pub(crate) position: usize,
}

impl<'dtb> Parser<'dtb> {
    pub fn new(data: &'dtb [Cell]) -> Parser<'dtb> {
        Self { data, position: 0 }
    }

    /// Returns `true` if the stream is empty
    pub fn is_empty(&self) -> bool {
        self.position >= self.data.len()
    }

    pub fn peek(&self) -> Result<Cell> {
        self.data.get(self.position).copied().ok_or(Error::NoData)
    }

    pub fn bump(&mut self) -> Result<Cell> {
        let cell = self.peek()?;
        self.position += 1;
        Ok(cell)
    }

    pub fn take_until(&mut self, mut pred: impl FnMut(Cell) -> bool) -> Result<&'dtb [Cell]> {
        let start = self.position;
        while !pred(self.bump()?) {}
        Ok(&self.data[start..self.position])
    }

    /// Parse a slice of cells
    ///
    /// At the end of the stream, this is [`Error::NoData`], except for no
    /// cells at all, like an empty property's, which are always there.
    pub fn parse_cells(&mut self, len: usize) -> Result<&'dtb [Cell]> {
        if self.is_empty() && len != 0 {
            return Err(Error::NoData);
        }
        let cells = self.data[self.position..]
            .get(..len)
            .ok_or(Error::UnexpectedEndOfStream)?;
        self.position += len;
        Ok(cells)
    }

    /// Parse a value `count` cells long, the way `reg` and `ranges` give
    /// addresses and sizes: no cells read as 0, and more than 2 don't fit.
    pub fn parse_value(&mut self, count: u32) -> Result<u64> {
        match count {
            0 => Ok(0),
            1 => Ok(self.bump()?.get() as u64),
            2 => {
                let hi = self.bump()?.get() as u64;
                let lo = self.bump()?.get() as u64;
                Ok((hi << 32) | lo)
            }
            _ => Err(Error::InvalidPropType),
        }
    }

    /// Parse a slice of bytes, returning a raw pointer
    ///
    /// Any padding bytes required to make `len` a multiple of 4 are pulled from the stream
    /// but not returned in the result.
    ///
    /// The returned pointer retains provenance over the padding bytes, if any, so that it
    /// may safely be cast back to a `[Cell]` for parsing.
    pub(crate) fn parse_bytes_raw(&mut self, len: usize) -> Result<NonNull<[u8]>> {
        let cells = self.parse_cells(len.div_ceil(4))?;
        // Create a pointer with provenance for all bytes of `cells`.
        let ptr = NonNull::from(bytemuck::cast_slice::<_, u8>(cells));
        // Truncate the length to the requested number of bytes, but retain the provenance.
        let ptr = NonNull::slice_from_raw_parts(ptr.cast::<u8>(), len);
        Ok(ptr)
    }

    /// Parse a slice of bytes
    ///
    /// Any padding bytes required to make `len` a multiple of 4 are pulled from the stream
    /// but not returned in the result.
    pub fn parse_bytes(&mut self, len: usize) -> Result<&'dtb [u8]> {
        let cells = self.parse_bytes_raw(len)?;
        // SAFETY: The pointer comes from a slice of the blob, borrowed for
        // 'dtb, and covers no more than its first `len` bytes.
        Ok(unsafe { cells.as_ref() })
    }

    pub fn parse_str(&mut self) -> Result<&'dtb str> {
        let buf = self.take_until(cell_has_nul)?;
        let len = buf.len().saturating_sub(1) * 4;
        let len = len
            + bytemuck::bytes_of(buf.last().unwrap())
                .iter()
                .position(|x| *x == 0)
                .unwrap();
        let buf = &bytemuck::cast_slice::<_, u8>(buf)[..len];
        core::str::from_utf8(buf).map_err(|_| Error::InvalidUtf8)
    }
}

impl<'f, 'dtb: 'f> Parser<'dtb> {
    /// Parses a node, whose parent gives it `parent_cells`. Finding where
    /// the node ends passes over its properties, which come before its
    /// children, so its own cell counts are read on the way.
    pub(crate) fn parse_node(
        &mut self,
        fdt: &'f Fdt<'dtb>,
        parent_cells: CellCounts,
    ) -> Result<Node<'f, 'dtb>> {
        let name = self.parse_str()?;
        let start = self.position;
        let mut cells = CellCounts::DEFAULT;
        let data = loop {
            match self.bump()? {
                FDT_BEGIN_NODE => {
                    let _ = self.parse_node(fdt, cells)?;
                }
                FDT_PROP => {
                    let len = self.bump()?.get() as usize;
                    let nameoff = self.bump()?.get();
                    let value = self.parse_cells(len.div_ceil(4))?;
                    if let (4, [count]) = (len, value) {
                        match fdt.get_string(nameoff) {
                            Some("#address-cells") => cells.address = count.get(),
                            Some("#size-cells") => cells.size = count.get(),
                            _ => {}
                        }
                    }
                }
                FDT_NOP => {}
                FDT_END_NODE => break &self.data[start..self.position - 1],
                FDT_END => return Err(Error::UnexpectedEndOfStream),
                _ => return Err(Error::MalformedDtb),
            }
        };
        Ok(Node {
            name,
            data,
            fdt,
            cells,
            parent_cells,
        })
    }

    pub(crate) fn parse_prop(&mut self, fdt: &'f Fdt<'dtb>) -> Result<Prop<'dtb>> {
        let len = self.bump()?.get() as usize;
        let name = fdt
            .get_string(self.bump()?.get())
            .ok_or(Error::MalformedDtb)?;
        let data = self.parse_bytes_raw(len)?;
        Ok(Prop { name, data })
    }

    /// Parses the next property or child of a node that gives its children
    /// `cells`.
    pub(crate) fn parse_item(
        &mut self,
        fdt: &'f Fdt<'dtb>,
        cells: CellCounts,
    ) -> Result<NodeOrProp<'f, 'dtb>> {
        loop {
            match self.bump()? {
                FDT_BEGIN_NODE => break Ok(NodeOrProp::Node(self.parse_node(fdt, cells)?)),
                FDT_PROP => break Ok(NodeOrProp::Prop(self.parse_prop(fdt)?)),
                FDT_NOP => (),
                FDT_END => break Err(Error::NoData),
                _ => return Err(Error::MalformedDtb),
            }
        }
    }
}

/// Checks the whole structure block, once, so that walking it can't fail
/// later: it holds a single root, every node ends, each property's name is
/// in the strings block and its value fits, and FDT_END follows the root.
pub(crate) fn check(fdt: &Fdt<'_>) -> Result<()> {
    // Running out of cells anywhere means the block stopped short.
    let short = |error| match error {
        Error::NoData => Error::UnexpectedEndOfStream,
        error => error,
    };
    let mut parser = Parser::new(fdt.tree);
    let mut depth = 0usize;
    let mut root_seen = false;
    loop {
        match parser.bump().map_err(short)? {
            FDT_BEGIN_NODE if depth > 0 || !root_seen => {
                parser.parse_str().map_err(short)?;
                depth += 1;
                root_seen = true;
            }
            FDT_END_NODE if depth > 0 => depth -= 1,
            FDT_PROP if depth > 0 => {
                let len = parser.bump().map_err(short)?.get() as usize;
                let nameoff = parser.bump().map_err(short)?.get();
                fdt.get_string(nameoff).ok_or(Error::MalformedDtb)?;
                parser.parse_cells(len.div_ceil(4)).map_err(short)?;
            }
            // Not before the root, which `Fdt::root` expects first.
            FDT_NOP if root_seen => {}
            FDT_END if depth == 0 && root_seen => return Ok(()),
            _ => return Err(Error::MalformedDtb),
        }
    }
}

fn cell_has_nul(cell: Cell) -> bool {
    let x = cell.get();
    x.wrapping_sub(0x01010101) & !x & 0x80808080 != 0
}

pub trait Parse<'f, 'dtb: 'f>: Sized {
    fn parse(parser: &mut PropParser<'f, 'dtb>) -> Result<Self>;
}

pub struct PropParser<'f, 'dtb: 'f> {
    node: Node<'f, 'dtb>,
    parser: Parser<'dtb>,
}

impl<'f, 'dtb: 'f> Deref for PropParser<'f, 'dtb> {
    type Target = Parser<'dtb>;

    fn deref(&self) -> &Self::Target {
        &self.parser
    }
}

impl<'f, 'dtb: 'f> DerefMut for PropParser<'f, 'dtb> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.parser
    }
}

impl<'f, 'dtb: 'f> PropParser<'f, 'dtb> {
    pub(crate) fn new(node: &Node<'f, 'dtb>, data: &'dtb [Cell]) -> PropParser<'f, 'dtb> {
        Self {
            node: *node,
            parser: Parser::new(data),
        }
    }

    pub fn node(&self) -> &Node<'f, 'dtb> {
        &self.node
    }

    pub fn fdt(&self) -> &'f Fdt<'dtb> {
        self.node.fdt()
    }

    pub fn parse<T: Parse<'f, 'dtb>>(&mut self) -> Result<T> {
        T::parse(self)
    }

    #[cfg(feature = "alloc")]
    pub fn parse_to_end<T: Parse<'f, 'dtb>>(&mut self) -> Result<Vec<T>> {
        let mut v = Vec::new();

        while !self.is_empty() {
            v.push(self.parse()?);
        }

        Ok(v)
    }
}

impl<'f, 'dtb: 'f> Parse<'f, 'dtb> for Cell {
    fn parse(parser: &mut PropParser<'f, 'dtb>) -> Result<Self> {
        parser.bump()
    }
}

impl<'f, 'dtb: 'f> Parse<'f, 'dtb> for u32 {
    fn parse(parser: &mut PropParser<'f, 'dtb>) -> Result<Self> {
        Ok(parser.bump()?.get())
    }
}

impl<'f, 'dtb: 'f> Parse<'f, 'dtb> for u64 {
    fn parse(parser: &mut PropParser<'f, 'dtb>) -> Result<Self> {
        let hi = parser.parse::<u32>()? as u64;
        let lo = parser.parse::<u32>()? as u64;
        Ok((hi << 32) | lo)
    }
}

impl<'f, 'dtb: 'f> Parse<'f, 'dtb> for usize {
    fn parse(parser: &mut PropParser<'f, 'dtb>) -> Result<Self> {
        Ok(match size_of::<usize>() {
            4 => parser.parse::<u32>()? as usize,
            8 => {
                let hi = parser.parse::<u32>()? as usize;
                let lo = parser.parse::<u32>()? as usize;
                (hi << 32) | lo
            }
            _ => unimplemented!("unsupported size for `usize`"),
        })
    }
}

impl<'f, 'dtb: 'f> Parse<'f, 'dtb> for &'dtb str {
    fn parse(parser: &mut PropParser<'f, 'dtb>) -> Result<Self> {
        parser.parse_str()
    }
}

#[cfg(feature = "alloc")]
impl<'f, 'dtb: 'f, T: Parse<'f, 'dtb>> Parse<'f, 'dtb> for Vec<T> {
    fn parse(parser: &mut PropParser<'f, 'dtb>) -> Result<Self> {
        parser.parse_to_end()
    }
}
