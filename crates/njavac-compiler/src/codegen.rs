//! Code generation: typed AST -> class bytes, via the `classfile` backend.
//!
//! This stage consumes attributed semantic facts (types, conversions, constants,
//! boolean outcome flows, and verifier-local snapshots) and lowers each method
//! directly to symbolic JVM instructions, operand-stack accounting, line
//! metadata, and stack-map frames.
//!
//! Boolean expressions lower either as control-flow branches (emitting
//! conditional jumps directly to target labels) or as materialized `0`/`1`
//! stack values over an empty or live operand stack. Code-free static verdicts
//! fold away without emitting branches or dead arms.

mod assembler;
mod instruction;
mod lowering;
mod ops;
mod stack;

use std::fmt;

use crate::ast::CompilationUnit;
use crate::classfile::{ClassFile, ClassfileError, ConstantPool};
use crate::diagnostic::{CompileResult, Diagnostic};
use crate::sema::Analysis;
use crate::span::Span;

/// Internal codegen failure convertible into `DiagnosticCode::CodegenError` at
/// statement, method, or class boundaries where the source `Span` is known.
#[derive(Clone, Debug, PartialEq, Eq)]
enum CodegenError {
    MaxStackOverflow,
    Classfile(ClassfileError),
}

impl From<ClassfileError> for CodegenError {
    fn from(err: ClassfileError) -> Self {
        Self::Classfile(err)
    }
}

impl fmt::Display for CodegenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MaxStackOverflow => write!(f, "operand stack depth exceeds 65535 words"),
            Self::Classfile(err) => err.fmt(f),
        }
    }
}

impl CodegenError {
    fn into_diagnostic(self, span: Span) -> Diagnostic {
        Diagnostic::codegen(span, self.to_string())
    }
}

/// A complete class-file plan plus the constant pool built while lowering
/// bytecode. Serialization completes structural interning and class-file layout.
pub struct ClassPlan {
    class_span: Span,
    class_file: ClassFile,
    constant_pool: ConstantPool,
}

impl ClassPlan {
    pub fn to_bytes(self) -> CompileResult<Vec<u8>> {
        self.class_file
            .to_bytes(self.constant_pool)
            .map_err(|err| CodegenError::Classfile(err).into_diagnostic(self.class_span))
    }
}

/// Build the typed bytecode and class-file model without serializing it.
pub fn plan(
    unit: &CompilationUnit,
    analysis: &Analysis,
    source_file: &str,
) -> CompileResult<ClassPlan> {
    assert_eq!(
        unit.exprs.identity(),
        analysis.arena_identity(),
        "analysis belongs to a different expression arena"
    );
    assert_eq!(
        unit.class.methods.len(),
        analysis.methods.len(),
        "analysis method count does not match the compilation unit"
    );
    let mut cp = ConstantPool::new();
    let class = &unit.class;

    let mut methods = Vec::new();
    methods.push(lowering::gen_init(
        &mut cp,
        analysis.default_constructor(),
        class.line,
        class.name_span,
    )?);
    for (m, info) in class.methods.iter().zip(&analysis.methods) {
        methods.push(lowering::gen_method(&mut cp, m, info, &unit.exprs)?);
    }

    let class_file = ClassFile::new(
        0x0021, // ACC_PUBLIC | ACC_SUPER
        class.name.clone(),
        class.super_class.clone(),
        methods,
        source_file,
    );
    Ok(ClassPlan {
        class_span: class.name_span,
        class_file,
        constant_pool: cp,
    })
}

/// Compile one parsed+analyzed class into `.class` bytes.
pub fn generate(
    unit: &CompilationUnit,
    analysis: &Analysis,
    source_file: &str,
) -> CompileResult<Vec<u8>> {
    plan(unit, analysis, source_file)?.to_bytes()
}

#[cfg(test)]
mod tests {
    use super::instruction::{
        GOTO, GOTO_W, ICONST_0, ICONST_1, ICONST_M1, IDIV, IF_ICMPGE, IF_ICMPNE, IFEQ, IFNE,
        ILOAD_0, ISTORE_0, RETURN, is_cond_branch_opcode,
    };
    use super::plan;
    use crate::classfile::{Attribute, CodeAttribute, StackMapTable};

