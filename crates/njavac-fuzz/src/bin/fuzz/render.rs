use crate::model::{
    BinOp, BracePlacement, CaseKind, CmpOp, FExpr, FExprKind, FStmt, IfArm, IfStmt, LogOp,
    MultilineAssignment, PrintArg, Prog, SourceLayout, SpecialLayout, StatementLeadingTrivia,
    StatementsPerLine, Val,
};

pub(super) fn render(prog: &Prog) -> String {
    if prog.kind == CaseKind::UnsupportedWhile {
        return render_unsupported_while(prog);
    }
    if prog.kind == CaseKind::MixedLineTerminators {
        return render_mixed_line_terminators(prog);
    }
    if let SpecialLayout::NearLineLimit { executable_line } = prog.layout.special {
        return render_near_line_limit(prog, executable_line);
    }

    Renderer::new(prog, prog.layout).render_program()
}

fn render_unsupported_while(prog: &Prog) -> String {
    assert!(prog.locals.is_empty());
    assert!(prog.body.is_empty());
    assert_eq!(prog.parameter_name.token(), "args");
    format!(
        "public class {} {{\n    public static void main(String[] args) {{\n        while (true) {{}}\n    }}\n}}\n",
        prog.name.class
    )
}

fn render_near_line_limit(prog: &Prog, executable_line: u16) -> String {
    let [FStmt::Println(PrintArg::Expr(expr))] = prog.body.as_slice() else {
        panic!("near-line-limit scenario lost its single integer print");
    };
    assert!(matches!(expr.kind(), FExprKind::Lit(Val::I(1))));
    assert!(executable_line >= 3);
    let mut out = String::with_capacity(usize::from(executable_line) + 128);
    out.push_str(&format!("public class {} {{\n", prog.name.class));
    out.push_str(&format!(
        "    public static void main(String[] {}) {{\n",
        prog.parameter_name.token()
    ));
    out.extend(std::iter::repeat_n('\n', usize::from(executable_line - 3)));
    out.push_str("        System.out.println(1); } }");
    assert_eq!(java_line_count(&out), usize::from(executable_line));
    assert_eq!(
        java_line_terminator_count(&out),
        usize::from(executable_line - 1)
    );
    assert!(!matches!(out.as_bytes().last(), Some(b'\r' | b'\n')));
    out
}

fn render_mixed_line_terminators(prog: &Prog) -> String {
    let [cr, lf, crlf, print] = prog.body.as_slice() else {
        panic!("mixed-line-terminator scenario lost its four statements");
    };
    let mut s = String::from("// Scheduled: LF, bare CR, and CRLF each count once.\n");
    s.push_str(&format!("public class {} {{\r", prog.name.class));
    s.push_str(&format!(
        "    public static void main(String[] {}) {{\r\n",
        prog.parameter_name.token()
    ));
    render_stmt_with_ending(prog, cr, "\r", &mut s);
    s.push_str("        // A bare CR must end this comment.\r");
    render_stmt_with_ending(prog, lf, "\n", &mut s);
    s.push_str("        // CRLF must end this comment once.\r\n");
    render_stmt_with_ending(prog, crlf, "\r\n", &mut s);
    render_stmt_with_ending(prog, print, "\n", &mut s);
    s.push_str("    }\r\n}\n");
    s
}

fn render_stmt_with_ending(prog: &Prog, stmt: &FStmt, ending: &str, out: &mut String) {
    let mut renderer = Renderer::new(prog, SourceLayout::default());
    renderer.render_stmt_list(std::slice::from_ref(stmt), 2);
    assert_eq!(renderer.out.pop(), Some('\n'));
    out.push_str(&renderer.out);
    out.push_str(ending);
}

struct Renderer<'a> {
    prog: &'a Prog,
    layout: SourceLayout,
    out: String,
}

impl<'a> Renderer<'a> {
    fn new(prog: &'a Prog, mut layout: SourceLayout) -> Self {
        if layout.special == SpecialLayout::PackedCode {
            layout.statements_per_line = StatementsPerLine::Unlimited;
            layout.brace_placement = BracePlacement::SameLine;
        }
        Renderer {
            prog,
            layout,
            out: String::new(),
        }
    }

