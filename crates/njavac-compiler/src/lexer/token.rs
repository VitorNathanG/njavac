use std::fmt;

use crate::java_string::JavaString;
use crate::span::{Anchor, Span};

/// A single lexical token plus the 1-based source line it starts on.
#[derive(Debug, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    /// 1-based source line where the token begins.
    pub line: u32,
    /// Half-open byte range in the original source text.
    pub span: Span,
    /// The contextual keyword that the identifier can be.
    pub keyword: Option<ContextualKeyword>,
}

/// An identifier that is a keyword in some places (JLS 25 §3.9), or the `non` of `non-sealed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextualKeyword {
    Module,
    Non,
    Permits,
    Record,
    Sealed,
    Var,
    When,
    Yield,
}

impl ContextualKeyword {
    /// Whether the word can name a type (JLS 25 §3.8).
    pub(crate) fn can_name_type(self) -> bool {
        !matches!(
            self,
            Self::Permits | Self::Record | Self::Sealed | Self::Var | Self::Yield
        )
    }
}

impl Token {
    /// Whether the token is a valid `TypeIdentifier` (JLS 25 §3.8).
    pub(crate) fn can_name_type(&self) -> bool {
        matches!(self.kind, TokenKind::Ident(_))
            && self.keyword.is_none_or(ContextualKeyword::can_name_type)
    }

    pub(crate) fn anchor(&self) -> Anchor {
        Anchor {
            line: self.line,
            span: self.span,
        }
    }
}

/// The lexical categories of the supported subset.
///
/// Note: `PartialEq` (not `Eq`) because the float literal variants carry
/// `f32`/`f64`. The parser only ever compares against non-literal kinds, so
/// partial equality is sufficient.
#[derive(Debug, PartialEq)]
pub enum TokenKind {
    // Keywords.
    Public,
    Private,
    Protected,
    Class,
    Static,
    Void,
    Int,
    Long,
    Float,
    Double,
    Boolean,
    Char,
    Byte,
    Short,
    True,
    False,
    Null,
    If,
    Else,
    Final,
    While,
    For,
    Do,
    Break,
    Continue,
    Switch,
    Case,
    Default,
    Return,
    New,
    Abstract,
    Assert,
    Catch,
    Const,
    Enum,
    Extends,
    Finally,
    Goto,
    Implements,
    Import,
    InstanceOf,
    Interface,
    Native,
    Package,
    Strictfp,
    Super,
    Synchronized,
    This,
    Throw,
    Throws,
    Transient,
    Try,
    Volatile,
    Underscore, // _

    // Literals and names.
    /// An identifier without its ignorable characters. Contextual keywords such as `var` are
    /// identifiers too.
    Ident(String),
    /// An integer literal, resolved to its 32-bit value (any radix/form).
    IntLit(i32),
    /// Decimal `2147483648`, valid only as the immediate operand of unary `-`.
    IntMinMag,
    /// A `long` literal, resolved to its 64-bit value.
    LongLit(i64),
    /// Decimal `9223372036854775808L`, valid only as the immediate operand of unary `-`.
    LongMinMag,
    /// A `float` literal.
    FloatLit(f32),
    /// A `double` literal.
    DoubleLit(f64),
    /// A character literal, as its UTF-16 code unit.
    CharLit(u16),
    /// A string literal or text block, decoded to UTF-16 code units.
    StringLit(JavaString),

    // Punctuation / operators.
    LBrace,     // {
    RBrace,     // }
    LParen,     // (
    RParen,     // )
    LBracket,   // [
    RBracket,   // ]
    Semicolon,  // ;
    Comma,      // ,
    Dot,        // .
    Ellipsis,   // ...
    At,         // @
    Question,   // ?
    Colon,      // :
    ColonColon, // ::
    Arrow,      // ->
    Assign,     // =
    Plus,       // +
    Minus,      // -
    Star,       // *
    Slash,      // /
    Percent,    // %
    Amp,        // &
    Pipe,       // |
    Caret,      // ^
    Tilde,      // ~
    Bang,       // !
    AmpAmp,     // &&
    PipePipe,   // ||
    Shl,        // <<
    Shr,        // >>
    UShr,       // >>>
    Lt,         // <
    Gt,         // >
    Le,         // <=
    Ge,         // >=
    EqEq,       // ==
    NotEq,      // !=
    PlusPlus,   // ++
    MinusMinus, // --
    PlusEq,     // +=
    MinusEq,    // -=
    StarEq,     // *=
    SlashEq,    // /=
    PercentEq,  // %=
    AmpEq,      // &=
    PipeEq,     // |=
    CaretEq,    // ^=
    ShlEq,      // <<=
    ShrEq,      // >>=
    UShrEq,     // >>>=

