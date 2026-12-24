use crate::ast::StmtKind;
use crate::desugar::{
    BodyKind, ConstructorArguments, End, Initializer, LoweredMethod, Step, desugar,
};
use crate::sema::EnclosingInstance;
use crate::span::Span;
use crate::test_library::standard;

/// Shows lowered methods, with the text of `source` and its line for each position.
struct Printer<'s> {
    source: &'s str,
}

impl Printer<'_> {
    fn text(&self, span: Span) -> String {
        let line = 1 + self.source[..span.start].matches('\n').count();
        format!("`{}`:{line}", &self.source[span.start..span.end])
    }

    fn initializer(&self, initializer: &Initializer<'_>) -> String {
        match initializer {
            Initializer::Field {
                field,
                value,
                line,
                span,
            } => {
                assert_eq!(Some(*value), field.init);
                format!("{} @{line}", self.text(*span))
            }
            Initializer::Block(block) => format!("block @{}", block.close_line),
        }
    }

    fn step(&self, step: &Step<'_>) -> String {
        match step {
            Step::AssertionStatus { line, .. } => format!("assertion status @{line}"),
            Step::OuterInstance { line } => format!("outer instance @{line}"),
            Step::CapturedVariables { line } => format!("captured variables @{line}"),
            Step::ConstructorCall {
                call,
                qualifier,
                args,
                line,
                paren_line,
                span,
            } => {
                let parameters = call.invocation().parameter_types().len();
                let arguments = match args {
                    ConstructorArguments::Expressions(args) => {
                        assert_eq!(parameters, args.len());
                        ""
                    }
                    ConstructorArguments::Parameters => " with the parameters",
                };
                assert_eq!(
                    call.enclosing() == Some(EnclosingInstance::Qualifier),
                    qualifier.is_some()
                );
                let text = self.text(*span);
                format!("call {text} @{line} ({paren_line:?}){arguments}")
            }
            Step::InstanceInitializers => "initializers".to_owned(),
            Step::StaticInitializer(it) => self.initializer(it),
            Step::Statements(stmts) => {
                let is_call = |kind: &StmtKind| matches!(kind, StmtKind::ConstructorCall { .. });
                assert!(!stmts.iter().any(|it| is_call(&it.kind)));
                format!("{} statements", stmts.len())
            }
            Step::Access { accessor, line } => {
                format!("access {} @{line}", accessor.method.descriptor())
            }
            Step::Forward { bridge, line } => {
                format!("forward {} @{line}", bridge.target.descriptor())
            }
        }
    }

    fn method(&self, method: &LoweredMethod<'_>) -> String {
        let LoweredMethod {
            access,
            name,
            descriptor,
            exceptions,
            parameter_flags,
            body,
        } = method;
        assert!(exceptions.is_empty());
        let mut head = format!("{access:#x} {name}{descriptor}");
        if !parameter_flags.is_empty() {
            head.push_str(&format!(" {parameter_flags:x?}"));
        }
        let Some(body) = body else {
            return head;
        };
        assert_eq!(body.kind == BodyKind::Constructor, *name == "<init>");
        assert_eq!(body.kind == BodyKind::Static, access & 0x0008 != 0);
        let steps: Vec<_> = body.steps.iter().map(|it| self.step(it)).collect();
        let end = match body.end {
            End::Return(line) => format!("return {line:?}"),
            End::ReturnAfterInitializers => "return after initializers".to_owned(),
            End::Unreachable => "unreachable".to_owned(),
        };
        let steps = steps.join(", ");
        format!("{head} at {}: {steps}; {end}", self.text(body.span))
    }
}

/// Check the instance initializers and the methods of the first class of `source`.
fn assert_lowered(source: &str, initializers: &[&str], methods: &[&str]) {
    assert_class_lowered(source, 0, initializers, methods);
}

/// Check the instance initializers and the methods of the class at `position` of `source`.
pub(super) fn assert_class_lowered(
    source: &str,
    position: usize,
    initializers: &[&str],
    methods: &[&str],
) {
    let tokens = crate::lexer::lex(source).unwrap();
    let program = crate::parser::parse(vec![tokens]).unwrap();
    let analysis = crate::sema::analyze(&program, &["C.java"], standard()).unwrap();
    let classes = desugar(&program, &analysis);
    let class = &classes[position];
    let printer = Printer { source };
    let found = class.instance_initializers.iter();
    let found: Vec<_> = found.map(|it| printer.initializer(it)).collect();
    assert_eq!(found, initializers, "{source}");
    let found: Vec<_> = class.methods.iter().map(|it| printer.method(it)).collect();
    assert_eq!(found, methods, "{source}");
}