    fn render_program(mut self) -> String {
        let sep = self.sep();
        self.out.push_str("public");
        self.out.push_str(sep);
        self.out.push_str("class");
        self.out.push_str(sep);
        self.out.push_str(&self.prog.name.class);
        self.open_brace(0);

        self.indent(1);
        for token in ["public", "static", "void"] {
            self.out.push_str(token);
            self.out.push_str(sep);
        }
        self.out.push_str("main(String[]");
        self.out.push_str(sep);
        self.out.push_str(self.prog.parameter_name.token());
        self.out.push(')');
        self.open_brace(1);
        self.render_stmt_list(&self.prog.body, 2);
        self.indent(1);
        self.out.push('}');
        self.newline();
        self.out.push('}');
        self.newline();
        self.out
    }

    fn render_stmt_list(&mut self, stmts: &[FStmt], indent: usize) {
        let mut on_line = 0;
        for stmt in stmts {
            if let FStmt::If(if_stmt) = stmt {
                if on_line != 0 {
                    self.newline();
                    on_line = 0;
                }
                self.start_stmt(indent, false);
                self.render_if(if_stmt, indent, false);
                continue;
            }

            let inline = on_line != 0;
            self.start_stmt(indent, inline);
            self.render_simple_stmt(stmt, indent);
            on_line += 1;
            if self.simple_stmt_is_multiline(stmt)
                || on_line >= self.layout.statements_per_line.limit()
            {
                self.newline();
                on_line = 0;
            }
        }
        if on_line != 0 {
            self.newline();
        }
    }

    fn render_simple_stmt(&mut self, stmt: &FStmt, indent: usize) {
        let sep = self.sep();
        match stmt {
            FStmt::Decl { ty, local, init } => {
                self.out.push_str(ty.kw());
                self.out.push_str(sep);
                self.local(*local);
                if let Some(init) = init {
                    self.out.push_str(sep);
                    self.out.push('=');
                    self.assignment_value(init, indent);
                }
                self.out.push(';');
            }
            FStmt::Assign { local, value } => {
                self.local(*local);
                self.out.push_str(sep);
                self.out.push('=');
                self.assignment_value(value, indent);
                self.out.push(';');
            }
            FStmt::Compound { local, op, value } => {
                self.local(*local);
                self.out.push_str(sep);
                self.out.push_str(op.sym());
                self.out.push('=');
                self.assignment_value(value, indent);
                self.out.push(';');
            }
            FStmt::IncDec { local, prefix, inc } => {
                let op = if *inc { "++" } else { "--" };
                if *prefix {
                    self.out.push_str(op);
                    self.local(*local);
                } else {
                    self.local(*local);
                    self.out.push_str(op);
                }
                self.out.push(';');
            }
            FStmt::Println(arg) => {
                self.out.push_str("System.out.println(");
                match arg {
                    PrintArg::Str(string) => {
                        self.out.extend(std::iter::repeat_n('(', string.parens));
                        self.out.push_str(string.literal.token());
                        self.out.extend(std::iter::repeat_n(')', string.parens));
                    }
                    PrintArg::Expr(expr) => self.out.push_str(&self.expr(expr)),
                }
                self.out.push_str(");");
            }
            FStmt::If(_) => unreachable!("if statements use render_if"),
        }
    }

    fn render_if(&mut self, if_stmt: &IfStmt, indent: usize, start: bool) {
        if start {
            self.start_stmt(indent, false);
        }
        self.out.push_str("if");
        self.out.push_str(self.sep());
        self.out.push('(');
        self.out.push_str(&self.expr(if_stmt.cond()));
        self.out.push(')');
        let then_block = if_stmt.then_arm().block_body().is_some();
        self.render_arm(if_stmt.then_arm(), indent);

        let Some(else_arm) = if_stmt.else_arm() else {
            if then_block {
                self.newline();
            }
            return;
        };
        if then_block {
            self.out.push_str(self.sep());
        } else {
            self.indent(indent);
        }
        self.out.push_str("else");
        match else_arm.unbraced_stmt() {
            Some(FStmt::If(nested)) => {
                self.out.push_str(self.sep());
                self.render_if(nested, indent, false);
            }
            _ => {
                let block = else_arm.block_body().is_some();
                self.render_arm(else_arm, indent);
                if block {
                    self.newline();
                }
            }
        }
    }

