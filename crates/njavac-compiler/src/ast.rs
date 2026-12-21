//! Abstract syntax tree for the supported Java subset.
//!
//! The subset is one public class holding a single `main` method whose body is a
//! sequence of blocks, empty statements, multi-declarator primitive local
//! declarations (optionally `final`), `if`/`else`, `while`, `do-while`, basic
//! `for`, labeled statements, `break`/`continue`, classic integral `switch`,
//! and statement expressions (`System.out.println(...)`, assignments, compound
//! assignments, and `++`/`--`). Expressions are typed (`int`/`long`/`float`/
//! `double`/`boolean`/`char`/`byte`/`short`) with arithmetic, bitwise, shift,
//! comparison, logical, conditional (`?:`), assignment, update, and conversion
//! operators.
//!
//! Expressions live in a compilation-unit-owned arena and refer to children by
//! stable `ExprId`. Every statement, local declarator, and `for` clause carries
//! its 1-based source line so codegen can build the `LineNumberTable` from
//! source positions.

use std::borrow::Cow;

use crate::span::Span;

pub const JAVA_LANG_STRING: &str = "java/lang/String";
pub const JAVA_LANG_OBJECT: &str = "java/lang/Object";

/// One source-level name occurrence.
#[derive(Debug)]
pub struct Name {
    pub text: String,
    pub span: Span,
}

/// A whole compilation unit: exactly one top-level class.
#[derive(Debug)]
pub struct CompilationUnit {
    pub span: Span,
    pub class: Class,
    pub exprs: ExprArena,
}

/// `public class Name { ... }`.
#[derive(Debug)]
pub struct Class {
    pub span: Span,
    pub name: String,
    pub name_span: Span,
    /// Canonical JVM internal name of the superclass. Classes without an explicit
    /// `extends` clause inherit `java/lang/Object`.
    pub super_class: String,
    /// Source line of the class declaration (used for the `<init>` line entry).
    pub line: u32,
    pub methods: Vec<Method>,
}

/// A method declaration, e.g. `public static void main(String[] args)`.
#[derive(Debug)]
pub struct Method {
    pub span: Span,
    pub name: String,
    pub name_span: Span,
    pub is_static: bool,
    pub return_type: Type,
    pub params: Vec<Param>,
    pub body: Vec<Stmt>,
    /// Source line of the method's closing brace (target of the trailing return).
    pub close_line: u32,
}

/// One formal parameter: optional `final`, its name, and its type.
#[derive(Debug)]
pub struct Param {
    pub span: Span,
    pub is_final: bool,
    pub name: Name,
    pub ty: Type,
}

/// A primitive Java type. This copyable leaf keeps numeric promotion and opcode
/// selection cheap without creating a second semantic type universe.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PrimitiveType {
    Int,
    Long,
    Float,
    Double,
    Boolean,
    Char,
    Byte,
    Short,
}

impl PrimitiveType {
    pub fn width(self) -> u16 {
        match self {
            PrimitiveType::Long | PrimitiveType::Double => 2,
            _ => 1,
        }
    }

    pub fn is_numeric(self) -> bool {
        self != PrimitiveType::Boolean
    }

    pub fn is_integral(self) -> bool {
        matches!(
            self,
            PrimitiveType::Int
                | PrimitiveType::Long
                | PrimitiveType::Char
                | PrimitiveType::Byte
                | PrimitiveType::Short
        )
    }

    fn descriptor(self) -> char {
        match self {
            PrimitiveType::Int => 'I',
            PrimitiveType::Long => 'J',
            PrimitiveType::Float => 'F',
            PrimitiveType::Double => 'D',
            PrimitiveType::Boolean => 'Z',
            PrimitiveType::Char => 'C',
            PrimitiveType::Byte => 'B',
            PrimitiveType::Short => 'S',
        }
    }
}

/// One Java semantic type. Class names are canonical JVM internal names; arrays
/// recursively retain their element type instead of using a one-off `String[]`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Type {
    Void,
    Primitive(PrimitiveType),
    Class(Cow<'static, str>),
    Array(Box<Type>),
}

impl Type {
    pub fn string() -> Self {
        Type::Class(Cow::Borrowed(JAVA_LANG_STRING))
    }