#[test]
fn a_class_without_a_constructor_gets_one() {
    assert_lowered(
        "\nclass C { }",
        &[],
        &["0x0 <init>()V at `C`:2: call `C`:2 @2 (None), initializers, 0 statements; return None"],
    );
}

#[test]
fn initializers_follow_only_the_call_of_the_superclass_constructor() {
    assert_lowered(
        "class C {
 int
 a = 1, b, c = 2;
 C(int x)
 { this
  (); x = 1;
 }
 void f() {}
 { a = 3;
 }
 C()
 {
 }
 final int d = 4;
 C(long x) { super(); }
}",
        &[
            "`a = 1`:3 @2",
            "`c = 2`:3 @2",
            "block @10",
            "`d = 4`:14 @14",
        ],
        &[
            "0x0 <init>(I)V at `C`:4: call `this\n  ();`:5 @5 (Some(6)), 1 statements; return Some(7)",
            "0x0 f()V at `f`:8: 0 statements; return Some(8)",
            "0x0 <init>()V at `C`:11: call `C`:11 @12 (None), initializers, 0 statements; return Some(13)",
            "0x0 <init>(J)V at `C`:15: call `super();`:15 @15 (Some(15)), initializers, 0 statements; \
             return Some(15)",
        ],
    );
}

#[test]
fn static_initializers_keep_their_order_without_constants() {
    assert_lowered(
        "interface C {
 int A = 1;
 int
 B = A + C.f(),
 D = 2;
 static int f() { return 1; }
}",
        &[],
        &[
            "0x9 f()I at `f`:6: 1 statements; unreachable",
            "0x8 <clinit>()V at `C`:1: `B = A + C.f()`:4 @4; return after initializers",
        ],
    );
    assert_lowered(
        "abstract class C { static int a = 1;
 static { a = 2; }
 static int b, c = 3;
 static {
 } abstract int f(); static void g() { return; } }",
        &[],
        &[
            "0x0 <init>()V at `C`:1: call `C`:1 @1 (None), initializers, 0 statements; return None",
            "0x400 f()I",
            "0x8 g()V at `g`:5: 1 statements; return Some(5)",
            "0x8 <clinit>()V at `C`:1: `a = 1`:1 @1, block @2, `c = 3`:3 @3, block @5; \
             return after initializers",
        ],
    );
    assert_lowered(
        "class C { static final int A = 1; static final String S = \"s\"; static int b; }",
        &[],
        &["0x0 <init>()V at `C`:1: call `C`:1 @1 (None), initializers, 0 statements; return None"],
    );
}

#[test]
fn a_bridge_has_only_the_access_of_its_target() {
    assert_lowered(
        "abstract class C extends D {
 public final String f() { return null; } protected abstract String g(); }
class D { Object f() { return null; } Object g() { return null; } }",
        &[],
        &[
            "0x0 <init>()V at `C`:1: call `C`:1 @1 (None), initializers, 0 statements; return None",
            "0x11 f()Ljava/lang/String; at `f`:2: 1 statements; unreachable",
            "0x404 g()Ljava/lang/String;",
            "0x1041 f()Ljava/lang/Object; at `C`:1: forward ()Ljava/lang/String; @1; unreachable",
            "0x1044 g()Ljava/lang/Object; at `C`:1: forward ()Ljava/lang/String; @1; unreachable",
        ],
    );
}

#[test]
fn constructors_of_an_inner_class_take_and_keep_the_enclosing_instance() {
    let source = "class C {
 class In {
  In(final int a, long b) { }
  In() { this(1, 2); }
 }
 private class Sub extends In {
  Sub(C c)
  { c.super(); }
 }
}";
    assert_class_lowered(
        source,
        1,
        &[],
        &[
            "0x0 <init>(LC;IJ)V [8010, 10, 0] at `In`:3: outer instance @3, call `In`:3 @3 (None), initializers, 0 statements; return Some(3)",
            "0x0 <init>(LC;)V [8010] at `In`:4: call `this(1, 2);`:4 @4 (Some(4)), 0 statements; return Some(4)",
        ],
    );
    assert_class_lowered(
        source,
        2,
        &[],
        &[
            "0x0 <init>(LC;LC;)V [1010, 0] at `Sub`:7: outer instance @8, call `c.super();`:8 @8 (Some(8)), initializers, 0 statements; return Some(8)",
        ],
    );
}