    fn render_arm(&mut self, arm: &IfArm, indent: usize) {
        if let Some(body) = arm.block_body() {
            self.open_brace(indent);
            self.render_stmt_list(body, indent + 1);
            self.indent(indent);
            self.out.push('}');
        } else if let Some(stmt) = arm.unbraced_stmt() {
            self.newline();
            self.render_stmt_list(std::slice::from_ref(stmt), indent + 1);
        }
    }

    fn simple_stmt_is_multiline(&self, stmt: &FStmt) -> bool {
        self.layout.multiline_assignment == MultilineAssignment::ValueOnNextLine
            && matches!(
                stmt,
                FStmt::Decl { init: Some(_), .. } | FStmt::Assign { .. } | FStmt::Compound { .. }
            )
    }

    fn assignment_value(&mut self, value: &FExpr, indent: usize) {
        if self.layout.multiline_assignment == MultilineAssignment::ValueOnNextLine {
            self.newline();
            self.indent(indent + 1);
        } else {
            self.out.push_str(self.sep());
        }
        self.out.push_str(&self.expr(value));
    }

    fn start_stmt(&mut self, indent: usize, inline: bool) {
        if inline {
            self.out.push(' ');
        } else {
            self.indent(indent);
        }
        match self.layout.statement_leading_trivia {
            StatementLeadingTrivia::None => {}
            StatementLeadingTrivia::Space => self.out.push(' '),
            StatementLeadingTrivia::BlockComment => self.out.push_str("/*stmt*/"),
            StatementLeadingTrivia::LineComment => {
                self.out.push_str("// stmt");
                self.newline();
                self.indent(indent);
            }
        }
    }

    fn open_brace(&mut self, indent: usize) {
        match self.layout.brace_placement {
            BracePlacement::SameLine => self.out.push_str(" {"),
            BracePlacement::NextLine => {
                self.newline();
                self.indent(indent);
                self.out.push('{');
            }
        }
        self.newline();
    }

    fn local(&mut self, local: usize) {
        self.out.push_str(self.prog.local_prefix.token());
        self.out.push_str(&local.to_string());
    }

    fn expr(&self, expr: &FExpr) -> String {
        render_expr_at(expr, 0, false, self.prog.local_prefix.token(), self.sep())
    }

    fn sep(&self) -> &'static str {
        self.layout.token_separator.token()
    }

    fn indent(&mut self, depth: usize) {
        for _ in 0..depth {
            self.out.push_str(self.layout.indentation.unit());
        }
    }

    fn newline(&mut self) {
        self.out.push_str(self.layout.line_ending.token());
    }
}

pub(super) fn java_line_terminator_count(source: &str) -> usize {
    let bytes = source.as_bytes();
    let mut count = 0;
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\r' => {
                count += 1;
                index += 1;
                if bytes.get(index) == Some(&b'\n') {
                    index += 1;
                }
            }
            b'\n' => {
                count += 1;
                index += 1;
            }
            _ => index += 1,
        }
    }
    count
}

pub(super) fn java_line_count(source: &str) -> usize {
    java_line_terminator_count(source)
        + usize::from(
            !source.is_empty() && !matches!(source.as_bytes().last(), Some(b'\r') | Some(b'\n')),
        )
}

