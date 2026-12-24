//! The split of a string concatenation into calls of `StringConcatFactory`.

use crate::ast::{BinOp, ExprArena, ExprId, ExprKind, Type};
use crate::java_string::JavaString;
use crate::sema::{Analysis, compile_constant_to_utf16};

/// The limit of the factory for the slots of the operands of one call.
const MAX_OPERAND_SLOTS: u16 = 200;
/// A limit for the constants of one call, so that a bootstrap method entry stays small.
const MAX_CONSTANTS: usize = 200;
/// The limit of a string constant in a class file, in bytes (JVMS 25 §4.4.7).
const MAX_TEXT_BYTES: usize = 65_535;

const OPERAND_TAG: u16 = 0x0001;
const CONSTANT_TAG: u16 = 0x0002;

/// One call of `StringConcatFactory.makeConcatWithConstants`, whose result is a `String`.
pub(crate) struct ConcatCall {
    /// Whether the first operand is a `String` that is on the stack already: the old value of
    /// the target of `+=`, or the result of the call before this one.
    pub(crate) appends: bool,
    /// The operands that follow, in evaluation order. Each is converted to its text before the
    /// next one is evaluated (JLS 25 §15.18.1).
    pub(crate) operands: Vec<ExprId>,
    /// The text of the result. `\u0001` stands for the next operand, and `\u0002` for the next
    /// constant.
    pub(crate) recipe: JavaString,
    /// The constants that are not part of the recipe. One can be too long for a class file.
    pub(crate) constants: Vec<JavaString>,
}

/// The calls that compute the concatenation `root` (JLS 25 §15.18.1), or with `appends` those
/// that append the value of `root` to the `String` on the stack (§15.26.2). Without `appends`,
/// `root` is not a constant expression.
pub(crate) fn concat_calls(
    exprs: &ExprArena,
    analysis: &Analysis<'_>,
    root: ExprId,
    appends: bool,
) -> Vec<ConcatCall> {
    let mut splitter = Splitter::new(appends);
    let mut work = vec![root];
    while let Some(expr) = work.pop() {
        if let Some(constant) = analysis.expr_constant(expr) {
            splitter.push_constant(compile_constant_to_utf16(constant));
            continue;
        }
        match exprs[expr] {
            ExprKind::Paren(inner) => work.push(inner),
            ExprKind::Binary {
                op: BinOp::Add,
                left,
                right,
            } if analysis.is_string_concat(expr) => work.extend([right, left]),
            _ => splitter.push_operand(expr, analysis.expr_type(expr)),
        }
    }
    splitter.finish()
}

struct Splitter {
    calls: Vec<ConcatCall>,
    appends: bool,
    operands: Vec<ExprId>,
    operand_slots: u16,
    recipe: Vec<u16>,
    recipe_bytes: usize,
    constants: Vec<JavaString>,
    /// Adjacent constants that are not in the call yet, without empty ones.
    pending: Vec<JavaString>,
    pending_bytes: usize,
}

impl Splitter {
    fn new(appends: bool) -> Self {
        let mut splitter = Self {
            calls: Vec::with_capacity(1),
            appends,
            operands: Vec::new(),
            operand_slots: 0,
            recipe: Vec::new(),
            recipe_bytes: 0,
            constants: Vec::new(),
            pending: Vec::new(),
            pending_bytes: 0,
        };
        if appends {
            splitter.push_operand_tag(1);
        }
        splitter
    }

    fn push_operand_tag(&mut self, slots: u16) {
        self.recipe.push(OPERAND_TAG);
        self.recipe_bytes += 1;
        self.operand_slots += slots;
    }

    fn push_constant(&mut self, value: JavaString) {
        if value.units().is_empty() {
            return;
        }
        let bytes = value.modified_utf8_len();
        if self.pending_bytes + bytes > MAX_TEXT_BYTES {
            self.flush_constant();
        }
        self.pending.push(value);
        self.pending_bytes += bytes;
    }

    fn push_operand(&mut self, expr: ExprId, ty: Type) {
        self.flush_constant();
        let slots = ty.width();
        if self.operand_slots + slots > MAX_OPERAND_SLOTS || self.recipe_bytes == MAX_TEXT_BYTES {
            self.continue_in_next_call();
        }
        self.push_operand_tag(slots);
        self.operands.push(expr);
    }

    fn flush_constant(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let bytes = std::mem::take(&mut self.pending_bytes);
        let is_tag = |unit: &u16| matches!(*unit, OPERAND_TAG | CONSTANT_TAG);
        let has_tag = self.pending.iter().any(|it| it.units().iter().any(is_tag));
        // One byte stays free, so that a constant of the greatest length does not fill the
        // recipe and force a second call for the operand after it.
        if !has_tag && self.recipe_bytes + bytes < MAX_TEXT_BYTES {
            for value in self.pending.drain(..) {
                self.recipe.extend_from_slice(value.units());
            }
            self.recipe_bytes += bytes;
            return;
        }
        if self.recipe_bytes == MAX_TEXT_BYTES || self.constants.len() == MAX_CONSTANTS {
            self.continue_in_next_call();
        }
        self.recipe.push(CONSTANT_TAG);
        self.recipe_bytes += 1;
        // A single constant keeps sharing its text with the program.
        let value = if self.pending.len() == 1 {
            self.pending.remove(0)
        } else {
            let units = self
                .pending
                .iter()
                .flat_map(|it| it.units().iter().copied());
            JavaString::from_units(units.collect())
        };
        self.pending.clear();
        self.constants.push(value);
    }

    fn end_call(&mut self) {
        assert!(!self.recipe.is_empty(), "a concatenation without operands");
        self.calls.push(ConcatCall {
            appends: self.appends,
            operands: std::mem::take(&mut self.operands),
            recipe: JavaString::from_units(std::mem::take(&mut self.recipe)),
            constants: std::mem::take(&mut self.constants),
        });
    }

    fn continue_in_next_call(&mut self) {
        self.end_call();
        self.appends = true;
        self.operand_slots = 0;
        self.recipe_bytes = 0;
        self.push_operand_tag(1);
    }

    fn finish(mut self) -> Vec<ConcatCall> {
        self.flush_constant();
        self.end_call();
        self.calls
    }
}