    fn plan_main(body: &str) -> CodeAttribute {
        let source =
            format!("public class X {{ public static void main(String[] args) {{ {body} }} }}");
        let tokens = crate::lexer::lex(&source).unwrap();
        let unit = crate::parser::parse(tokens).unwrap();
        let analysis = crate::sema::analyze(&unit).unwrap();
        let class_plan = plan(&unit, &analysis, "X.java").unwrap();
        let main = class_plan
            .class_file
            .methods
            .into_iter()
            .find(|method| method.name == "main")
            .expect("planned class has no main method");
        main.attributes
            .into_iter()
            .find_map(|attribute| match attribute {
                Attribute::Code(code) => Some(code),
                _ => None,
            })
            .expect("main method has no Code attribute")
    }

    fn stack_map(code: &CodeAttribute) -> Option<&StackMapTable> {
        code.attributes
            .iter()
            .find_map(|attribute| match attribute {
                Attribute::StackMapTable(stack_map) => Some(stack_map),
                _ => None,
            })
    }

    /// Decode `(pc, opcode)` pairs for small test bodies containing only known
    /// 1-byte opcodes, 3-byte narrow branches, or 5-byte `goto_w`.
    fn decode_narrow_opcodes(code: &[u8]) -> Vec<(u16, u8)> {
        let mut out = Vec::new();
        let mut pc = 0;
        while pc < code.len() {
            let op = code[pc];
            out.push((pc as u16, op));
            pc += match op {
                GOTO => 3,
                GOTO_W => 5,
                op if is_cond_branch_opcode(op) => 3,
                ICONST_M1..=0x08 | IDIV | RETURN => 1,
                op if (ILOAD_0..=ILOAD_0 + 3).contains(&op)
                    || (ISTORE_0..=ISTORE_0 + 3).contains(&op) =>
                {
                    1
                }
                other => panic!("unexpected multi-byte or unknown test opcode: {other:#x}"),
            };
        }
        out
    }

    #[test]
    fn code_free_shortcuts_emit_no_diamonds_or_stack_maps() {
        let shortcut_print = plan_main("boolean value = false; System.out.println(true || value);");
        let literal_print = plan_main("boolean value = false; System.out.println(true);");
        assert_eq!(shortcut_print.code, literal_print.code);
        assert!(
            stack_map(&shortcut_print).is_none(),
            "code-free shortcut should not emit branches or stack-map frames"
        );

        let plain_assign = plan_main("boolean b = true; b = b;");
        for body in [
            "boolean b = true; b = true && b;",
            "boolean b = true; b = false || b;",
        ] {
            let lowered = plan_main(body);
            assert_eq!(
                lowered.code, plain_assign.code,
                "unexpected code for {body}"
            );
            assert!(
                stack_map(&lowered).is_none(),
                "branchless shortcut emitted a stack map for {body}"
            );
        }
    }

    #[test]
    fn direct_lowering_uses_zero_branch_and_omits_dead_else_gotos() {
        let rhs_shortcut = plan_main("boolean b = true; if (b == (false && b)) {}");
        let rhs_literal = plan_main("boolean b = true; if (b == false) {}");
        assert_eq!(rhs_shortcut.code, rhs_literal.code);
        let rhs_ops: Vec<u8> = decode_narrow_opcodes(&rhs_shortcut.code)
            .into_iter()
            .map(|(_, op)| op)
            .collect();
        assert!(
            rhs_ops.contains(&IFNE) && !rhs_ops.contains(&IF_ICMPNE),
            "expected compare-with-zero branch for code-free false RHS, got {rhs_ops:x?}"
        );

        let one_arm = plan_main("int a = 1; int b = 2; if (a < b) {}");
        let one_arm_ops: Vec<u8> = decode_narrow_opcodes(&one_arm.code)
            .into_iter()
            .map(|(_, op)| op)
            .collect();
        assert!(
            one_arm_ops.contains(&IF_ICMPGE)
                && !one_arm_ops.contains(&GOTO)
                && !one_arm_ops.contains(&GOTO_W),
            "one-arm if should emit a single conditional jump without trailing goto"
        );
        assert_eq!(
            plan_main("int a = 1; int b = 2; if (a < b) {} else {}").code,
            one_arm.code,
        );
        assert_eq!(
            plan_main("int a = 1; int b = 2; if (a < b) {} else { if (false) { a = 3; } }").code,
            one_arm.code,
        );
    }