/// Render only grammar-required parentheses; `FExpr::Paren` is the sole source of
/// deliberate grouping. This distinction is byte-visible for boolean lowering.
fn render_expr_at(
    e: &FExpr,
    parent_prec: u8,
    right_child: bool,
    local_prefix: &str,
    sep: &str,
) -> String {
    let prec = expr_prec(e);
    let body = match e.kind() {
        FExprKind::Lit(v) => render_val(v),
        FExprKind::Local(i, _) => format!("{local_prefix}{i}"),
        FExprKind::Neg(x) => format!(
            "-{sep}{}",
            render_expr_at(x, prec, false, local_prefix, sep)
        ),
        FExprKind::BitNot(x) => format!("~{}", render_expr_at(x, prec, false, local_prefix, sep)),
        FExprKind::Not(x) => format!("!{}", render_expr_at(x, prec, false, local_prefix, sep)),
        FExprKind::Paren(x) => format!("({})", render_expr_at(x, 0, false, local_prefix, sep)),
        FExprKind::Cast(ty, x) => format!(
            "({}){sep}{}",
            ty.kw(),
            render_expr_at(x, prec, false, local_prefix, sep)
        ),
        FExprKind::Bin(op, l, r) => {
            // A slash adjacent to a slash-starting block-comment separator would
            // become `//` and comment out the rest of the source line.
            let op_sep = if matches!(op, BinOp::Div) && sep.starts_with('/') {
                " "
            } else {
                sep
            };
            format!(
                "{}{op_sep}{}{op_sep}{}",
                render_expr_at(l, prec, false, local_prefix, sep),
                op.sym(),
                render_expr_at(r, prec, true, local_prefix, sep)
            )
        }
        FExprKind::Cmp(op, l, r) => format!(
            "{}{sep}{}{sep}{}",
            render_expr_at(l, prec, false, local_prefix, sep),
            op.sym(),
            render_expr_at(r, prec, true, local_prefix, sep)
        ),
        FExprKind::Logic(op, l, r) => {
            let s = match op {
                LogOp::And => "&&",
                LogOp::Or => "||",
            };
            format!(
                "{}{sep}{}{sep}{}",
                render_expr_at(l, prec, false, local_prefix, sep),
                s,
                render_expr_at(r, prec, true, local_prefix, sep)
            )
        }
    };

    if !matches!(e.kind(), FExprKind::Paren(_))
        && (prec < parent_prec || (right_child && prec == parent_prec))
    {
        format!("({body})")
    } else {
        body
    }
}

fn expr_prec(e: &FExpr) -> u8 {
    match e.kind() {
        FExprKind::Logic(LogOp::Or, ..) => 1,
        FExprKind::Logic(LogOp::And, ..) => 2,
        FExprKind::Bin(BinOp::BOr, ..) => 3,
        FExprKind::Bin(BinOp::BXor, ..) => 4,
        FExprKind::Bin(BinOp::BAnd, ..) => 5,
        FExprKind::Cmp(CmpOp::Eq | CmpOp::Ne, ..) => 6,
        FExprKind::Cmp(..) => 7,
        FExprKind::Bin(BinOp::Shl | BinOp::Shr | BinOp::Ushr, ..) => 8,
        FExprKind::Bin(BinOp::Add | BinOp::Sub, ..) => 9,
        FExprKind::Bin(BinOp::Mul | BinOp::Div | BinOp::Rem, ..) => 10,
        FExprKind::Neg(_) | FExprKind::BitNot(_) | FExprKind::Not(_) | FExprKind::Cast(..) => 11,
        FExprKind::Lit(_) | FExprKind::Local(..) | FExprKind::Paren(_) => 12,
    }
}

fn render_val(v: &Val) -> String {
    match v {
        Val::I(x) => int_str(*x),
        Val::L(x) => {
            if *x < 0 {
                format!("-{}L", x.unsigned_abs())
            } else {
                format!("{x}L")
            }
        }
        Val::F(bits) => float_str(*bits),
        Val::D(bits) => double_str(*bits),
        Val::Bool(b) => b.to_string(),
        Val::C(c) => char_str(*c),
        Val::SpelledI { token, .. }
        | Val::SpelledL { token, .. }
        | Val::SpelledF { token, .. }
        | Val::SpelledD { token, .. }
        | Val::SpelledBool { token, .. }
        | Val::SpelledC { token, .. } => token.clone(),
    }
}

fn int_str(x: i32) -> String {
    if x < 0 {
        format!("-{}", x.unsigned_abs())
    } else {
        x.to_string()
    }
}

fn float_str(bits: u32) -> String {
    let f = f32::from_bits(bits);
    if f.is_nan() {
        "(0.0f / 0.0f)".to_string()
    } else if f.is_infinite() {
        if f > 0.0 {
            "(1.0f / 0.0f)".to_string()
        } else {
            "(-1.0f / 0.0f)".to_string()
        }
    } else {
        let mut s = format!("{f}");
        if !s.contains(['.', 'e', 'E']) {
            s.push_str(".0");
        }
        s.push('f');
        s
    }
}

