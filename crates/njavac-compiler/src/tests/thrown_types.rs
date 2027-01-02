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
      above()LA; = ()LA<-TX;>;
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
    interface Near : - Cmp = <T:{O}>{O}LCmp<TT;>;
    interface Far : - Cmp = <T:{O}>{O}LCmp<TT;>;
    class E : java/io/IOException Near = Ljava/io/IOException;LNear<LE;>;
    class Own = <X:Ljava/lang/Exception;:LCmp<TX;>;>{O}
      m()V throws java/lang/Exception = ()V^TX;
    class Lack = <X:Ljava/lang/Exception;:LGone;>{O}
      m()V throws java/lang/Exception = ()V^TX;
    class Odder = <X:Ljava/lang/Exception;:LFar<TX;>;>{O}
      m()V throws java/lang/Exception = ()V^TX;
    class Low = <X:Ljava/lang/Exception;Y:TX;>{O}
      m()V throws java/lang/Exception = ()V^TX;
    class V
      lower()LLow; = ()LLow<+Ljava/io/IOException;-Ljava/io/FileNotFoundException;>;
      odd()LOdd; = ()LOdd<+Ljava/io/IOException;>;
      own()LOwn; = ()LOwn<+LE;>;
      odder()LOdder; = ()LOdder<+LE;>;
      lack()LLack; = ()LLack<+Ljava/io/IOException;>;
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
    let io_and_all = &format!("{io} {}", handler("Exception"));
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
        ("v.own().m()", io, None),
        ("v.own().m()", "", Some(UNREPORTED)),
        // Another type parameter with a lower bound has this one as its bound.
        ("v.lower().m()", io, None),
        ("v.any().m()", io, Some(UNREPORTED)),
        ("v.sup().m()", io, Some(UNREPORTED)),
        // The lower bound is the type variable of the value, which has one itself or none.
        ("v.sup().above().m()", io, Some(UNREPORTED)),
        ("v.any().above().m()", io_and_all, Some(NEVER_THROWN)),
        // An unchecked conversion of an argument keeps the class, which has no type arguments.
        ("v.run().take(raw)", "", None),
        ("v.io().take(raw)", io, None),
        // It erases a thrown type variable.
        ("v.any().take(raw)", io_and_all, None),
        ("v.any().take(v.run())", io_and_all, Some(NEVER_THROWN)),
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
    // It is open whether the argument needs an unchecked conversion, which erases the type.
    let open = "class X { void f(boolean c, V v, A[] raws) { \
                try { v.any().take((c ? raws : v.runs())[0]); } \
                catch (java.io.IOException e) { } catch (Exception e) { } } }";
    assert_eq!(refusal(&library, open).0, UnsupportedSemantic);
    let thrown = "an exception of an unknown type thrown by method `m` is unsupported";
    let rethrown = "an exception of an unknown type thrown by `throw` is unsupported";
    let caught = "a `catch` clause for `IOException` is unsupported here, because a thrown type is \
                  not known";
    for class in [
        "Missing", "Array", "Count", "Other", "Twice", "Odder", "Lack",
    ] {
        let value = match class {
            "Odder" => "v.odder()",
            "Lack" => "v.lack()",
            _ => "a",
        };
        let program = |code: &str| {
            let code = code.replace("CALL", &format!("{value}.m()"));
            format!("class X {{ void f({class} a, V v) {{ {code} }} }}")
        };
        compile(
            &library,
            &[&program("try { CALL; } catch (Exception e) { }")],
        )
        .unwrap();
        // No constructor declares what a static initializer throws.
        let in_static =
            format!("new Object() {{ static {{ {class} a = null; V v = null; CALL; }} }};");
        compile(&library, &[&program(&in_static)]).unwrap();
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

/// Beside a capture that makes `IOException` a subtype of `Late`, a call of two methods with these
/// exceptions could throw the first one.
#[test]
fn a_capture_outside_a_call_does_not_change_what_it_throws() {
    let (_root, library) = class_path(
        "class Late : java/lang/Exception
         interface P : - java/lang/AutoCloseable
           abstract close()V throws java/io/IOException
           abstract m({O})V throws java/io/IOException
         interface Q : - java/lang/AutoCloseable
           abstract close()V throws Late
           abstract m({O})V throws Late
         abstract class Both : - P Q
         class Above = <T:LLate;>{O}
         class V
           above()LAbove; = ()LAbove<-Ljava/io/IOException;>;
           both({O})LBoth;",
    );
    let method = |code: &str| format!("class X {{ void f(V v) {{ {code} }} }}");
    for code in [
        "for (Object o = v.above(); ; v.both(o).m(o)) { }",
        "for (Object o; ; v.both(null).m(null), v.above()) { }",
        "try (Both b = v.both(v.above())) { }",
    ] {
        check(&library, &method(code), None);
    }
    let (code, message) = refusal(&library, &method("v.both(null).m(v.above());"));
    assert_eq!(code, UnsupportedSemantic, "{message}");
}

#[test]
fn a_type_that_is_not_known_can_be_below_a_lower_bound() {
    // A value of the type `T` has no type, because one of its several bounds has a wildcard.
    // Through the lower bound `Own` of `U`, `T` is a subtype of `U`, so that a call can throw it.
    let (_root, library) = class_path(
        "interface Set = <E:{O}>{O}
         class Own : java/io/IOException Set = Ljava/io/IOException;LSet<LOwn;>;
         interface P = <X:Ljava/io/IOException;>{O}
           abstract m()V throws java/io/IOException = ()V^TX;
         interface Q = <X:LLate;>{O}
           abstract m()V throws Late = ()V^TX;
         class Late : java/lang/Exception
         abstract class Both : - P Q = <T:Ljava/io/IOException;:LSet<TT;>;:LMark<*>;U:LLate;>{O}LP<TT;>;LQ<TU;>;
         interface Mark = <E:{O}>{O}
         interface Any = <X:Ljava/lang/Exception;>{O}
           abstract m()V throws java/lang/Exception = ()V^TX;
         abstract class Wide : - Any Q = <T:Ljava/io/IOException;:LSet<TT;>;:LMark<*>;U:LLate;>{O}LAny<TT;>;LQ<TU;>;
         class V
           wide()LWide; = ()LWide<+LOwn;-LOwn;>;
           low()LBoth; = ()LBoth<+LOwn;-LOwn;>;
           free()LBoth; = ()LBoth<+LOwn;*>;",
    );
    let method = |code: &str| format!("class X {{ void f(V v) {code} }}");
    let unreported = "an exception of an unknown type";
    let undecided = "a thrown type is not known";
    for (code, expected) in [
        ("throws java.io.IOException { v.low().m(); }", unreported),
        ("throws Late { v.low().m(); }", unreported),
        // The declared class `Exception` is above `Late`, but `T` need not be a `Late`.
        ("throws Late { v.wide().m(); }", unreported),
        (
            "{ try { v.low().m(); } catch (java.io.IOException e) { } catch (Exception e) { } }",
            undecided,
        ),
    ] {
        let (code, message) = refusal(&library, &method(code));
        assert_eq!(code, UnsupportedSemantic, "{message}");
        assert!(message.contains(expected), "{message}");
    }
    check(&library, &method("throws Exception { v.low().m(); }"), None);
    // Without a lower bound, no class is a subtype of both.
    check(&library, &method("{ v.free().m(); }"), None);
}

#[test]
fn a_catch_clause_is_reachable_below_or_above_the_thrown_type() {
    let (_root, library) = class_path(
        "class Late : java/lang/Exception
         class File : java/io/IOException
         interface P = <X:Ljava/lang/Exception;>{O}
           abstract m()V throws java/lang/Exception = ()V^TX;
         interface Q
           abstract m()V throws java/io/IOException
         interface QLate
           abstract m()V throws Late
         interface Both : - Q QLate = <X:LLate;>{O}LQ;LQLate;
         class Get = <X:LLate;>{O}
           get()LLate; = ()TX;
         class Any = <X:Ljava/lang/Exception;>{O}
           get()Ljava/lang/Exception; = ()TX;
         interface Pair = <X:Ljava/lang/Exception;Y:LLate;>{O}
           abstract m()V throws java/lang/Exception = ()V^TX;
         class V
           pair()LPair; = ()LPair<-LLate;-Ljava/io/IOException;>;
           value()LAny; = ()LAny<-Ljava/io/IOException;>;
           each()LAny; = ()LAny<*>;
           lostBoth()LBoth; = ()LBoth<-LGone;>;
           io()LP; = ()LP<+Ljava/io/IOException;>;
           any()LP; = ()LP<*>;
           above()LP; = ()LP<-Ljava/io/IOException;>;
           lost()LP; = ()LP<-LGone;>;
           both()LBoth; = ()LBoth<-Ljava/io/IOException;>;
           file()LBoth; = ()LBoth<-LFile;>;
           late()LGet; = ()LGet<-Ljava/io/IOException;>;",
    );
    let io = "java.io.IOException";
    for (code, caught, expected) in [
        // The bound of a type variable is caught, but no subclass of the bound is below it.
        ("v.io().m();", io, None),
        (
            "v.io().m();",
            "File",
            Some("the `try` block never throws `File`"),
        ),
        ("v.any().m();", io, Some(NEVER_THROWN)),
        // A subclass of the lower bound is a subtype of the type variable.
        ("v.above().m();", io, None),
        ("v.above().m();", "File", None),
        (
            "v.above().m();",
            "Late",
            Some("the `try` block never throws `Late`"),
        ),
        ("throw v.late().get();", io, None),
        // Another type variable is between the class and the lower bound.
        ("v.pair().m();", io, None),
        // The lower bound of a value is within the declared bound.
        ("throw v.value().get();", io, None),
        (
            "throw v.value().get();",
            "Late",
            Some("the `try` block never throws `Late`"),
        ),
        ("throw v.each().get();", io, Some(NEVER_THROWN)),
        ("new Object() { { v.any().m(); } };", io, Some(NEVER_THROWN)),
        // The type variable is between two classes that are not related.
        ("v.both().m();", io, None),
    ] {
        let source = format!(
            "class X {{ void f(V v) {{ try {{ {code} }} catch ({caught} e) {{ }} catch (Exception e) {{ }} }} }}"
        );
        check(&library, &source, expected);
    }
    let throwing = |code: &str| format!("class X {{ void f(V v) {{ {code} }} }}");
    check(&library, &throwing("v.both().m();"), Some(UNREPORTED));
    // The path from the thrown class to the class of a clause is not used, so that this valid
    // clause is refused.
    let above = "try { v.both().m(); } catch (Late e) { } catch (Exception e) { }";
    let never_late = Some("the `try` block never throws `Late`");
    check(&library, &throwing(above), never_late);
    // No class of one clause is a subtype of that of the other one.
    check(&library, &throwing("v.file().m();"), None);
    // A handler for the bound handles the type variable.
    let handled = "try { throw v.late().get(); } catch (Late e) { }";
    check(&library, &throwing(handled), None);
    // The parameter throws the class of a clause that is below the thrown type again, and the
    // thrown type if that is below the class.
    let io_clause = "catch (java.io.IOException e)";
    for (inner, clauses, expected) in [
        (
            format!(
                "try {{ v.above().m(); }} {io_clause} {{ throw e; }} catch (Exception e) {{ }}"
            ),
            "",
            None,
        ),
        (
            "try { v.io().m(); } catch (Exception e) { throw e; }".into(),
            "",
            None,
        ),
        (
            "try { v.any().m(); } catch (Exception e) { throw e; }".into(),
            "catch (Exception e) { }",
            Some(NEVER_THROWN),
        ),
    ] {
        let code = format!("try {{ {inner} }} {io_clause} {{ }} {clauses}");
        check(&library, &throwing(&code), expected);
    }
    // It does not throw a type variable that is neither below nor above the class of the clause.
    let inner = "try { v.any().m(); throw new File(); } catch (java.io.IOException e) { throw e; } \
                 catch (Exception e) { }";
    let code = format!("try {{ {inner} }} catch (File e) {{ }}");
    check(&library, &throwing(&code), None);
    let lost = "try { v.lost().m(); } catch (java.io.IOException e) { } catch (Exception e) { }";
    let message = "a `catch` clause for `IOException` is unsupported here, because a thrown type is \
                   not known";
    assert_eq!(
        refusal(&library, &throwing(lost)),
        (UnsupportedSemantic, message.to_owned())
    );
    let message = "an exception of an unknown type thrown by method `m` is unsupported";
    assert_eq!(
        refusal(&library, &throwing("v.lostBoth().m();")),
        (UnsupportedSemantic, message.to_owned())
    );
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

#[test]
fn a_lower_bound_can_make_a_thrown_value_a_throwable() {
    let (_root, library) = class_path(
        "class Odd : java/lang/Throwable
         interface Num = <T:Ljava/lang/Exception;>{O}
         class Two = <A:Ljava/lang/Number;B:Ljava/lang/Throwable;>{O}
           get()Ljava/lang/Number; = ()TA;
         class Low = <T:Ljava/lang/Number;>{O}
           get()Ljava/lang/Number; = ()TT;
         class V
           num()LNum; = ()LNum<-Ljava/lang/Object;>;
           any()LNum; = ()LNum<*>;
           lost()LNum; = ()LNum<-LGone;>;
           two()LTwo; = ()LTwo<*-Ljava/lang/Number;>;
           low()LLow; = ()LLow<-Ljava/io/IOException;>;",
    );
    let throwing = |body: &str| format!("class X {{ void f(V v) {{ {body} }} }}");
    let no_throwable = Some("the thrown value is not a `Throwable`");
    for (value, expected) in [
        // `Num` and `Number` are below the lower bound, whose type variable is a `Throwable`.
        ("v.num()", None),
        ("v.two().get()", None),
        ("v.any()", no_throwable),
        // The lower bound is below the type of the value and not above it.
        ("v.low().get()", no_throwable),
    ] {
        let source = throwing(&format!(
            "try {{ throw {value}; }} catch (Throwable e) {{ }}"
        ));
        check(&library, &source, expected);
    }
    // The value counts as any `Throwable`, so each clause is reachable, and a handler for the bound
    // of the type variable is not enough.
    let narrow = "try { throw v.num(); } catch (Exception e) { }";
    check(&library, &throwing(narrow), Some("thrown by `throw`"));
    let both = "try { throw v.num(); } catch (Odd e) { } catch (Throwable e) { }";
    check(&library, &throwing(both), None);
    let rethrown = "try { try { throw v.num(); } catch (Throwable t) { throw t; } } \
                    catch (Exception e) { }";
    check(&library, &throwing(rethrown), Some("thrown by `throw`"));
    let cast = "try { throw (Exception) v.num(); } catch (Exception e) { }";
    check(&library, &throwing(cast), None);
    let lost = "try { throw v.lost(); } catch (Throwable e) { }";
    let (code, message) = refusal(&library, &throwing(lost));
    assert_eq!(code, UnsupportedSemantic);
    assert!(
        message.contains("in a conversion of `Num` to `Throwable`"),
        "{message}"
    );
}
