use std::fmt;

/// A place in the original input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    /// Offset in bytes from the start of the input.
    pub byte: usize,
    /// Line, starting at 1. LF, CR LF and a single CR each end a line.
    pub line: usize,
    /// Column in characters, starting at 1.
    pub column: usize,
}

impl fmt::Display for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.column)
    }
}

const BLOCK: usize = 4096;

/// Finds positions in constant time, also when the input is one long line.
#[derive(Debug)]
pub(crate) struct PositionIndex {
    /// Position of the first byte of each block.
    blocks: Vec<Position>,
}

impl PositionIndex {
    pub(crate) fn new(input: &[u8]) -> Self {
        let mut position = start(input);
        let mut blocks = Vec::with_capacity(input.len() / BLOCK + 1);
        blocks.push(position);
        while position.byte + BLOCK < input.len() {
            position = advance(input, position, (blocks.len()) * BLOCK);
            blocks.push(position);
        }
        Self { blocks }
    }

    /// `input` must be the bytes given to `new`.
    pub(crate) fn position(&self, input: &[u8], byte: usize) -> Position {
        let byte = byte.min(input.len());
        let block = (byte / BLOCK).min(self.blocks.len() - 1);
        advance(input, self.blocks[block], byte)
    }
}

/// One position, without an index.
pub(crate) fn position(input: &[u8], byte: usize) -> Position {
    advance(input, start(input), byte.min(input.len()))
}

/// A byte order mark is not counted as a column.
fn start(input: &[u8]) -> Position {
    let byte = if input.starts_with(b"\xEF\xBB\xBF") {
        3
    } else {
        0
    };
    Position {
        byte,
        line: 1,
        column: 1,
    }
}

fn advance(input: &[u8], mut from: Position, to: usize) -> Position {
    while from.byte < to {
        let byte = input[from.byte];
        from.byte += 1;
        let next = input.get(from.byte).copied();
        if byte == b'\n' || (byte == b'\r' && next != Some(b'\n')) {
            from.line += 1;
            from.column = 1;
        } else if next.is_none_or(|next| next & 0xC0 != 0x80) {
            // The next byte starts a character, so this one is complete.
            from.column += 1;
        }
    }
    from
}