fn double_str(bits: u64) -> String {
    let f = f64::from_bits(bits);
    if f.is_nan() {
        "(0.0 / 0.0)".to_string()
    } else if f.is_infinite() {
        if f > 0.0 {
            "(1.0 / 0.0)".to_string()
        } else {
            "(-1.0 / 0.0)".to_string()
        }
    } else {
        let mut s = format!("{f}");
        if !s.contains(['.', 'e', 'E']) {
            s.push_str(".0");
        }
        s
    }
}

fn char_str(c: u16) -> String {
    match c {
        0x0a => "'\\n'".to_string(),
        0x0d => "'\\r'".to_string(),
        0x09 => "'\\t'".to_string(),
        0x08 => "'\\b'".to_string(),
        0x0c => "'\\f'".to_string(),
        0x00 => "'\\0'".to_string(),
        0x27 => "'\\''".to_string(),
        0x5c => "'\\\\'".to_string(),
        0x20..=0x7e => format!("'{}'", (c as u8) as char),
        _ => format!("'\\u{c:04x}'"),
    }
}

#[cfg(test)]
mod tests {
    use super::render;
    use crate::generate::{self, Gen, Rng};
    use crate::model::{
        BracePlacement, CaseKind, FExpr, FStmt, Ident, IfArm, IfStmt, Indentation, JavaIdent,
        LineEnding, MultilineAssignment, PrintArg, Prog, SourceLayout, SpecialLayout,
        StatementLeadingTrivia, StatementsPerLine, StringPrintArg, TokenSeparator, Ty, Val,
    };

    fn program(class: &str, body: Vec<FStmt>) -> Prog {
        Prog::new(
            Ident::from_class_token(class),
            CaseKind::Random,
            Vec::new(),
            body,
        )
    }

    #[test]
    fn renders_spelled_primitive_tokens_exactly() {
        let prog = program(
            "Spelled",
            vec![
                FStmt::Println(PrintArg::Expr(FExpr::Lit(Val::SpelledI {
                    token: "0x7f_ff".to_string(),
                    value: 32767,
                }))),
                FStmt::Println(PrintArg::Expr(FExpr::Lit(Val::SpelledL {
                    token: "0777l".to_string(),
                    value: 511,
                }))),
                FStmt::Println(PrintArg::Expr(FExpr::Lit(Val::SpelledF {
                    token: ".5F".to_string(),
                    bits: 0.5f32.to_bits(),
                }))),
                FStmt::Println(PrintArg::Expr(FExpr::Lit(Val::SpelledD {
                    token: "1e+2D".to_string(),
                    bits: 100.0f64.to_bits(),
                }))),
                FStmt::Println(PrintArg::Expr(FExpr::Lit(Val::SpelledBool {
                    token: "true".to_string(),
                    value: true,
                }))),
                FStmt::Println(PrintArg::Expr(FExpr::Lit(Val::SpelledC {
                    token: "'\\141'".to_string(),
                    value: u16::from(b'a'),
                }))),
            ],
        );

        let source = render(&prog);
        for token in ["0x7f_ff", "0777l", ".5F", "1e+2D", "true", "'\\141'"] {
            assert!(source.contains(&format!("println({token});")));
        }
    }

    #[test]
    fn renders_audited_escaped_string_with_nested_parentheses() {
        let string = StringPrintArg::spelled("\"a\\n\\\"\\\\b\"", "a\n\"\\b", 3);
        assert_eq!(string.literal.decoded(), "a\n\"\\b");
        let prog = program("Strings", vec![FStmt::Println(PrintArg::Str(string))]);

        assert!(render(&prog).contains("System.out.println((((\"a\\n\\\"\\\\b\"))));"));
    }

    #[test]
    fn renders_program_identifier_metadata() {
        let mut prog = program(
            "Named",
            vec![
                FStmt::Decl {
                    ty: Ty::Int,
                    local: 0,
                    init: Some(FExpr::Lit(Val::I(1))),
                },
                FStmt::Println(PrintArg::Expr(FExpr::Local(0, Ty::Int))),
            ],
        );
        prog.parameter_name = JavaIdent::new("argv$");
        prog.local_prefix = JavaIdent::new("_local");

        let source = render(&prog);
        assert!(source.contains("main(String[] argv$)"));
        assert!(source.contains("int _local0 = 1;"));
        assert!(source.contains("println(_local0);"));
    }

