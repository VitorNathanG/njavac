/// A half-open byte range in the original source text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    pub const fn empty(at: usize) -> Self {
        Self::new(at, at)
    }

    pub const fn join(self, other: Self) -> Self {
        let start = if self.start < other.start {
            self.start
        } else {
            other.start
        };
        let end = if self.end > other.end {
            self.end
        } else {
            other.end
        };
        Self::new(start, end)
    }
}

/// The token that stands for an expression in stack traces and diagnostics: an infix or postfix
/// operator, `?`, `[`, `.`, `new`, or the `(` of a call, and otherwise the first token.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Anchor {
    /// The 1-based source line.
    pub(crate) line: u32,
    pub(crate) span: Span,
}

#[cfg(test)]
impl Anchor {
    /// The anchor of an expression that no source contains.
    pub(crate) const NONE: Self = Self {
        line: 1,
        span: Span { start: 0, end: 0 },
    };
}
