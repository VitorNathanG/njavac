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
        methods.push(lowering::gen_method(
            &mut cp,
            m,
            analysis,
            info,
            &unit.exprs,
        )?);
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
        BIPUSH, DADD, DCONST_1, DLOAD, DLOAD_0, DMUL, DSTORE, DSTORE_0, DUP, DUP2, GETSTATIC, GOTO,
        GOTO_W, I2B, IADD, ICONST_0, ICONST_1, ICONST_M1, IDIV, IF_ICMPGE, IF_ICMPLT, IF_ICMPNE,
        IFEQ, IFNE, IINC, ILOAD, ILOAD_0, IMUL, INVOKEVIRTUAL, ISTORE, ISTORE_0, LADD, LDC2_W,
        LLOAD, LLOAD_0, LMUL, LSTORE, LSTORE_0, RETURN, is_cond_branch_opcode,
    };
    use super::{ClassPlan, plan};
    use crate::classfile::{Attribute, CodeAttribute, StackMapTable};

    fn main_code(class_plan: ClassPlan) -> CodeAttribute {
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

    fn plan_main(body: &str) -> CodeAttribute {
        let source =
            format!("public class X {{ public static void main(String[] args) {{ {body} }} }}");
        let tokens = crate::lexer::lex(&source).unwrap();
        let unit = crate::parser::parse(tokens).unwrap();
        let analysis = crate::sema::analyze(&unit).unwrap();
        main_code(plan(&unit, &analysis, "X.java").unwrap())
    }

    fn stack_map(code: &CodeAttribute) -> Option<&StackMapTable> {
        code.attributes
            .iter()
            .find_map(|attribute| match attribute {
                Attribute::StackMapTable(stack_map) => Some(stack_map),
                _ => None,
            })
    }

    /// Decode `(pc, opcode)` pairs for small test bodies containing known narrow
    /// instructions and `goto_w`.
    fn decode_narrow_opcodes(code: &[u8]) -> Vec<(u16, u8)> {
        let mut out = Vec::new();
        let mut pc = 0;
        while pc < code.len() {
            let op = code[pc];
            out.push((pc as u16, op));
            pc += match op {
                GOTO | IINC | LDC2_W => 3,
                GOTO_W => 5,
                op if is_cond_branch_opcode(op) => 3,
                BIPUSH | ILOAD | LLOAD | DLOAD | ISTORE | LSTORE | DSTORE => 2,
                ICONST_M1..=DCONST_1
                | DUP
                | DUP2
                | IADD
                | LADD
                | DADD
                | IMUL
                | LMUL
                | DMUL
                | IDIV
                | I2B
                | RETURN => 1,
                op if (ILOAD_0..=ILOAD_0 + 3).contains(&op)
                    || (LLOAD_0..=LLOAD_0 + 3).contains(&op)
                    || (DLOAD_0..=DLOAD_0 + 3).contains(&op)
                    || (ISTORE_0..=ISTORE_0 + 3).contains(&op)
                    || (LSTORE_0..=LSTORE_0 + 3).contains(&op)
                    || (DSTORE_0..=DSTORE_0 + 3).contains(&op) =>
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
            plan_main("int a = 1; int b = 2; if (a < b) {} else ;").code,
            one_arm.code,
        );
        assert_eq!(
            plan_main("int a = 1; int b = 2; if (a < b) {} else { int c; }").code,
            one_arm.code,
        );
        assert_eq!(
            plan_main("int a = 1; int b = 2; if (a < b) {} else { if (true) {} }").code,
            one_arm.code,
        );
        assert_eq!(
            plan_main("int a = 1; int b = 2; if (a < b) {} else { if (false) { a = 3; } }").code,
            one_arm.code,
        );

        // Live else arms covering every positive branch of stmt_emits_code must emit
        // a trailing GOTO plus the else body's side effect or exception path.
        for (body, expected_op) in [
            (
                "int a = 1; int b = 2; if (a < b) {} else { int c, d = 3; }",
                ISTORE,
            ),
            (
                "int a = 1; int b = 2; if (a < b) {} else { int c = 3, d; }",
                ISTORE_0 + 3,
            ),
            (
                "int a = 1; int b = 2; if (a < b) {} else { if (true) { a = 3; } }",
                ISTORE_0 + 1,
            ),
            (
                "int a = 1; int b = 2; if (a < b) {} else { if (false) {} else { a = 3; } }",
                ISTORE_0 + 1,
            ),
            (
                "int a = 1; int b = 2; if (a < b) {} else { if ((a = 3) > 0) {} }",
                ISTORE_0 + 1,
            ),
            (
                "int a = 1; int b = 2; if (a < b) {} else { if ((1 / 0 == 0) && false) {} }",
                IDIV,
            ),
        ] {
            let ops: Vec<u8> = decode_narrow_opcodes(&plan_main(body).code)
                .into_iter()
                .map(|(_, op)| op)
                .collect();
            assert!(
                ops.contains(&GOTO) && ops.contains(&expected_op),
                "expected GOTO and 0x{expected_op:02x} for live else `{body}`, got {ops:x?}"
            );
        }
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

    #[test]
    fn lazy_frame_locals_emits_exact_stack_map_frames_for_value_branches_and_if_goto() {
        use crate::classfile::VerificationType;

        let args = VerificationType::Object("[Ljava/lang/String;".into());
        let int = VerificationType::Integer;
        let ps = VerificationType::Object("java/io/PrintStream".into());

        let frame_pairs = |body: &str| -> Vec<(Vec<VerificationType>, Vec<VerificationType>)> {
            let code = plan_main(body);
            let map = stack_map(&code).expect("expected StackMapTable");
            map.frames
                .iter()
                .map(|frame| {
                    (
                        map.locals_table[frame.locals.0].clone(),
                        frame.stack.clone(),
                    )
                })
                .collect()
        };

        let two_ints = vec![args.clone(), int.clone(), int.clone()];
        let three_ints = vec![args.clone(), int.clone(), int.clone(), int.clone()];

        // LocalDecl and first-assignment Assign both exclude the uninitialized LHS local.
        for body in [
            "int i0 = 1; int i1 = 2; boolean out = i0 < i1;",
            "int i0 = 1; int i1 = 2; boolean out; out = i0 < i1;",
            "int i0 = 1; int i1 = 2; boolean out = (boolean) (i0 < i1);",
        ] {
            assert_eq!(
                frame_pairs(body),
                vec![
                    (two_ints.clone(), vec![]),
                    (two_ints.clone(), vec![int.clone()]),
                ],
                "unexpected frames for `{body}`"
            );
        }

        // CompoundAssign and asymmetric Binary preserve the live Int operand stack.
        for body in [
            "int i0 = 1; int i1 = 2; boolean flag = true; flag &= i0 < i1;",
            "int i0 = 1; int i1 = 2; boolean p = true; boolean out = p & (i0 < i1);",
        ] {
            assert_eq!(
                frame_pairs(body),
                vec![
                    (three_ints.clone(), vec![int.clone()]),
                    (three_ints.clone(), vec![int.clone(), int.clone()]),
                ],
                "unexpected live-Int frames for `{body}`"
            );
        }

        // Call argument preserves the live PrintStream receiver on the operand stack.
        assert_eq!(
            frame_pairs("int i0 = 1; int i1 = 2; System.out.println(i0 < i1);"),
            vec![
                (two_ints.clone(), vec![ps.clone()]),
                (two_ints.clone(), vec![ps, int.clone()]),
            ]
        );

        // Non-throwing Always in value position emits a single empty-stack fallthrough frame.
        assert_eq!(
            frame_pairs("int i0 = 1; int i1 = 2; boolean out = (i0 < i1) && false;"),
            vec![(two_ints.clone(), vec![])]
        );

        // if/else with straight-line arms records distinct else and exit frames.
        assert_eq!(
            frame_pairs("int i0 = 1; int i1 = 2; int r; if (i0 < i1) { r = 10; } else { r = 20; }",),
            vec![(two_ints.clone(), vec![]), (three_ints, vec![])]
        );

        // Value-position asymmetric Logical and Conditional merge_label frames exclude
        // arm-only assignments (`x`) so verifier joins use `expr_after`.
        let one_int = vec![args, int.clone()];
        assert_eq!(
            frame_pairs("boolean c = true; int x; boolean r = c && (x = 1) > 0;"),
            vec![
                (one_int.clone(), vec![]),
                (one_int.clone(), vec![int.clone()]),
            ]
        );
        assert_eq!(
            frame_pairs("boolean c = true; int x; boolean r = c || (x = 1) < 0;"),
            vec![
                (one_int.clone(), vec![]),
                (two_ints.clone(), vec![]),
                (one_int.clone(), vec![int.clone()]),
            ]
        );
        assert_eq!(
            frame_pairs("boolean c = true; int x; boolean r = c ? (x = 1) > 0 : false;"),
            vec![
                (two_ints.clone(), vec![]),
                (two_ints, vec![int.clone()]),
                (one_int.clone(), vec![]),
                (one_int, vec![int]),
            ]
        );
    }

    #[test]
    fn straight_line_500_locals_and_500_calls_emits_no_stack_map() {
        use std::fmt::Write as _;

        let mut body = String::new();
        for i in 0..500usize {
            match i % 4 {
                0 => writeln!(body, "int v{i} = {i};").unwrap(),
                1 => writeln!(body, "long v{i} = {i}L;").unwrap(),
                2 => writeln!(body, "double v{i} = {i}.5;").unwrap(),
                _ => writeln!(body, "float v{i} = {i}.25f;").unwrap(),
            }
        }
        for i in 0..500usize {
            writeln!(body, "System.out.println(v{i});").unwrap();
        }
        let code = plan_main(&body);
        assert!(stack_map(&code).is_none());
        assert_eq!(code.max_locals, 1 + 125 * (1 + 2 + 2 + 1));
    }

    #[test]
    fn out_of_order_expr_ids_compile_without_stack_map() {
        use crate::ast::{
            CallArgs, Class, CompilationUnit, ExprArena, ExprKind, JAVA_LANG_OBJECT,
            LocalDeclarator, Method, Name, Param, PrimitiveType, Stmt, StmtKind, Type,
        };
        use crate::sema::PrimitiveConstant;
        use crate::span::Span;

        // Allocate statement 2's call expression before statement 1's initializer.
        let mut exprs = ExprArena::default();
        let arg = exprs.alloc(ExprKind::IntLit(0));
        let sys = exprs.alloc(ExprKind::Name(Name {
            text: "System".into(),
            span: Span::new(10, 16),
        }));
        let out = exprs.alloc(ExprKind::Select {
            qualifier: sys,
            name: Name {
                text: "out".into(),
                span: Span::new(17, 20),
            },
        });
        let prn = exprs.alloc(ExprKind::Select {
            qualifier: out,
            name: Name {
                text: "println".into(),
                span: Span::new(21, 28),
            },
        });
        let call_expr = exprs.alloc(ExprKind::Call {
            target: prn,
            args: CallArgs {
                first: Some(arg),
                rest: Vec::new(),
            },
        });
        let init_expr = exprs.alloc(ExprKind::IntLit(1));
        assert!(call_expr.index() < init_expr.index());

        let unit = CompilationUnit {
            span: Span::new(0, 90),
            class: Class {
                span: Span::new(0, 90),
                name: "OutOfOrder".into(),
                name_span: Span::new(0, 10),
                super_class: JAVA_LANG_OBJECT.into(),
                line: 1,
                methods: vec![Method {
                    span: Span::new(0, 80),
                    name: "main".into(),
                    name_span: Span::new(1, 5),
                    is_static: true,
                    return_type: Type::Void,
                    params: vec![Param {
                        span: Span::new(6, 15),
                        is_final: false,
                        name: Name {
                            text: "args".into(),
                            span: Span::new(11, 15),
                        },
                        ty: Type::string_array(),
                    }],
                    body: vec![
                        Stmt {
                            span: Span::new(20, 30),
                            line: 2,
                            kind: StmtKind::LocalDecl {
                                is_final: false,
                                ty: PrimitiveType::Int.into(),
                                declarators: vec![LocalDeclarator {
                                    span: Span::new(24, 30),
                                    line: 2,
                                    name: Name {
                                        text: "a".into(),
                                        span: Span::new(24, 25),
                                    },
                                    init: Some(init_expr),
                                }],
                            },
                        },
                        Stmt {
                            span: Span::new(31, 60),
                            line: 3,
                            kind: StmtKind::Expr(call_expr),
                        },
                    ],
                    close_line: 4,
                }],
            },
            exprs,
        };

        let analysis = crate::sema::analyze(&unit).unwrap();
        assert_eq!(
            analysis.expr_type(init_expr),
            &Type::Primitive(PrimitiveType::Int)
        );
        assert_eq!(
            analysis.expr_constant(init_expr),
            Some(PrimitiveConstant::Int(1))
        );
        assert_eq!(analysis.call(call_expr).invocation().descriptor(), "(I)V");

        let class_plan = plan(&unit, &analysis, "OutOfOrder.java").unwrap();
        let code = main_code(class_plan);
        assert!(stack_map(&code).is_none());
        assert_eq!(code.max_locals, 2);
        assert_eq!(code.max_stack, 2);
        assert_eq!(code.code.len(), 10);
        assert_eq!(code.code[0], ICONST_1);
        assert_eq!(code.code[1], ISTORE_0 + 1);
        assert_eq!(code.code[2], GETSTATIC);
        assert_eq!(code.code[5], ICONST_0);
        assert_eq!(code.code[6], INVOKEVIRTUAL);
        assert_eq!(code.code[9], RETURN);
    }

    #[test]
    fn statement_updates_omit_dup_and_value_postfix_long_uses_dup2_with_exact_max_stack() {
        let stmt_body = "\
            int i = 1; i = 2; i += 3; i *= 2; i++; ++i;
            byte b = 1; b = 2; b += 3; b *= 2; b++; ++b;
            long l = 1L; l = 2L; l += 3L; l *= 2L; l++; ++l;
            double d = 1.0; d = 2.0; d += 1.0; d *= 1.0; d++; ++d;";
        let stmt_code = plan_main(stmt_body);
        let stmt_ops: Vec<u8> = decode_narrow_opcodes(&stmt_code.code)
            .into_iter()
            .map(|(_, op)| op)
            .collect();
        assert!(
            !stmt_ops.contains(&DUP) && !stmt_ops.contains(&DUP2),
            "statement-position Assign/CompoundAssign/Update emitted DUP/DUP2: {stmt_ops:x?}"
        );

        let postfix_long = plan_main("long l = 1L; long r = 1L + (l++);");
        let postfix_ops: Vec<u8> = decode_narrow_opcodes(&postfix_long.code)
            .into_iter()
            .map(|(_, op)| op)
            .collect();
        assert!(
            postfix_ops.contains(&DUP2),
            "missing DUP2 in {postfix_ops:x?}"
        );
        assert_eq!(postfix_long.max_stack, 8);
    }

    #[test]
    fn ternary_short_circuit_folding_and_then_can_fallthrough_emit_exact_bytecode() {
        let folded = plan_main("int x = true ? 1 : 1 / 0;");
        let folded_ops: Vec<u8> = decode_narrow_opcodes(&folded.code)
            .into_iter()
            .map(|(_, op)| op)
            .collect();
        assert!(folded_ops.contains(&ICONST_1));
        assert!(!folded_ops.contains(&IDIV));
        assert!(stack_map(&folded).is_none());

        let abrupt = plan_main("int x = true ? 1 / 0 : 2;");
        let abrupt_ops: Vec<u8> = decode_narrow_opcodes(&abrupt.code)
            .into_iter()
            .map(|(_, op)| op)
            .collect();
        assert!(abrupt_ops.contains(&IDIV));

        for (body, expected_cmp_op) in [
            (
                "boolean c = true; int x = 1, y = 2; if (c ? false : x < y) { x = 1; }",
                IF_ICMPGE,
            ),
            (
                "boolean c = true; int x = 1, y = 2; if (!(c ? true : x < y)) { x = 1; }",
                IF_ICMPLT,
            ),
        ] {
            let code = plan_main(body);
            let decoded = decode_narrow_opcodes(&code.code);
            let gotos: Vec<(u16, u8)> = decoded
                .iter()
                .copied()
                .filter(|&(_, op)| op == GOTO || op == GOTO_W)
                .collect();
            assert_eq!(gotos.len(), 1, "expected exactly one GOTO for {body}");
            let (goto_pc, goto_op) = gotos[0];
            assert_eq!(goto_op, GOTO);
            let goto_offset = i16::from_be_bytes([
                code.code[usize::from(goto_pc) + 1],
                code.code[usize::from(goto_pc) + 2],
            ]);
            let end_pc = (i32::from(goto_pc) + i32::from(goto_offset)) as u16;
            assert!(decoded.contains(&(end_pc, RETURN)));
            assert!(
                decoded.iter().any(|&(_, op)| op == expected_cmp_op),
                "missing expected comparison branch for {body}"
            );
            let map = stack_map(&code).expect("expected StackMapTable");
            assert_eq!(map.frames.len(), 2, "expected 2 frames for {body}");
            assert_eq!(map.frames[1].offset, end_pc);
        }
    }
}