    #[test]
    fn renders_unbraced_arms_empty_blocks_and_else_if() {
        let nested = FStmt::If(IfStmt::new(
            FExpr::Lit(Val::Bool(false)),
            IfArm::block(Vec::new()),
            Some(IfArm::unbraced(FStmt::Println(PrintArg::string("nested")))),
        ));
        let outer = FStmt::If(IfStmt::new(
            FExpr::Lit(Val::Bool(true)),
            IfArm::unbraced(FStmt::Println(PrintArg::string("then"))),
            Some(IfArm::unbraced(nested)),
        ));
        let prog = program("Arms", vec![outer]);

        assert_eq!(
            render(&prog),
            concat!(
                "public class Arms {\n",
                "    public static void main(String[] args) {\n",
                "        if (true)\n",
                "            System.out.println(\"then\");\n",
                "        else if (false) {\n",
                "        } else\n",
                "            System.out.println(\"nested\");\n",
                "    }\n",
                "}\n",
            )
        );
    }

    #[test]
    fn renders_a_closed_noncanonical_layout_deterministically() {
        let mut prog = program(
            "Layout",
            vec![
                FStmt::Decl {
                    ty: Ty::Int,
                    local: 0,
                    init: Some(FExpr::Lit(Val::SpelledI {
                        token: "0x2a".to_string(),
                        value: 42,
                    })),
                },
                FStmt::Println(PrintArg::Expr(FExpr::Local(0, Ty::Int))),
                FStmt::Println(PrintArg::Expr(FExpr::Local(0, Ty::Int))),
            ],
        );
        prog.parameter_name = JavaIdent::new("argv");
        prog.local_prefix = JavaIdent::new("item");
        prog.layout = SourceLayout {
            line_ending: LineEnding::CrLf,
            indentation: Indentation::Tabs,
            brace_placement: BracePlacement::NextLine,
            statement_leading_trivia: StatementLeadingTrivia::BlockComment,
            token_separator: TokenSeparator::BlockComment,
            multiline_assignment: MultilineAssignment::ValueOnNextLine,
            statements_per_line: StatementsPerLine::Two,
            special: SpecialLayout::Ordinary,
        };

        assert_eq!(
            render(&prog),
            concat!(
                "public/**/class/**/Layout\r\n",
                "{\r\n",
                "\tpublic/**/static/**/void/**/main(String[]/**/argv)\r\n",
                "\t{\r\n",
                "\t\t/*stmt*/int/**/item0/**/=\r\n",
                "\t\t\t0x2a;\r\n",
                "\t\t/*stmt*/System.out.println(item0); /*stmt*/System.out.println(item0);\r\n",
                "\t}\r\n",
                "}\r\n",
            )
        );
    }

    #[test]
    fn division_cannot_merge_with_a_slash_starting_comment_separator() {
        let mut prog = program(
            "DivisionComment",
            vec![FStmt::Println(PrintArg::Expr(FExpr::Bin(
                crate::model::BinOp::Div,
                Box::new(FExpr::Lit(Val::I(8))),
                Box::new(FExpr::Lit(Val::I(2))),
            )))],
        );
        prog.layout.token_separator = TokenSeparator::BlockComment;
        let source = render(&prog);
        assert!(source.contains("println(8 / 2);"));
        assert!(!source.contains("8//"));
    }

    #[test]
    fn mixed_line_terminator_rendering_is_exact() {
        let prog = generate::scheduled(3).unwrap();
        assert_eq!(
            render(&prog),
            concat!(
                "// Scheduled: LF, bare CR, and CRLF each count once.\n",
                "public class Fuzz0000003 {\r",
                "    public static void main(String[] args) {\r\n",
                "        int v0 = 1;\r",
                "        // A bare CR must end this comment.\r",
                "        int v1 = 2;\n",
                "        // CRLF must end this comment once.\r\n",
                "        int v2 = 3;\r\n",
                "        System.out.println(v0 + v1 + v2);\n",
                "    }\r\n",
                "}\n",
            )
        );
    }