    #[test]
    fn statically_decided_runtime_conditions_keep_prefix_and_frames() {
        for (body, expected_branch, expected_tail_const) in [
            ("if ((1 / 0 == 0) || true) {}", IFEQ, None),
            ("if (((1 / 0 == 0) || true) && false) {}", IFEQ, None),
            ("boolean x = (1 / 0 == 0) && false;", IFNE, Some(ICONST_0)),
            ("boolean x = (1 / 0 == 0) || true;", IFEQ, Some(ICONST_1)),
        ] {
            let lowered = plan_main(body);
            let decoded = decode_narrow_opcodes(&lowered.code);
            let ops: Vec<u8> = decoded.iter().map(|&(_, op)| op).collect();
            assert!(ops.contains(&IDIV), "missing runtime division for {body}");
            let (branch_pc, _) = decoded
                .iter()
                .copied()
                .find(|&(_, op)| op == expected_branch)
                .unwrap_or_else(|| panic!("missing expected branch for {body}"));
            let branch_offset = i16::from_be_bytes([
                lowered.code[usize::from(branch_pc) + 1],
                lowered.code[usize::from(branch_pc) + 2],
            ]);
            let target_pc = (i32::from(branch_pc) + i32::from(branch_offset)) as u16;
            let map = stack_map(&lowered).expect("expected StackMapTable for runtime prefix");
            assert_eq!(map.frames.len(), 1, "unexpected frame count for {body}");
            assert_eq!(
                map.frames[0].offset, target_pc,
                "stack-map frame does not match branch target for {body}"
            );
            if let Some(const_op) = expected_tail_const {
                assert!(
                    decoded.contains(&(target_pc, const_op)),
                    "expected constant materialization at target PC for {body}"
                );
            } else {
                assert!(
                    decoded.contains(&(target_pc, RETURN)),
                    "expected branch target to land on return for {body}"
                );
            }
        }
    }

    #[test]
    fn codegen_error_and_class_plan_map_limits_to_njc0001_with_exact_spans() {
        use crate::diagnostic::{DiagnosticCode, ErrorKind};
        use crate::span::Span;

        let span = Span::new(10, 20);
        let stack_diag = super::CodegenError::MaxStackOverflow.into_diagnostic(span);
        assert_eq!(stack_diag.code, DiagnosticCode::CodegenError);
        assert_eq!(stack_diag.kind(), ErrorKind::SyntaxError);
        assert_eq!(stack_diag.span, span);
        assert_eq!(
            stack_diag.message,
            "operand stack depth exceeds 65535 words"
        );

        let source = "public class Overflow { public static void main(String[] args) {} }";
        let tokens = crate::lexer::lex(source).unwrap();
        let unit = crate::parser::parse(tokens).unwrap();
        let analysis = crate::sema::analyze(&unit).unwrap();
        let mut class_plan = plan(&unit, &analysis, "Overflow.java").unwrap();
        let mut val = 0i32;
        while class_plan.constant_pool.count() < u16::MAX {
            class_plan.constant_pool.integer(val).unwrap();
            val += 1;
        }
        let err = class_plan.to_bytes().unwrap_err();
        assert_eq!(err.code, DiagnosticCode::CodegenError);
        assert_eq!(err.kind(), ErrorKind::SyntaxError);
        assert_eq!(err.span, unit.class.name_span);
        assert_eq!(err.message, "constant pool count exceeds 65535");
    }
}
