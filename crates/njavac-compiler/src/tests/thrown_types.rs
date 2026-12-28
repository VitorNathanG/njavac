use super::class_path::compile;
use super::decode_full_class;
use super::library_members::refusal;
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::library::Library;
use crate::test_library::class_files::{Root, class_path};

const UNREPORTED: &str = "unreported checked exception thrown by method `m`";
const NEVER_THROWN: &str = "the `try` block never throws `IOException`";

/// `A` throws its type parameter, most other classes give it a class, and the methods of `V` return
/// values with type arguments.
const CLASSES: &str = "
    class A = <X:Ljava/lang/Exception;>{O}
      m()V throws java/lang/Exception = ()V^TX;
      two()V throws java/io/IOException,java/lang/Exception = ()V^Ljava/io/IOException;^TX;
      take(LA;)V throws java/lang/Exception = (LA<*>;)V^TX;
      hidden()V throws java/lang/Exception = <X:Ljava/lang/Exception;>()V^TX;
      cut(I)V throws java/lang/Exception = ()V^TX;
      left()V throws java/lang/Exception,java/lang/Error = ()V^TX;
    class B : A = LA<Ljava/lang/RuntimeException;>;
    class RawB : A
    class Io : A = LA<Ljava/io/IOException;>;
    class Pass : A = <Y:Ljava/lang/Exception;>LA<TY;>;
    class Through : Pass = LPass<Ljava/lang/RuntimeException;>;
    class Generic : A = <T:{O}>LA<Ljava/lang/RuntimeException;>;
    class Fixed : Generic = LGeneric<{S}>;
    class AboveB : B = <T:{O}>LB;
    class Other : A = LA<{S}>;
    class Array : A = LA<[Ljava/lang/RuntimeException;>;
    class Missing : A = LA<LGone;>;
    class Count : A = LA<Ljava/lang/RuntimeException;{S}>;
    class Lost : Gone = <X:Ljava/lang/Exception;>LGone;
      <init>(I)V throws java/lang/Exception = (I)V^TX;
    interface H
      abstract hidden()V = <X:Ljava/lang/Exception;>()V
    interface I
      abstract m()V
    interface J = <X:Ljava/lang/Exception;>{O}
      abstract m()V throws java/lang/Exception = ()V^TX;
    interface K
      abstract m()V throws java/lang/Exception
    abstract class Both : - J K = {O}LJ<Ljava/lang/RuntimeException;>;LK;
    interface Twice : - J J2 = {O}LJ<Ljava/lang/RuntimeException;>;LJ2;
    interface J2 : - J = {O}LJ<Ljava/io/IOException;>;
    class Made = <X:Ljava/lang/Exception;>{O}
      <init>(I)V throws java/lang/Exception = (I)V^TX;
    class Taker = <T:{O}X:Ljava/lang/Exception;>{O}
      m({O})V throws java/lang/Exception = (TT;)V^TX;
    class Text : Taker = LTaker<{S}Ljava/lang/RuntimeException;>;
    class Closed : - java/lang/AutoCloseable = <X:Ljava/lang/Exception;>{O}Ljava/lang/AutoCloseable;
      close()V throws java/lang/Exception = ()V^TX;
    class Quiet : Closed = LClosed<Ljava/lang/RuntimeException;>;
    class Odd = <X:Ljava/lang/Exception;:LI;>{O}
      m()V throws java/lang/Exception = ()V^TX;
    interface Cmp = <T:{O}>{O}
    class E : java/io/IOException Cmp = Ljava/io/IOException;LCmp<LE;>;
    class Odder = <X:Ljava/lang/Exception;:LCmp<TX;>;>{O}
      m()V throws java/lang/Exception = ()V^TX;
    class Low = <X:Ljava/lang/Exception;Y:TX;>{O}
      m()V throws java/lang/Exception = ()V^TX;
    class V
      lower()LLow; = ()LLow<+Ljava/io/IOException;-Ljava/io/FileNotFoundException;>;
      odd()LOdd; = ()LOdd<+Ljava/io/IOException;>;
      odder()LOdder; = ()LOdder<+LE;>;
      runs()[LA; = ()[LA<Ljava/lang/RuntimeException;>;
      io()LA; = ()LA<Ljava/io/IOException;>;
      run()LA; = ()LA<Ljava/lang/RuntimeException;>;
      wild()LA; = ()LA<+Ljava/io/IOException;>;
      any()LA; = ()LA<*>;
      sup()LA; = ()LA<-Ljava/io/IOException;>;
      generic()LGeneric; = ()LGeneric<{S}>;
      passIo()LPass; = ()LPass<Ljava/io/IOException;>;
      passRun()LPass; = ()LPass<Ljava/lang/RuntimeException;>;
      made(LA;)LA; = (LA<*>;)LA<Ljava/lang/RuntimeException;>;
      low(LA;)LAboveB; = (LA<*>;)LAboveB<{S}>;";

fn check(library: &Library, source: &str, expected: Option<&str>) {
    match expected {
        None => {
            compile(library, &[source]).unwrap_or_else(|error| panic!("{source}: {error:?}"));
        }
        Some(expected) => {
            let (code, message) = refusal(library, source);
            assert_eq!(code, SemanticError, "{source}");
            assert!(message.contains(expected), "{source}: {message}");
        }
    }
}

fn library() -> (Root, Library) {
    class_path(CLASSES)
}

#[test]
fn a_call_throws_the_class_that_the_type_argument_gives() {
    let (_root, library) = library();
    for (class, call, expected) in [
        ("A", "a.m()", Some(UNREPORTED)),
        ("B", "a.m()", None),
        ("RawB", "a.m()", Some(UNREPORTED)),
        ("Io", "a.m()", Some(UNREPORTED)),
        ("Through", "a.m()", None),
        ("Fixed", "a.m()", None),
        // The raw type of a class has erased members of its generic supertypes only.
        ("Generic", "a.m()", Some(UNREPORTED)),
        ("AboveB", "a.m()", None),
        // One of two inherited methods permits less than the other.
        ("Both", "a.m()", None),
        // The signature leaves a parameter out.
        ("B", "a.cut(1)", None),
        ("B", "a.two()", Some("thrown by method `two`")),
        ("B", "a.left()", Some("thrown by method `left`")),
        ("Quiet", "a.close()", None),
        ("Closed", "a.close()", Some("thrown by method `close`")),
    ] {
        let source = format!("class X {{ void f({class} a) {{ {call}; }} }}");
        check(&library, &source, expected);
    }
}

#[test]
fn thrown_types_reach_each_kind_of_call_and_catch_clauses() {
    let (_root, library) = library();
    let handled = |class: &str, exception: &str| {
        format!(
            "class X {{ void f({class} a) {{ try {{ a.m(); }} catch ({exception} e) {{ }} }} }}"
        )
    };
    for (source, expected) in [
        (handled("Io", "java.io.IOException"), None),
        (handled("B", "java.io.IOException"), Some(NEVER_THROWN)),
        (handled("A", "java.io.IOException"), Some(UNREPORTED)),
        // A constructor does not need the superclass, whose class file is missing.
        (
            "class X { void f() { try { new Lost(1); } catch (Exception e) { } } }".into(),
            None,
        ),
        ("class X extends B { void f() { super.m(); } }".into(), None),
        (
            "class X extends B { class In { void f() { m(); } } }".into(),
            None,
        ),
        (
            "class X extends Io { class In { void f() { m(); } } }".into(),
            Some(UNREPORTED),
        ),
        (
            "class X { void f() { new Made(1); } }".into(),
            Some("unreported checked exception"),
        ),
        ("class X { void f(Quiet q) { try (q) { } } }".into(), None),
        (
            "class X { void f(Closed q) { try (q) { } } }".into(),
            Some("unreported"),
        ),
    ] {
        check(&library, &source, expected);
    }
}

#[test]
fn a_value_throws_what_its_type_arguments_give() {
    let (_root, library) = library();
    let handler = |exception: &str| format!("catch ({exception} e) {{ }}");
    let io = &handler("java.io.IOException");
    let interrupted_and_io = &format!("{} {io}", handler("InterruptedException"));
    for (call, handlers, expected) in [
        ("v.run().m()", "", None),
        ("v.runs()[0].m()", "", None),
        ("(c ? v.run() : v.run()).m()", "", None),
        ("v.generic().m()", "", None),
        ("v.passRun().m()", "", None),
        ("v.io().m()", "", Some(UNREPORTED)),
        ("v.io().m()", io, None),
        ("v.passIo().m()", io, None),
        (
            "v.io().m()",
            interrupted_and_io,
            Some("the `try` block never throws `InterruptedException`"),
        ),
        ("v.run().m()", io, Some(NEVER_THROWN)),
        // The bounds of a wildcard tell the class.
        ("v.wild().m()", io, None),
        ("v.wild().m()", "", Some(UNREPORTED)),
        ("v.odd().m()", io, None),
        // Another type parameter with a lower bound has this one as its bound.
        ("v.lower().m()", io, None),
        ("v.any().m()", io, Some(UNREPORTED)),
        ("v.sup().m()", io, Some(UNREPORTED)),
        // An unchecked conversion of an argument keeps the class, which has no type arguments.
        ("v.run().take(raw)", "", None),
        ("v.io().take(raw)", io, None),
        // It erases the type of a call, so that the value is raw.
        ("v.made(raw).m()", "", Some(UNREPORTED)),
        ("v.made(v.run()).m()", "", None),
        // `B` has the type argument also below a raw type.
        ("v.low(raw).m()", "", None),
    ] {
        let code = if handlers.is_empty() {
            format!("{call};")
        } else {
            format!("try {{ {call}; }} {handlers}")
        };
        let source = format!("class X {{ void f(boolean c, V v, A raw) {{ {code} }} }}");
        check(&library, &source, expected);
    }
}

#[test]
fn an_exception_that_is_not_known_is_no_language_error() {
    let (_root, library) = library();
    let thrown = "an exception of an unknown type thrown by method `m` is unsupported";
    let rethrown = "an exception of an unknown type thrown by `throw` is unsupported";
    let caught = "a `catch` clause for `IOException` is unsupported here, because a thrown type is \
                  not known";
    for class in ["Missing", "Array", "Count", "Other", "Twice", "Odder"] {
        let value = if class == "Odder" { "v.odder()" } else { "a" };
        let program = |code: &str| {
            let code = code.replace("CALL", &format!("{value}.m()"));
            format!("class X {{ void f({class} a, V v) {{ {code} }} }}")
        };
        compile(
            &library,
            &[&program("try { CALL; } catch (Exception e) { }")],
        )
        .unwrap();
        for (code, message) in [
            ("CALL;", thrown),
            // The exception can be another one than that of the clause.
            ("try { CALL; } catch (java.io.IOException e) { }", thrown),
            (
                "try { CALL; } catch (java.io.IOException e) { } catch (Exception e) { }",
                caught,
            ),
            // The exception stays unknown.
            ("try { CALL; } catch (Exception e) { throw e; }", rethrown),
            // The constructor of the class declares it.
            (
                "try { new Object() { { CALL; } }; } catch (Exception e) { }",
                thrown,
            ),
        ] {
            let source = program(code);
            let found = refusal(&library, &source);
            assert_eq!(found, (UnsupportedSemantic, message.to_owned()), "{source}");
        }
        // Another exception makes the clause reachable.
        let both = "try { CALL; if (v == null) throw new java.io.IOException(); } \
                    catch (java.io.IOException e) { } catch (Exception e) { }";
        compile(&library, &[&program(both)]).unwrap();
    }
    compile(&library, &["class X extends Missing implements K { }"]).unwrap();
    let source = "class X extends Missing implements I { }";
    let message = "implementing `m` of `I` with a thrown type that is not known is unsupported";
    assert_eq!(
        refusal(&library, source),
        (UnsupportedSemantic, message.to_owned())
    );
}

/// `P`, `P2` and `PIo` throw their type parameters, and the interfaces that extend several others
/// inherit several methods `m()`. The methods of `V` return values with type arguments.
const SEVERAL: &str = "
    interface P = <X:Ljava/lang/Exception;>{O}
      abstract m()V throws java/lang/Exception = ()V^TX;
    interface P2 = <X:Ljava/lang/Exception;>{O}
      abstract m()V throws java/lang/Exception = ()V^TX;
    interface Q
      abstract m()V throws java/io/IOException
    class File : java/io/IOException
    interface R : - P Q = <X:Ljava/lang/Exception;>{O}LP<TX;>;LQ;
    interface Sub : - P Q = <X:Ljava/io/IOException;>{O}LP<TX;>;LQ;
    interface Same : - P P2 = <X:Ljava/lang/Exception;>{O}LP<TX;>;LP2<TX;>;
    interface Two : - P P2 = <X:Ljava/lang/Exception;Y:Ljava/lang/Exception;>{O}LP<TX;>;LP2<TY;>;
    interface Below : - P P2 = <X:Ljava/lang/Exception;Y:TX;>{O}LP<TX;>;LP2<TY;>;
    interface Three : - P P2 Q = <X:Ljava/lang/Exception;>{O}LP<TX;>;LP2<TX;>;LQ;
    interface PIo = <X:Ljava/io/IOException;>{O}
      abstract m()V throws java/io/IOException = ()V^TX;
    interface Beside : - PIo P2 = <X:Ljava/io/IOException;Y:Ljava/io/IOException;>{O}LPIo<TX;>;LP2<TY;>;
    interface Both3 : - P P2 Q = <X:Ljava/lang/Exception;Y:Ljava/lang/Exception;>{O}LP<TX;>;LP2<TY;>;LQ;
    interface All
      abstract m()V throws java/lang/Exception
    interface Narrow : - PIo All = <X:Ljava/io/IOException;>{O}LPIo<TX;>;LAll;
    class V
      any()LR; = ()LR<*>;
      io()LR; = ()LR<+Ljava/io/IOException;>;
      sup()LR; = ()LR<-Ljava/io/IOException;>;
      file()LR; = ()LR<-LFile;>;
      lost()LR; = ()LR<-LGone;>;
      all()LR; = ()LR<Ljava/lang/Exception;>;
      sub()LSub; = ()LSub<*>;
      same()LSame; = ()LSame<*>;
      two()LTwo; = ()LTwo<**>;
      below()LBelow; = ()LBelow<**>;
      three()LThree; = ()LThree<*>;
      threeIo()LThree; = ()LThree<+Ljava/io/IOException;>;
      goneIo()LPIo; = ()LPIo<LGone;>;
      goneNarrow()LNarrow; = ()LNarrow<LGone;>;
      gone()LR; = ()LR<LGone;>;
      goneTwo()LBoth3; = ()LBoth3<LGone;Ljava/lang/Exception;>;
      goneBeside()LBeside; = ()LBeside<LGone;*>;";

#[test]
fn several_inherited_methods_throw_what_each_clause_has_a_supertype_of() {
    let (_root, library) = class_path(SEVERAL);
    for (value, throws_io, throws_other) in [
        // No type of one clause is a subtype of one of the other clause.
        ("v.any()", false, false),
        ("v.two()", false, false),
        ("v.three()", false, false),
        // The bound or the type argument is a subtype of the class, or the class one of it.
        ("v.threeIo()", true, false),
        ("v.io()", true, false),
        ("v.sub()", true, false),
        ("v.all()", true, false),
        // Both clauses have one type variable, or one that has the other one as its bound.
        ("v.same()", true, true),
        ("v.below()", true, true),
        // A subclass of the lower bound is a subtype of the type variable.
        ("v.sup()", true, false),
        ("v.file()", false, false),
    ] {
        let program = |code: &str| format!("class X {{ void f(V v) {{ {code} }} }}");
        let call = format!("{value}.m();");
        let handled = |exception| format!("try {{ {call} }} catch ({exception} e) {{ }}");
        let is_thrown = throws_io || throws_other;
        let unreported = Some(UNREPORTED);
        check(&library, &program(&call), unreported.filter(|_| is_thrown));
        let expected = match (throws_io, throws_other) {
            (false, _) => Some(NEVER_THROWN),
            (true, false) => None,
            (true, true) => unreported,
        };
        check(
            &library,
            &program(&handled("java.io.IOException")),
            expected,
        );
    }
}

#[test]
fn an_exception_that_is_not_known_has_a_bound() {
    let (_root, library) = class_path(SEVERAL);
    let program = |call: &str, clause: &str| {
        format!("class X {{ void f(V v) {clause} {{ v.{call}().m(); }} }}")
    };
    let handled = |call: &str| {
        format!(
            "class X {{ void f(V v) {{ try {{ v.{call}().m(); }} catch (java.io.IOException e) {{ }} }} }}"
        )
    };
    for call in [
        "lost",
        "gone",
        "goneTwo",
        "goneBeside",
        "goneIo",
        "goneNarrow",
    ] {
        let refused = refusal(&library, &program(call, ""));
        assert_eq!(refused.0, UnsupportedSemantic, "{call}");
        // One clause permits no other checked exception than an `IOException`.
        check(&library, &program(call, "throws java.io.IOException"), None);
    }
    // The type parameter has the bound `IOException`, so that the call throws one.
    for call in ["goneIo", "goneNarrow"] {
        check(&library, &handled(call), None);
    }
    // The missing class need not fit the other clause, and then the call throws nothing.
    for call in ["lost", "gone", "goneTwo", "goneBeside"] {
        assert_eq!(
            refusal(&library, &handled(call)).0,
            UnsupportedSemantic,
            "{call}"
        );
    }
    // The inner clause can catch each exception of the call, so that the outer one is reached only
    // if the type is another one.
    let caught = "a `catch` clause for `IOException` is unsupported here, because a thrown type is \
                  not known";
    for inner in [
        "try { v.goneIo().m(); throw new File(); } catch (File e) { }",
        "try { v.goneIo().m(); throw new File(); } catch (File e) { } \
         catch (java.io.IOException e) { throw e; }",
    ] {
        let source = format!(
            "class X {{ void f(V v) {{ try {{ {inner} }} catch (java.io.IOException e) {{ }} }} }}"
        );
        assert_eq!(
            refusal(&library, &source),
            (UnsupportedSemantic, caught.to_owned()),
            "{source}"
        );
    }
}

#[test]
fn inherited_methods_have_the_thrown_types_of_the_class() {
    let (_root, library) = library();
    let inherited = "throws a checked exception that is not permitted by the method of `I`";
    for (source, expected) in [
        ("class X extends B implements I { }", None),
        ("class X extends Io implements I { }", Some(inherited)),
        // The type parameter of the method hides that of the class.
        (
            "class X extends B implements H { }",
            Some("throws a checked exception that is not permitted by the method of `H`"),
        ),
        // Only the erasure of the overridden clause counts.
        (
            "class X extends B { public void m() throws Exception { } }",
            None,
        ),
        (
            "class X extends B { public void m() throws Throwable { } }",
            Some("throws a checked exception that is not permitted by the method of `A`"),
        ),
    ] {
        check(&library, source, expected);
    }
}

#[test]
fn a_bridge_declares_the_exceptions_of_the_overridden_declaration() {
    let (_root, library) = library();
    let units = compile(
        &library,
        &["class X extends Text { public void m(String s) { } }"],
    );
    let class = decode_full_class(&units.unwrap()[0].classes[0].bytes);
    let methods = class.methods.iter().filter(|it| it.name == "m");
    let found: Vec<_> = methods
        .map(|it| (it.descriptor.as_str(), it.exceptions.clone()))
        .collect();
    assert_eq!(
        found,
        [
            ("(Ljava/lang/String;)V", None),
            (
                "(Ljava/lang/Object;)V",
                Some(vec!["java/lang/Exception".to_owned()])
            ),
        ]
    );
}