    #[test]
    fn expected_unsupported_sources_are_exact_and_source_faithful() {
        assert_eq!(
            render(&generate::scheduled(7).unwrap()),
            concat!(
                "public class Fuzz0000007 {\n",
                "    public static void main(String[] args) {\n",
                "        while (true) {}\n",
                "    }\n",
                "}\n",
            )
        );
        assert_eq!(
            render(&generate::scheduled(8).unwrap()),
            concat!(
                "public class Fuzz0000008 {\n",
                "    public static void main(String[] args) {\n",
                "        if (true) {\n",
                "            int v0 = 1;\n",
                "        }\n",
                "    }\n",
                "}\n",
            )
        );
        assert_eq!(
            render(&generate::scheduled(9).unwrap()),
            concat!(
                "public class Fuzz0000009 {\n",
                "    public static void main(String[] args) {\n",
                "        int v0 = 1;\n",
                "        int v1 = 2;\n",
                "        System.out.println(v0 < v1);\n",
                "    }\n",
                "}\n",
            )
        );
    }

    #[test]
    fn typed_model_preserves_scheduled_and_fixed_random_source_corpus() {
        let expected = [
            (
                "Fuzz0000000",
                68_037,
                "e00737a9e7259805055d5b4432280e01e974c872630f9255ad31d62a4634f66e",
            ),
            (
                "Fuzz0000001",
                68_224,
                "11ac84d057fad71ca6c025c9b0d02241cff85499c3275dafb840772345ab42f0",
            ),
            (
                "Fuzz0000002",
                68_076,
                "c18ab454a69b7b2deb9dfff062c9e5852b3926a51413ee0a11b56dcae62ac1ca",
            ),
            (
                "Fuzz0000003",
                327,
                "69730be24d82067e8754381020f2f77c954746c273a5193bb3cbcad9b71b7217",
            ),
            (
                "Fuzz0000004",
                136,
                "68d7b770d08d5590cde9f359098ed6edb758dafa358bf2b47a54b9cc7e0b808d",
            ),
            (
                "Fuzz0000005",
                166,
                "f1b2a8511fd11755c7e2806ff5831fc17fb80afe9bf017962e780eceaebf2f2a",
            ),
            (
                "Fuzz0000006",
                107,
                "982a557610ad83eaffbddfd90bd83f82c661fe40c7176eeea6174450406224bb",
            ),
            (
                "Fuzz0000007",
                104,
                "e0db573ad78eb30bc055b220f367edbb21c1c8758af6603a19952b6ad92a4497",
            ),
            (
                "Fuzz0000008",
                134,
                "0c8340dc2ecf42e3763748256c36b6cedb8a6fbcb67be4397633b813093545c9",
            ),
            (
                "Fuzz0000009",
                157,
                "f7db69a105ed332e09d84bac23983e58f8946cd309d8d06a033cde8215d1baa0",
            ),
            (
                "Fuzz_0000010",
                417,
                "4b1c46240217f8c6bf7d06a89e6f00ab962e80cbcd7e7115905b982241e5e72c",
            ),
            (
                "$Fuzz_0000011",
                3_573,
                "587053c4d1b037ad4956062fdcf5b780f03ddff59b840f8673c1db15cbc9c1a8",
            ),
            (
                "_Fuzz0000012$",
                6_989,
                "62e9e2a470c43ef040759490fe6837e66dc3a9839599965a649ebf502d94069a",
            ),
            (
                "$Fuzz_0000013",
                5_535,
                "65d364736d40291a9b80d8f8e0042c7ce4df857148b27ce5b8da98c02a7847c2",
            ),
            (
                "Fuzz_0000014",
                299,
                "fe291aadfa9eddf8692a845e6744f36f1dae0c1d9b85c575c22e65d002386d17",
            ),
            (
                "_Fuzz0000015$",
                10_605,
                "8c8a15f07471ae72f68d50a0aa1a5164c20398320fa59723e95d3e9b416bbccd",
            ),
        ];
        let mut generator = Gen {
            rng: Rng::new(9741),
        };
        for (index, (name, length, digest)) in expected.into_iter().enumerate() {
            let prog = generator.gen_prog(index as u64);
            crate::validate::validate(&prog).unwrap();
            let source = render(&prog);
            assert_eq!(prog.name.class, name);
            assert_eq!(source.len(), length);
            assert_eq!(crate::signature::sha256_hex(source.as_bytes()), digest);
        }
    }
}