    pub fn string_array() -> Self {
        Type::Array(Box::new(Type::string()))
    }

    pub fn as_primitive(&self) -> Option<PrimitiveType> {
        match self {
            Type::Primitive(ty) => Some(*ty),
            Type::Void | Type::Class(_) | Type::Array(_) => None,
        }
    }

    pub fn is_void(&self) -> bool {
        matches!(self, Type::Void)
    }

    pub fn primitive(&self) -> PrimitiveType {
        self.as_primitive()
            .expect("reference type used as a primitive")
    }

    pub fn is_boolean(&self) -> bool {
        self.as_primitive() == Some(PrimitiveType::Boolean)
    }

    pub fn is_string(&self) -> bool {
        matches!(self, Type::Class(name) if name.as_ref() == JAVA_LANG_STRING)
    }

    pub fn is_string_array(&self) -> bool {
        matches!(self, Type::Array(element) if element.is_string())
    }

    pub fn width(&self) -> u16 {
        match self {
            Type::Void => panic!("void has no local-slot width"),
            Type::Primitive(ty) => ty.width(),
            Type::Class(_) | Type::Array(_) => 1,
        }
    }

    pub fn write_descriptor(&self, out: &mut String) {
        match self {
            Type::Void => out.push('V'),
            Type::Primitive(ty) => out.push(ty.descriptor()),
            Type::Class(name) => {
                out.push('L');
                out.push_str(name);
                out.push(';');
            }
            Type::Array(element) => {
                out.push('[');
                element.write_descriptor(out);
            }
        }
    }

    pub fn verifier_name(&self) -> Option<String> {
        match self {
            Type::Void | Type::Primitive(_) => None,
            Type::Class(name) => Some(name.to_string()),
            Type::Array(_) => {
                let mut descriptor = String::new();
                self.write_descriptor(&mut descriptor);
                Some(descriptor)
            }
        }
    }
}

impl From<PrimitiveType> for Type {
    fn from(value: PrimitiveType) -> Self {
        Type::Primitive(value)
    }
}

/// A single statement, tagged with the source line it begins on.
#[derive(Debug)]
pub struct Stmt {
    pub span: Span,
    pub line: u32,
    pub kind: StmtKind,
}

/// One declarator inside a `LocalDecl` statement (`name [= init]`).
#[derive(Debug)]
pub struct LocalDeclarator {
    pub span: Span,
    /// 1-based source line of `name`, used for `LineNumberTable` entries.
    pub line: u32,
    pub name: Name,
    pub init: Option<ExprId>,
}

/// `[final] <ty> name [= init], ...;` shared by block local declarations and
/// basic `for` headers.
#[derive(Debug)]
pub struct LocalDecl {
    pub is_final: bool,
    pub ty: Type,
    pub declarators: Vec<LocalDeclarator>,
}

/// One expression inside a basic `for` header (`init`, `cond`, or `update`),
/// carrying its source line and span for diagnostics and `LineNumberTable`.
#[derive(Debug)]
pub struct ForExpr {
    pub expr: ExprId,
    pub line: u32,
    pub span: Span,
}

/// Initializer clause of a basic `for` statement.
#[derive(Debug)]
pub enum ForInit {
    None,
    LocalDecl(LocalDecl),
    Exprs(Vec<ForExpr>),
}

/// Payload of a C-style basic `for (init; cond; update) body` statement.
#[derive(Debug)]
pub struct ForStmt {
    pub init: ForInit,
    pub cond: Option<ForExpr>,
    pub update: Vec<ForExpr>,
    pub body: Box<Stmt>,
}

/// One `case <const>:` or `default:` label inside a classic `switch` block.
#[derive(Debug)]
pub enum SwitchLabel {
    Case { expr: ExprId, span: Span },
    Default { span: Span },
}

/// Consecutive switch labels followed by zero or more block statements.
#[derive(Debug)]
pub struct SwitchGroup {
    pub labels: Vec<SwitchLabel>,
    pub stmts: Vec<Stmt>,
}