    /// End of input.
    Eof,
}

/// The token as in source, or what kind of token it is if it has no fixed text.
impl fmt::Display for TokenKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Ident(name) => name,
            Self::IntLit(_) | Self::IntMinMag => return f.write_str("an `int` literal"),
            Self::LongLit(_) | Self::LongMinMag => return f.write_str("a `long` literal"),
            Self::FloatLit(_) => return f.write_str("a `float` literal"),
            Self::DoubleLit(_) => return f.write_str("a `double` literal"),
            Self::CharLit(_) => return f.write_str("a `char` literal"),
            Self::StringLit(_) => return f.write_str("a string literal"),
            Self::Eof => return f.write_str("the end of the file"),
            Self::Public => "public",
            Self::Private => "private",
            Self::Protected => "protected",
            Self::Class => "class",
            Self::Static => "static",
            Self::Void => "void",
            Self::Int => "int",
            Self::Long => "long",
            Self::Float => "float",
            Self::Double => "double",
            Self::Boolean => "boolean",
            Self::Char => "char",
            Self::Byte => "byte",
            Self::Short => "short",
            Self::True => "true",
            Self::False => "false",
            Self::Null => "null",
            Self::If => "if",
            Self::Else => "else",
            Self::Final => "final",
            Self::While => "while",
            Self::For => "for",
            Self::Do => "do",
            Self::Break => "break",
            Self::Continue => "continue",
            Self::Switch => "switch",
            Self::Case => "case",
            Self::Default => "default",
            Self::Return => "return",
            Self::New => "new",
            Self::Abstract => "abstract",
            Self::Assert => "assert",
            Self::Catch => "catch",
            Self::Const => "const",
            Self::Enum => "enum",
            Self::Extends => "extends",
            Self::Finally => "finally",
            Self::Goto => "goto",
            Self::Implements => "implements",
            Self::Import => "import",
            Self::InstanceOf => "instanceof",
            Self::Interface => "interface",
            Self::Native => "native",
            Self::Package => "package",
            Self::Strictfp => "strictfp",
            Self::Super => "super",
            Self::Synchronized => "synchronized",
            Self::This => "this",
            Self::Throw => "throw",
            Self::Throws => "throws",
            Self::Transient => "transient",
            Self::Try => "try",
            Self::Volatile => "volatile",
            Self::Underscore => "_",
            Self::LBrace => "{",
            Self::RBrace => "}",
            Self::LParen => "(",
            Self::RParen => ")",
            Self::LBracket => "[",
            Self::RBracket => "]",
            Self::Semicolon => ";",
            Self::Comma => ",",
            Self::Dot => ".",
            Self::Ellipsis => "...",
            Self::At => "@",
            Self::Question => "?",
            Self::Colon => ":",
            Self::ColonColon => "::",
            Self::Arrow => "->",
            Self::Assign => "=",
            Self::Plus => "+",
            Self::Minus => "-",
            Self::Star => "*",
            Self::Slash => "/",
            Self::Percent => "%",
            Self::Amp => "&",
            Self::Pipe => "|",
            Self::Caret => "^",
            Self::Tilde => "~",
            Self::Bang => "!",
            Self::AmpAmp => "&&",
            Self::PipePipe => "||",
            Self::Shl => "<<",
            Self::Shr => ">>",
            Self::UShr => ">>>",
            Self::Lt => "<",
            Self::Gt => ">",
            Self::Le => "<=",
            Self::Ge => ">=",
            Self::EqEq => "==",
            Self::NotEq => "!=",
            Self::PlusPlus => "++",
            Self::MinusMinus => "--",
            Self::PlusEq => "+=",
            Self::MinusEq => "-=",
            Self::StarEq => "*=",
            Self::SlashEq => "/=",
            Self::PercentEq => "%=",
            Self::AmpEq => "&=",
            Self::PipeEq => "|=",
            Self::CaretEq => "^=",
            Self::ShlEq => "<<=",
            Self::ShrEq => ">>=",
            Self::UShrEq => ">>>=",
        };
        write!(f, "`{text}`")
    }
}
