//! Short ASCII text built without `core::fmt`'s argument machinery.
//!
//! A trace line is mostly handles and tick counts. Through `write!` each number
//! costs an argument table, a dynamic call and `Formatter::pad_integral`; here
//! the whole piece is laid out in one small buffer and handed over once.

/// Room for the longest piece this crate prints, rounded up to a power of two
/// so that a masked index needs no bounds check.
const ROOM: usize = 32;

/// Text filled in from its end, which is the order digits come out in.
pub(crate) struct Tail {
    bytes: [u8; ROOM],
    /// Where the text starts.
    at: usize,
}

impl Tail {
    pub(crate) const fn new() -> Self {
        Self {
            bytes: [0; ROOM],
            at: ROOM,
        }
    }

    /// Put `byte`, which must be ASCII, in front of what is here.
    #[inline]
    // The mask is the bound: `x & (ROOM - 1)` cannot reach `ROOM`.
    #[allow(clippy::indexing_slicing)]
    pub(crate) const fn byte(&mut self, byte: u8) {
        self.at = self.at.wrapping_sub(1);
        self.bytes[self.at & (ROOM - 1)] = byte;
    }

    /// Put `n`, in decimal, in front of what is here.
    #[inline]
    pub(crate) const fn number(&mut self, mut n: u32) {
        loop {
            // A digit is below ten, so the cast and the sum both fit.
            self.byte(b'0'.wrapping_add((n % 10) as u8));
            n /= 10;
            if n == 0 {
                return;
            }
        }
    }

    /// The text.
    pub(crate) fn as_str(&self) -> &str {
        // Only ASCII went in, so this cannot be refused.
        self.bytes
            .get(self.at..)
            .and_then(|b| core::str::from_utf8(b).ok())
            .unwrap_or_default()
    }
}