#[derive(Debug)]
pub enum StmtKind {
    /// `;`
    Empty,
    /// `{ stmt* }`
    Block(Vec<Stmt>),
    /// `[final] <ty> name [= init], ...;`
    LocalDecl(LocalDecl),
    /// `if (cond) <then> [else <else>]`. `else if` is an `If` nested as `else_branch`.
    /// The enclosing `Stmt`'s line is the condition's source position; codegen
    /// marks it pending only when the condition emits runtime code.
    If {
        cond: ExprId,
        then_branch: Box<Stmt>,
        else_branch: Option<Box<Stmt>>,
    },
    /// `while (cond) <body>`
    While { cond: ExprId, body: Box<Stmt> },
    /// `do <body> while (cond);`
    Do {
        body: Box<Stmt>,
        cond: ExprId,
        cond_line: u32,
    },
    /// `for (init; cond; update) <body>`
    For(Box<ForStmt>),
    /// `label: <body>`
    Labeled { label: Name, body: Box<Stmt> },
    /// `break [label];`
    Break { label: Option<Name> },
    /// `continue [label];`
    Continue { label: Option<Name> },
    /// `switch (selector) { group* }`
    Switch {
        selector: ExprId,
        groups: Vec<SwitchGroup>,
    },
    /// A statement expression (`Call`, `Assign`, `CompoundAssign`, or `Update`).
    Expr(ExprId),
}

impl StmtKind {
    pub fn is_loop(&self) -> bool {
        matches!(
            self,
            StmtKind::While { .. } | StmtKind::Do { .. } | StmtKind::For(_)
        )
    }
}

/// Stable parser-assigned identity for one expression node.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ExprId(usize);

impl ExprId {
    pub(crate) fn index(self) -> usize {
        self.0
    }
}

/// Append-only storage for every expression payload in one compilation unit.
/// Parser allocation order is child-before-parent, preserving the exact tree
/// shape while allowing semantic facts to use `ExprId` as a dense table index.
#[derive(Default, Debug)]
pub struct ExprArena {
    nodes: Vec<ExprKind>,
}

impl ExprArena {
    pub(crate) fn alloc(&mut self, kind: ExprKind) -> ExprId {
        let id = ExprId(self.nodes.len());
        self.nodes.push(kind);
        id
    }

    pub(crate) fn identity(&self) -> (usize, usize) {
        (self.nodes.as_ptr() as usize, self.nodes.len())
    }

    pub(crate) fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Strip any surrounding `ExprKind::Paren` wrappers and return the inner node.
    pub(crate) fn unwrap_parens(&self, mut expr: ExprId) -> ExprId {
        while let ExprKind::Paren(inner) = self[expr] {
            expr = inner;
        }
        expr
    }

    /// Strip surrounding `ExprKind::Paren` wrappers and return the underlying
    /// variable name if the expression designates a simple name.
    pub(crate) fn unwrap_name(&self, expr: ExprId) -> Option<&Name> {
        match &self[self.unwrap_parens(expr)] {
            ExprKind::Name(name) => Some(name),
            _ => None,
        }
    }
}

impl std::ops::Index<ExprId> for ExprArena {
    type Output = ExprKind;

    fn index(&self, id: ExprId) -> &Self::Output {
        &self.nodes[id.index()]
    }
}

/// Unary prefix operators (`+`, `-`, `~`, `!`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UnaryOp {
    Plus,
    Neg,
    BitNot,
    Not,
}

/// Increment or decrement update operator (`++`, `--`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UpdateOp {
    Inc,
    Dec,
}

/// Prefix (`++x`) versus postfix (`x++`) evaluation form.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UpdateForm {
    Prefix,
    Postfix,
}

/// Expression payload. Recursive children are stable arena indices.
#[derive(Debug)]
pub enum ExprKind {
    /// An `int` literal, already parsed to its 32-bit value.
    IntLit(i32),
    /// A `long` literal (`123L`).
    LongLit(i64),
    /// A `float` literal (`1.5f`).
    FloatLit(f32),
    /// A `double` literal (`1.5`, `1e9`).
    DoubleLit(f64),
    /// A `boolean` literal (`true`/`false`).
    BoolLit(bool),
    /// A character literal (`'a'`), stored as its UTF-16 code unit. Its static
    /// type is `char`; it loads by magnitude like an `int`.
    CharLit(u16),
    /// A string literal with escapes already decoded to real characters.
    StringLit(String),
    /// A reference to a local variable by name.
    Name(Name),
    /// One dotted-name selection used structurally in a call target. Sema resolves
    /// the complete chain; this is not yet a general field-access value.
    Select { qualifier: ExprId, name: Name },
    /// Unary prefix operator (`+x`, `-x`, `~x`, `!x`).
    Unary { op: UnaryOp, expr: ExprId },
    /// A parenthesized expression, preserved in the AST as parsed grouping.
    Paren(ExprId),
    /// An explicit primitive cast `(Type) expr`.
    Cast { ty: Type, expr: ExprId },
    /// A binary arithmetic / bitwise / shift expression.
    Binary {
        op: BinOp,
        left: ExprId,
        right: ExprId,
    },
    /// A relational / equality comparison (`< <= > >= == !=`). Its static type is
    /// `boolean`; codegen lowers it either as a conditional branch (condition
    /// context) or as a materialized 0/1 (value context).
    Compare {
        op: CmpOp,
        left: ExprId,
        right: ExprId,
    },
    /// Short-circuit `&&` / `||`. Distinct from the bitwise `Binary { And | Or }`
    /// on booleans (those push both operands and emit `iand`/`ior`); these lower
    /// to a jump chain and never evaluate the right operand when the left already
    /// decides the result, preserving Java short-circuit semantics.
    Logical {
        op: LogOp,
        left: ExprId,
        right: ExprId,
    },
    /// Conditional expression `cond ? then_expr : else_expr`.
    Conditional {
        cond: ExprId,
        then_expr: ExprId,
        else_expr: ExprId,
    },
    /// Plain assignment `target = value`.
    Assign { target: ExprId, value: ExprId },
    /// Compound assignment `target <op>= value`.
    CompoundAssign {
        op: BinOp,
        target: ExprId,
        value: ExprId,
    },
    /// Prefix or postfix increment/decrement (`++x`, `--x`, `x++`, `x--`).
    Update {
        op: UpdateOp,
        form: UpdateForm,
        target: ExprId,
    },
    /// A method invocation. The parser preserves the dotted target as source names;
    /// semantic analysis resolves its receiver, owner, signature, and return type.
    Call { target: ExprId, args: CallArgs },
}

/// Call arguments optimized for the current one-argument surface while retaining
/// a direct growth path for later overloads without changing `ExprKind::Call`.
#[derive(Debug)]
pub struct CallArgs {
    pub first: Option<ExprId>,
    pub rest: Vec<ExprId>,
}

impl CallArgs {
    pub fn len(&self) -> usize {
        usize::from(self.first.is_some()) + self.rest.len()
    }

    pub fn is_empty(&self) -> bool {
        self.first.is_none() && self.rest.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = ExprId> + '_ {
        self.first.iter().copied().chain(self.rest.iter().copied())
    }
}

/// The two short-circuit logical operators. Their operands are `boolean`; the
/// result is `boolean`, lowered as a conditional jump chain rather than stack ops.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LogOp {
    And, // &&
    Or,  // ||
}

/// The binary operators of the subset: arithmetic, bitwise, and shift. All are
/// left-associative. Comparisons live in their own `CmpOp`/`ExprKind::Compare` and
/// short-circuit `&&`/`||` in `LogOp`/`ExprKind::Logical` (all lower to branches, not
/// stack ops). The bitwise `And`/`Or` here are the non-short-circuit `&`/`|`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    And,  // &
    Or,   // |
    Xor,  // ^
    Shl,  // <<
    Shr,  // >>
    UShr, // >>>
}

impl BinOp {
    /// Whether this is a shift operator. Shifts promote each operand independently;
    /// lowering adapts a promoted `long` distance to the JVM's `int` stack input.
    pub fn is_shift(self) -> bool {
        matches!(self, BinOp::Shl | BinOp::Shr | BinOp::UShr)
    }
}

/// Relational and equality operators. Numeric operands undergo binary numeric
/// promotion (boolean `==`/`!=` bypass numeric promotion); the result is always `boolean`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CmpOp {
    Lt, // <
    Le, // <=
    Gt, // >
    Ge, // >=
    Eq, // ==
    Ne, // !=
}
