use std::path::{Path, PathBuf};
use std::process::Command;

use njavac::SourceUnit;
use njavac_observe::{ClassSet, Termination};

use super::observer::{
    ClassLayout, SELF_TEST_TIMEOUT_MS, mutate_class_access_flags, mutate_first_line_start_pc,
    mutate_major_version, mutate_member, mutate_member_flags, require, utf8_index,
};
use super::{compile_reference, write_source};
use crate::Config;
use crate::correctness::{LazyObserver, read_classes};

const ENTRY: &str = "SetMain";
/// The entry is package-private, and merges two subclasses at a branch. It never
/// uses `SetUnused`, whose own `main` is not one that a program can start with.
const PROGRAM: &str = "class SetMain {
    public static void main(String[] args) {
        System.out.println(\"main\");
        SetBase b;
        if (args.length == 0) b = new SetLeft(); else b = new SetRight();
        System.out.println(b.g());
    }
    static int helper() { return 2; }
}
class SetBase { static { System.out.println(\"base\"); } int g() { return 1; } }
class SetLeft extends SetBase { static { System.out.println(\"left\"); } int g() { return SetMain.helper(); } }
class SetRight extends SetBase { int g() { return 3; } static void main(String[] args) { int x = 1000; if (x > 0) x = 1; } }
class SetUnused implements java.io.Serializable, Cloneable {
    static { System.out.println(\"unused\"); }
    int k;
    SetUnused(int x) {}
    SetUnused(long x) {}
    int h(int i) { return i; }
    static int main(String[] args) { return 0; }
}
interface SetShape { int SIDES = new int[4].length; Object copy(); }
interface SetSquare extends SetShape { String copy(); }
";
const UNUSED: &str = "SetUnused";
const INTERFACE: u16 = 0x0200;
const ABSTRACT: u16 = 0x0400;
/// Has a field and an initializer.
const SHAPE: &str = "SetShape";
/// Has a method and its bridge.
const SQUARE: &str = "SetSquare";

/// Check reference compilation, and the comparison and execution of programs of
/// several classes.
pub(super) fn verify_class_sets(cfg: &Config, java: &str, temp_root: &Path) -> Result<(), String> {
    let directory = temp_root.join("class-sets");
    create_directory(&directory)?;
    let mut observer = LazyObserver::new(java, cfg.observer.as_path());
    let program = compile_reference(&mut observer, &directory, ENTRY, PROGRAM)?;
    verify_program(&mut observer, &program)?;
    verify_refused_candidates(&mut observer, &directory, &program)?;
    verify_broken_references(&mut observer, &program)?;
    verify_packages(&mut observer, &directory)?;
    verify_errors_and_traces(&mut observer, &directory)?;
    verify_assertion_helpers(cfg, &mut observer, &directory)?;
    verify_nests(cfg, &mut observer, &directory)?;
    verify_anonymous_numbers(cfg, &mut observer, &directory)?;
    verify_exits(&mut observer, &directory)?;
    verify_reference_compilation(&mut observer, &directory, &program)?;
    drop(observer);
    verify_retry(cfg, java, &directory)?;
    verify_javac_command(cfg, &directory, &program)
}

fn verify_program(observer: &mut LazyObserver<'_>, program: &ClassSet) -> Result<(), String> {
    let pair = observer.observe_pair(ENTRY, program, program)?;
    require(
        pair.is_conclusive_match() && pair.reference.stdout.prefix == b"main\nbase\nleft\n2\n",
        || format!("program of several classes failed: {pair:?}"),
    )
}

fn verify_refused_candidates(
    observer: &mut LazyObserver<'_>,
    directory: &Path,
    program: &ClassSet,
) -> Result<(), String> {
    let mut variant = |from: &str, to: &str| {
        require(PROGRAM.matches(from).count() == 1, || {
            format!("{from:?} is not unique in the program")
        })?;
        compile_reference(observer, directory, ENTRY, &PROGRAM.replace(from, to))
    };
    let changed_member = variant("int h(int i)", "long h(int i)")?;
    let changed_flags = variant("class SetUnused", "final class SetUnused")?;
    let no_interface = variant("implements java.io.Serializable, Cloneable ", "")?;
    let added_interface = variant("Cloneable {", "Cloneable, java.util.RandomAccess {")?;
    let other_order = variant(
        "java.io.Serializable, Cloneable",
        "Cloneable, java.io.Serializable",
    )?;
    let two_defects = variant("class SetLeft", "final class SetLeft")?;
    let two_defects = with(&two_defects, UNUSED, class(&changed_flags, UNUSED)?);
    let other_superclass = compile_reference(
        observer,
        directory,
        "SetRight",
        "class SetRight { int g() { return 3; } }",
    )?;

    let unused = class(program, UNUSED)?;
    let int_constructor = utf8_index(unused, "(I)V")?;
    let second_constructor = mutate_member(unused, "<init>", "(J)V", |header| {
        header.descriptor = int_constructor;
    })?;
    let nameless_field = mutate_member(unused, "k", "I", |header| header.name = 0)?;
    let instance_clinit = mutate_member_flags(unused, "<clinit>", "()V", |flags| flags & !0x0008)?;
    let shape = class(program, SHAPE)?;
    let square = class(program, SQUARE)?;
    let shape_flags = |change: u16| mutate_class_access_flags(shape, |flags| flags ^ change);
    let method_flags = |descriptor, change: u16| {
        mutate_member_flags(square, "copy", descriptor, |flags| flags ^ change)
    };
    // With the flags of a bridge, so that only the name is wrong.
    let interface_constructor = mutate_member_flags(unused, "<init>", "(I)V", |_| 0x1041)?;
    let interface_constructor =
        mutate_class_access_flags(&interface_constructor, |_| INTERFACE | ABSTRACT)?;
    let interface_constructor = mutate_member_flags(&interface_constructor, "k", "I", |_| 0x0019)?;
    let right = class(program, "SetRight")?;
    // The first instruction of its `main`, `sipush`, takes three bytes.
    let line_inside_instruction =
        mutate_first_line_start_pc(right, &ClassLayout::parse(right)?, 1)?;

    for (candidate, expected) in [
        (without(program, UNUSED), "missing class SetUnused"),
        (
            with(program, "SetExtra", right),
            "unexpected class SetExtra",
        ),
        (
            with(&without(program, UNUSED), "SetExtra", right),
            "unexpected class SetExtra",
        ),
        (
            changed_member,
            "SetUnused: declaration mismatch: method h(I)I (expected flags=0x0000, got flags=none)",
        ),
        (
            changed_flags,
            "SetUnused: declaration mismatch: class extends java/lang/Object implements java/io/Serializable implements java/lang/Cloneable (expected flags=0x0020, got flags=0x0030)",
        ),
        (
            no_interface,
            "SetUnused: declaration mismatch: class extends java/lang/Object (expected flags=none, got flags=0x0020)",
        ),
        (
            added_interface,
            "SetUnused: declaration mismatch: class extends java/lang/Object implements java/io/Serializable implements java/lang/Cloneable (expected flags=0x0020, got flags=none)",
        ),
        (
            other_order,
            "SetUnused: declaration mismatch: class extends java/lang/Object implements java/io/Serializable implements java/lang/Cloneable (expected flags=0x0020, got flags=none)",
        ),
        (
            with(program, "SetRight", class(&other_superclass, "SetRight")?),
            "SetRight: declaration mismatch: class extends SetBase (expected flags=0x0020, got flags=none)",
        ),
        (
            two_defects,
            "SetLeft: declaration mismatch: class extends SetBase",
        ),
        (
            with(program, UNUSED, &second_constructor),
            "SetUnused: duplicate <init>(I)V constructor",
        ),
        (
            with(program, UNUSED, &nameless_field),
            "SetUnused: java.lang.classfile.constantpool.ConstantPoolException",
        ),
        (
            with(program, UNUSED, &instance_clinit),
            "SetUnused: invalid <clinit> method shape",
        ),
        (
            with(program, UNUSED, right),
            "SetUnused: declares class SetRight",
        ),
        (
            with(program, UNUSED, &mutate_major_version(unused, 68)?),
            "SetUnused: expected major version 69, got 68",
        ),
        (
            with(program, "SetRight", &line_inside_instruction),
            "SetRight: LineNumberTable start_pc 1",
        ),
        (
            with(program, SHAPE, &shape_flags(ABSTRACT)?),
            "SetShape: invalid interface flags 0x0200",
        ),
        (
            with(program, SHAPE, &shape_flags(0x0010)?),
            "SetShape: invalid interface flags 0x0610",
        ),
        (
            with(program, SHAPE, &shape_flags(0x0020)?),
            "SetShape: invalid interface flags 0x0620",
        ),
        (
            with(
                program,
                "SetRight",
                &mutate_class_access_flags(right, |_| INTERFACE | ABSTRACT)?,
            ),
            "SetRight: interface extends SetBase",
        ),
        (
            with(
                program,
                SHAPE,
                &mutate_member_flags(shape, "SIDES", "I", |flags| flags & !0x0010)?,
            ),
            "SetShape: invalid interface field SIDES (flags=0x0009)",
        ),
        (
            with(program, UNUSED, &interface_constructor),
            "SetUnused: invalid interface method <init>(I)V (flags=0x1041, hasCode=true)",
        ),
        (
            with(
                program,
                SQUARE,
                &method_flags("()Ljava/lang/String;", 0x0001)?,
            ),
            "SetSquare: invalid interface method copy()Ljava/lang/String; (flags=0x0400, hasCode=false)",
        ),
        (
            with(
                program,
                SQUARE,
                &method_flags("()Ljava/lang/String;", 0x0400)?,
            ),
            "SetSquare: invalid interface method copy()Ljava/lang/String; (flags=0x0001, hasCode=false)",
        ),
        (
            with(
                program,
                SQUARE,
                &method_flags("()Ljava/lang/Object;", 0x0400)?,
            ),
            "SetSquare: invalid interface method copy()Ljava/lang/Object; (flags=0x1441, hasCode=true)",
        ),
        (
            with(
                program,
                SQUARE,
                &method_flags("()Ljava/lang/Object;", 0x0002)?,
            ),
            "SetSquare: invalid interface method copy()Ljava/lang/Object; (flags=0x1043, hasCode=true)",
        ),
        (
            with(
                program,
                SQUARE,
                &method_flags("()Ljava/lang/Object;", 0x0040)?,
            ),
            "SetSquare: invalid interface method copy()Ljava/lang/Object; (flags=0x1001, hasCode=true)",
        ),
        (
            with(
                program,
                SQUARE,
                &method_flags("()Ljava/lang/Object;", 0x1000)?,
            ),
            "SetSquare: invalid interface method copy()Ljava/lang/Object; (flags=0x0041, hasCode=true)",
        ),
        (
            with(
                program,
                SQUARE,
                &mutate_member_flags(square, "copy", "()Ljava/lang/Object;", |_| 0x0000)?,
            ),
            "SetSquare: invalid interface method copy()Ljava/lang/Object; (flags=0x0000, hasCode=true)",
        ),
        (
            with(
                program,
                SQUARE,
                &mutate_member_flags(square, "copy", "()Ljava/lang/Object;", |_| 0x0003)?,
            ),
            "SetSquare: invalid interface method copy()Ljava/lang/Object; (flags=0x0003, hasCode=true)",
        ),
        (
            with(
                program,
                SHAPE,
                &mutate_member_flags(shape, "<clinit>", "()V", |flags| flags & !0x0008)?,
            ),
            "SetShape: invalid <clinit> method shape",
        ),
        (
            with(program, UNUSED, &broken_code(unused)?),
            "SetUnused: java.lang.VerifyError",
        ),
    ] {
        let pair = observer.observe_pair(ENTRY, program, &candidate)?;
        require(
            pair.reference.termination == Termination::Returned
                && pair.candidate.termination == Termination::LoadFailed
                && pair
                    .candidate
                    .detail
                    .starts_with(&format!("structural: {expected}")),
            || format!("candidate was not refused with {expected:?}: {pair:?}"),
        )?;
    }

    let no_entry = observer.observe_candidate(ENTRY, &without(program, ENTRY))?;
    require(
        no_entry.termination == Termination::LoadFailed
            && no_entry.detail == "structural: missing entry class SetMain",
        || format!("set without its entry class was not refused: {no_entry:?}"),
    )
}

/// The reference has no structural check, so these reach the JVM.
fn verify_broken_references(
    observer: &mut LazyObserver<'_>,
    program: &ClassSet,
) -> Result<(), String> {
    let broken = with(program, UNUSED, &broken_code(class(program, UNUSED)?)?);
    for (reference, expected) in [
        (broken, "java.lang.VerifyError"),
        (
            without(program, "SetRight"),
            "java.lang.NoClassDefFoundError: SetRight",
        ),
        (
            without(program, ENTRY),
            "java.lang.ClassNotFoundException: SetMain",
        ),
    ] {
        let pair = observer.observe_pair(ENTRY, &reference, program)?;
        require(
            pair.reference.termination == Termination::LoadFailed
                && pair.reference.detail.starts_with(expected)
                && pair.reference.stdout.total_length == 0,
            || format!("reference did not fail to link with {expected:?}: {pair:?}"),
        )?;
    }
    Ok(())
}

/// `a.X` and `b.X` share a simple name. One branch needs the superclass of the
/// first, and the other that of the second.
fn verify_packages(observer: &mut LazyObserver<'_>, directory: &Path) -> Result<(), String> {
    let sources = [
        (
            "p",
            "Main",
            "package p; public class Main { public static void main(String[] args) { \
             Base b; if (args.length == 0) b = new a.X(); else b = new Base(); \
             Other o; if (args.length == 0) o = new b.X(); else o = new Other(); \
             System.out.println(b.g() + o.g()); } }",
        ),
        (
            "p",
            "Base",
            "package p; public class Base { public int g() { return Main.class == null ? 0 : 1; } }",
        ),
        (
            "a",
            "X",
            "package a; public class X extends p.Base { public int g() { return 10; } }",
        ),
        (
            "p",
            "Other",
            "package p; public class Other { public int g() { return 2; } }",
        ),
        (
            "b",
            "X",
            "package b; public class X extends p.Other { public int g() { return 100; } }",
        ),
    ];
    let mut files: Vec<PathBuf> = Vec::new();
    for (package, name, source) in sources {
        let package = directory.join(package);
        create_directory(&package)?;
        files.push(write_source(&package, name, source)?);
    }
    let files: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    let program = observer
        .compile("p.Main", &files, None)?
        .map_err(|diagnostics| format!("program with packages was refused: {diagnostics}"))?;
    let names: Vec<&str> = program.iter().map(|(name, _)| name).collect();
    require(
        names == ["a.X", "b.X", "p.Base", "p.Main", "p.Other"],
        || format!("unexpected classes of the program with packages: {names:?}"),
    )?;
    let pair = observer.observe_pair("p.Main", &program, &program)?;
    require(
        pair.is_conclusive_match() && pair.reference.stdout.prefix == b"110\n",
        || format!("program with packages failed: {pair:?}"),
    )
}

fn verify_errors_and_traces(
    observer: &mut LazyObserver<'_>,
    directory: &Path,
) -> Result<(), String> {
    let linkage = compile_reference(
        observer,
        directory,
        "SetLinkage",
        "class SetLinkage { public static void main(String[] args) { throw new NoClassDefFoundError(\"x\"); } }",
    )?;
    let pair = observer.observe_pair("SetLinkage", &linkage, &linkage)?;
    require(
        pair.is_conclusive_match()
            && pair.reference.detail
                == "java.lang.NoClassDefFoundError: x\nSetLinkage.main(SetLinkage.java:1)",
        || format!("NoClassDefFoundError of main is not a program exception: {pair:?}"),
    )?;

    let mut trace = |callee: &str| {
        let source = format!(
            "class SetTrace {{ public static void main(String[] args) {{ {callee}.f(); }} }} \
             class SetA {{ static void f() {{ int x = 1 / 0; }} }} \
             class SetB {{ static void f() {{ int x = 1 / 0; }} }}"
        );
        compile_reference(observer, directory, "SetTrace", &source)
    };
    let (first, second) = (trace("SetA")?, trace("SetB")?);
    let pair = observer.observe_pair("SetTrace", &first, &second)?;
    let detail = |callee: &str| {
        format!(
            "java.lang.ArithmeticException: / by zero\n{callee}.f(SetTrace.java:1)\nSetTrace.main(SetTrace.java:1)"
        )
    };
    require(
        pair.reference.detail == detail("SetA")
            && pair.candidate.detail == detail("SetB")
            && !pair.is_conclusive_match(),
        || format!("traces of different classes were not told apart: {pair:?}"),
    )?;

    let source = "class SetTrace { public static void main(String[] args) { int x = 1 / 0; } }";
    let first = compile_reference(observer, directory, "SetTrace", source)?;
    let second = compile_reference(observer, directory, "SetOther", source)?;
    let pair = observer.observe_pair("SetTrace", &first, &second)?;
    require(
        pair.candidate.detail
            == "java.lang.ArithmeticException: / by zero\nSetTrace.main(SetOther.java:1)"
            && !pair.is_conclusive_match(),
        || format!("traces of different files were not told apart: {pair:?}"),
    )
}

/// The reference compiler keeps the assertion status of the interfaces of a nest in a class
/// of its own, and `njavac` in a field of each interface.
fn verify_assertion_helpers(
    cfg: &Config,
    observer: &mut LazyObserver<'_>,
    directory: &Path,
) -> Result<(), String> {
    let source = |body: &str| {
        format!(
            "class SetStatus {{ public static void main(String[] args) {{ SetCheck.f(1); }} }} \
             interface SetCheck {{ static void f(int x) {{ {body} }} }}"
        )
    };
    let (reference, candidate) = compile_both(cfg, observer, directory, &source("assert x > 0;"))?;
    let (no_helper, no_field) =
        compile_both(cfg, observer, directory, &source("if (x > 0) x = 1;"))?;
    let pair = observer.observe_pair("SetStatus", &reference, &candidate)?;
    require(pair.is_conclusive_match(), || {
        format!("assertion status in a class of its own was not accepted: {pair:?}")
    })?;

    const HELPER: &str = "SetCheck$1";
    const FIELD: &str = "$assertionsDisabled";
    let helper = class(&reference, HELPER)?;
    let code = utf8_index(helper, "Code")?;
    let not_synthetic = mutate_class_access_flags(helper, |flags| flags & !0x1000)?;
    let other_field = mutate_member(helper, FIELD, "Z", |header| header.name = code)?;
    let with_method = mutate_member(helper, "<clinit>", "()V", |header| header.name = code)?;
    let source_field = mutate_member_flags(
        class(&candidate, "SetCheck")?,
        "$assertions-disabled",
        "Z",
        |_| 0x0019,
    )?;
    let missing_helper = "missing class SetCheck$1";
    let missing_field =
        "SetCheck: no assertion status although the reference has the class SetCheck$1";
    let field_mismatch = "SetCheck: declaration mismatch: synthetic field $assertionsDisabled Z";
    for (reference, candidate, expected) in [
        (&reference, &no_field, missing_field),
        (
            &reference,
            &with(&candidate, "SetCheck", &source_field),
            missing_field,
        ),
        (&no_helper, &candidate, field_mismatch),
        (
            &with(&reference, HELPER, &not_synthetic),
            &candidate,
            missing_helper,
        ),
        (
            &with(&reference, HELPER, &other_field),
            &candidate,
            missing_helper,
        ),
        (
            &with(&reference, HELPER, &with_method),
            &candidate,
            missing_helper,
        ),
        (
            &with(&reference, "SetCheck$2", helper),
            &candidate,
            "missing class SetCheck$2",
        ),
        (
            &with(&reference, "SetCheck$A", helper),
            &candidate,
            "missing class SetCheck$A",
        ),
        (
            &with(&reference, "SetOther$1", helper),
            &candidate,
            "missing class SetOther$1",
        ),
    ] {
        require_refused(observer, reference, candidate, expected)?;
    }
    Ok(())
}

/// The classes of a nest must agree in their attributes, in those of the constructors
/// and bridges, and in the assertion status of each interface.
fn verify_nests(
    cfg: &Config,
    observer: &mut LazyObserver<'_>,
    directory: &Path,
) -> Result<(), String> {
    let asserting = |first: &str, second: &str| {
        format!(
            "class SetStatus {{ public static void main(String[] args) {{ A.f(1); B.f(1); }} \
             interface A {{ static void f(int x) {{ {first} }} }} \
             interface B {{ static void f(int x) {{ {second} }} }} }}"
        )
    };
    let check = "assert x > 0;";
    let (reference, candidate) = compile_both(cfg, observer, directory, &asserting(check, check))?;
    let (_, only_first) = compile_both(cfg, observer, directory, &asserting(check, ""))?;
    let pair = observer.observe_pair("SetStatus", &reference, &candidate)?;
    require(pair.is_conclusive_match(), || {
        format!("one assertion status of two interfaces was not accepted: {pair:?}")
    })?;
    let expected =
        "SetStatus$B: no assertion status although the reference has the class SetStatus$1";
    require_refused(observer, &reference, &only_first, expected)?;

    let member = |declaration: &str| {
        format!("class SetStatus {{ public static void main(String[] args) {{ }} {declaration} }}")
    };
    let private = member("private interface A {}");
    let (reference, candidate) = compile_both(cfg, observer, directory, &private)?;
    let (_, other_access) = compile_both(cfg, observer, directory, &member("interface A {}"))?;
    let with_renamed = |name: &str, attribute: &str, renamed: &str| {
        let bytes = renamed_attribute(class(&candidate, name)?, attribute, renamed)?;
        Ok::<_, String>(with(&candidate, name, &bytes))
    };
    let no_host = with_renamed("SetStatus$A", "NestHost", "NestLost")?;
    let no_members = with_renamed("SetStatus", "NestMembers", "NestNumbers")?;
    for (candidate, expected) in [
        (
            &other_access,
            "SetStatus: declaration mismatch: nested class SetStatus$A of SetStatus as A",
        ),
        (
            &no_host,
            "SetStatus$A: declaration mismatch: nest host SetStatus",
        ),
        (
            &no_members,
            "SetStatus: declaration mismatch: nest member SetStatus$A",
        ),
    ] {
        require_refused(observer, &reference, candidate, expected)?;
    }

    let variable = member("class A { A(int x) {} }");
    let (reference, _) = compile_both(cfg, observer, directory, &variable)?;
    let constant = member("class A { A(final int x) {} }");
    let (_, candidate) = compile_both(cfg, observer, directory, &constant)?;
    let expected = "SetStatus$A: declaration mismatch: \
        method <init>(LSetStatus;I)V with parameters 0x8000, 0x0000";
    require_refused(observer, &reference, &candidate, expected)?;

    // Only the bridge has parameters with flags.
    let bridge = member(
        "static class P { Object f(int x) { return null; } } \
         static class A extends P { String f(int x) { return null; } }",
    );
    let (reference, candidate) = compile_both(cfg, observer, directory, &bridge)?;
    let bytes = class(&candidate, "SetStatus$A")?;
    let without = renamed_attribute(bytes, "MethodParameters", "MethodParametert")?;
    let expected = "SetStatus$A: declaration mismatch: \
        method f(I)Ljava/lang/Object; (expected flags=none";
    let candidate = with(&candidate, "SetStatus$A", &without);
    require_refused(observer, &reference, &candidate, expected)?;
    verify_signatures(cfg, observer, directory)
}

/// A class file needs the generic types that the reference has. The reference compiler also writes
/// a signature without type arguments for the constructor of a local class with a captured
/// variable, which the other one can leave out.
fn verify_signatures(
    cfg: &Config,
    observer: &mut LazyObserver<'_>,
    directory: &Path,
) -> Result<(), String> {
    let program = |field: &str, result: &str, parameter: &str| {
        format!(
            "class SetStatus {{ java.util.List<{field}> f; \
             java.util.List<{result}> m() {{ return null; }} \
             SetStatus(java.util.List<{parameter}> x) {{ }} \
             public static void main(String[] args) {{ \
             class Local {{ Object g() {{ return args; }} }} new Local().g(); }} }}"
        )
    };
    let every = "? extends Object";
    let source = program(every, every, every);
    let (reference, same) = compile_both(cfg, observer, directory, &source)?;
    let pair = observer.observe_pair("SetStatus", &reference, &same)?;
    require(pair.is_conclusive_match(), || {
        format!("equal signatures were not accepted: {pair:?}")
    })?;
    let bytes = renamed_attribute(class(&same, "SetStatus")?, "Signature", "Signaturf")?;
    let field = "field f Ljava/util/List;";
    let expected = format!("SetStatus: declaration mismatch: {field}");
    require_refused(
        observer,
        &reference,
        &with(&same, "SetStatus", &bytes),
        &expected,
    )?;
    for (source, member) in [
        (program("String", every, every), field),
        (
            program(every, "String", every),
            "method m()Ljava/util/List;",
        ),
        (
            program(every, every, "String"),
            "method <init>(Ljava/util/List;)V",
        ),
    ] {
        let (_, other) = compile_both(cfg, observer, directory, &source)?;
        let expected = format!("SetStatus: declaration mismatch: {member}");
        require_refused(observer, &reference, &other, &expected)?;
    }
    Ok(())
}

/// The class file `bytes` with another name of the same length for `attribute`.
fn renamed_attribute(bytes: &[u8], attribute: &str, renamed: &str) -> Result<Vec<u8>, String> {
    assert_eq!(attribute.len(), renamed.len());
    let position = bytes
        .windows(attribute.len())
        .position(|it| it == attribute.as_bytes());
    let position = position.ok_or_else(|| format!("no attribute {attribute}"))?;
    let mut bytes = bytes.to_vec();
    bytes[position..position + renamed.len()].copy_from_slice(renamed.as_bytes());
    Ok(bytes)
}

/// The numbers of anonymous classes can differ, but not their declarations and places.
fn verify_anonymous_numbers(
    cfg: &Config,
    observer: &mut LazyObserver<'_>,
    directory: &Path,
) -> Result<(), String> {
    let program = |members: &str, body: &str| {
        format!(
            "class SetStatus {{ {members} \
             public static void main(String[] args) {{ {body} }} \
             static class B {{ int k; B() {{}} B(int k) {{}} int g() {{ return k; }} }} \
             static class C {{ int g() {{ return 1; }} }} }}"
        )
    };
    // The class with the field `b` has the class with the method `h` inside.
    let first = "static Object a = new C() { int a; };";
    let second = "static B b = new B() { int b; int g() { \
        return new C() { int h() { throw new RuntimeException(\"x\") {}; } }.h(); } };";
    let body = "System.out.println(b.g());";
    let forward = program(&format!("{first} {second}"), body);
    let backward = program(&format!("{second} {first}"), body);
    let (reference, same) = compile_both(cfg, observer, directory, &forward)?;
    let (_, renumbered) = compile_both(cfg, observer, directory, &backward)?;
    let trace = "SetStatus$2$1$1: x\n\
        SetStatus$2$1.h(SetStatus.java:1)\nSetStatus$2.g(SetStatus.java:1)\n\
        SetStatus.main(SetStatus.java:1)";
    for candidate in [&same, &renumbered] {
        let pair = observer.observe_pair("SetStatus", &reference, candidate)?;
        require(
            pair.is_conclusive_match() && pair.candidate.detail == trace,
            || format!("other numbers of anonymous classes were not accepted: {pair:?}"),
        )?;
    }

    let moved = "static B b = new B() { int b; int g() { return 1 / k; } }; \
        static Object c = new C() { int h() { return 1; } };";
    let changed = second.replace("h()", "i()");
    let unmatched = "unexpected class SetStatus$1$1";
    for (members, expected) in [
        (
            format!("{second} {first} {}", first.replace("a =", "c =")),
            unmatched,
        ),
        (format!("{changed} {first}"), unmatched),
        (format!("{moved} {first}"), "missing class SetStatus$2$1"),
        (second.to_owned(), "missing class SetStatus$1"),
    ] {
        let (_, candidate) = compile_both(cfg, observer, directory, &program(&members, body))?;
        require_refused(observer, &reference, &candidate, expected)?;
    }

    // The class with the name that the other one has in the reference is missing.
    let (reference, _) = compile_both(cfg, observer, directory, &program(second, body))?;
    let unused = format!("static {{ new C() {{ int a; }}; }} {second}");
    let (_, candidate) = compile_both(cfg, observer, directory, &program(&unused, body))?;
    let candidate = without(&candidate, "SetStatus$1");
    let expected = "SetStatus: declaration mismatch: nest member unmatched SetStatus$1";
    require_refused(observer, &reference, &candidate, expected)?;

    // The reference compiler gives the outer class the lower number.
    let argument = program("", "new B(new C() {}.g()) { int b; };");
    let (reference, candidate) = compile_both(cfg, observer, directory, &argument)?;
    let pair = observer.observe_pair("SetStatus", &reference, &candidate)?;
    require(pair.is_conclusive_match(), || {
        format!("the class of an argument was not matched: {pair:?}")
    })
}

/// The class files of `SetStatus.java` from the reference compiler and from `njavac`.
fn compile_both(
    cfg: &Config,
    observer: &mut LazyObserver<'_>,
    directory: &Path,
    source: &str,
) -> Result<(ClassSet, ClassSet), String> {
    let reference = compile_reference(observer, directory, "SetStatus", source)?;
    let unit = SourceUnit {
        source,
        source_file: "SetStatus.java",
    };
    let candidate = njavac::compile(unit.source, unit.source_file, &cfg.library)
        .map_err(|error| error.render(&[unit]))?
        .into_iter()
        .map(|class| (class.binary_name, class.bytes))
        .collect();
    Ok((reference, candidate))
}

/// The observer must refuse the structure of `candidate` with a detail that starts with
/// `expected`.
fn require_refused(
    observer: &mut LazyObserver<'_>,
    reference: &ClassSet,
    candidate: &ClassSet,
    expected: &str,
) -> Result<(), String> {
    let pair = observer.observe_pair("SetStatus", reference, candidate)?;
    let candidate = &pair.candidate;
    require(
        candidate.termination == Termination::LoadFailed
            && candidate
                .detail
                .starts_with(&format!("structural: {expected}")),
        || format!("candidate was not refused with {expected:?}: {pair:?}"),
    )
}

/// A program that ends the JVM has its status and output as the result.
fn verify_exits(observer: &mut LazyObserver<'_>, directory: &Path) -> Result<(), String> {
    let mut compile = |initializer: &str, body: &str| {
        let source = format!(
            "class SetExit {{ static {{ {initializer} }} public static void main(String[] args) {{ \
             System.out.print(\"out\"); System.err.print(\"err\"); {body} }} int k; }}"
        );
        compile_reference(observer, directory, "SetExit", &source)
    };
    let exits = compile("", "System.exit(3);")?;
    let other_status = compile("", "System.exit(4);")?;
    let other_output = compile("", "System.out.print(1); System.exit(3);")?;
    let returns = compile("", "")?;
    let early = compile("if (true) System.exit(5);", "")?;
    let success = compile("", "System.exit(0);")?;
    let hook = compile("", "Runtime.getRuntime().addShutdownHook(new Thread());")?;
    let property = compile("", "System.setProperty(\"k\", \"v\");")?;
    let no_field = mutate_member_flags(class(&exits, "SetExit")?, "k", "I", |_| 1)?;
    let no_field = with(&exits, "SetExit", &no_field);

    for (reference, candidate, statuses) in [
        (&exits, &exits, [Some(3), Some(3)]),
        (&exits, &other_status, [Some(3), Some(4)]),
        (&exits, &other_output, [Some(3), Some(3)]),
        (&exits, &returns, [Some(3), None]),
        (&returns, &exits, [None, Some(3)]),
        (&early, &early, [Some(5), Some(5)]),
        (&success, &returns, [Some(0), None]),
    ] {
        let pair = observer.observe_pair("SetExit", reference, candidate)?;
        for (observation, status) in [&pair.reference, &pair.candidate].into_iter().zip(statuses) {
            let (termination, detail) = match status {
                Some(status) => (Termination::Exited, format!("exit status {status}")),
                None => (Termination::Returned, String::new()),
            };
            require(
                observation.termination == termination
                    && observation.detail == detail
                    && (status == Some(5)
                        || observation.stdout.prefix.starts_with(b"out")
                            && observation.stderr.prefix == b"err"),
                || format!("expected {termination:?} {detail:?}: {pair:?}"),
            )?;
        }
        require(
            pair.is_conclusive_match() == std::ptr::eq(reference, candidate),
            || format!("wrong comparison of programs that end the JVM: {pair:?}"),
        )?;
    }
    let pair = observer.observe_pair("SetExit", &exits, &no_field)?;
    require(
        pair.reference.termination == Termination::Exited
            && pair
                .candidate
                .detail
                .starts_with("structural: SetExit: declaration mismatch: field k I"),
        || format!("no comparison after an exit of the reference: {pair:?}"),
    )?;
    let alone = observer.observe_candidate("SetExit", &exits)?;
    require(
        alone.termination == Termination::Exited && alone.detail == "exit status 3",
        || format!("exit of a program without a reference was not reported: {alone:?}"),
    )?;
    for (program, target) in [
        (&hook, "java/lang/Runtime.addShutdownHook"),
        (&property, "java/lang/System.setProperty"),
    ] {
        let observation = observer.observe_candidate("SetExit", program)?;
        require(
            observation.termination == Termination::LoadFailed
                && observation
                    .detail
                    .starts_with(&format!("structural: SetExit: calls {target},")),
            || format!("call of {target} was not refused: {observation:?}"),
        )?;
    }
    Ok(())
}

fn verify_reference_compilation(
    observer: &mut LazyObserver<'_>,
    directory: &Path,
    program: &ClassSet,
) -> Result<(), String> {
    for (source, expected, line) in [
        ("class SetLeak { SetBase b; }", "cannot find symbol", 1),
        ("class SetLeak { Observe o; }", "cannot find symbol", 1),
        (
            "class SetLeak {}\nclass SetBad {\nint x = \"\";\nint y = \"\"; }",
            "incompatible types",
            3,
        ),
    ] {
        let file = write_source(directory, "SetLeak", source)?;
        let result = observer.compile("SetLeak", &[&file], None)?;
        require(
            matches!(&result, Err(refusal) if refusal.diagnostics.contains(expected)
                && refusal.position.as_ref().is_some_and(|it| it.file == file && it.line == line)
                && !refusal.crashed),
            || format!("{source:?} was not refused with {expected:?}: {result:?}"),
        )?;
    }
    // A class path counts for one request.
    let library = directory.join("SetLibrary");
    create_directory(&library)?;
    let base = class(program, "SetBase")?;
    std::fs::write(library.join("SetBase.class"), base)
        .map_err(|error| format!("cannot write the library: {error}"))?;
    let file = write_source(directory, "SetLinked", "class SetLinked { SetBase b; }")?;
    for class_path in [Some(library.as_path()), None] {
        let result = observer.compile("SetLinked", &[&file], class_path)?;
        let has_library = class_path.is_some();
        require(result.is_ok() == has_library, || {
            format!("compilation with the class path {class_path:?}: {result:?}")
        })?;
    }
    let crashing = "class SetCrash { int f(int[] a) { return (true ? null : a).length; } }";
    let file = write_source(directory, "SetCrash", crashing)?;
    let result = observer.compile("SetCrash", &[&file], None)?;
    require(
        matches!(&result, Err(refusal) if refusal.position.is_none()
            && refusal.crashed && refusal.diagnostics.contains("AssertionError")),
        || format!("crash of the reference compiler was not reported: {result:?}"),
    )?;
    let result = observer.compile("SetMissing", &[&directory.join("SetMissing.java")], None)?;
    require(
        matches!(&result, Err(refusal) if refusal.position.is_none()
            && !refusal.crashed && refusal.diagnostics.contains("SetMissing.java")),
        || format!("missing source file was not refused without a position: {result:?}"),
    )?;
    let repeated = compile_reference(observer, directory, ENTRY, PROGRAM)?;
    require(repeated == *program, || {
        "repeated reference compilation gave other classes".to_string()
    })
}

fn verify_retry(cfg: &Config, java: &str, directory: &Path) -> Result<(), String> {
    let mut observer =
        LazyObserver::with_timeout(java, cfg.observer.as_path(), SELF_TEST_TIMEOUT_MS);
    let mut compile = |body: &str| {
        let source = format!(
            "class SetRetry {{ public static void main(String[] args) {{ SetCallee.f(); }} }} \
             class SetCallee {{ static void f() {{ {body} }} }}"
        );
        compile_reference(&mut observer, directory, "SetRetry", &source)
    };
    let looping = compile("while (true) {}")?;
    let returning = compile("System.out.println(1);")?;
    let pair = observer.observe_pair("SetRetry", &looping, &returning)?;
    require(
        pair.reference.termination == Termination::TimedOut
            && pair.candidate.termination == Termination::Returned
            && pair.candidate.stdout.prefix == b"1\n",
        || format!("retry of a program of several classes failed: {pair:?}"),
    )?;
    let pair = observer.observe_pair("SetRetry", &looping, &without(&returning, "SetCallee"))?;
    require(
        pair.reference.termination == Termination::TimedOut
            && pair.candidate.detail == "structural: missing class SetCallee",
        || format!("no comparison after a timeout of the reference: {pair:?}"),
    )?;
    let pair = observer.observe_pair("SetRetry", &returning, &looping)?;
    require(pair.candidate.termination == Termination::TimedOut, || {
        format!("candidate of several classes did not time out: {pair:?}")
    })?;
    // The timed-out worker is gone, so this starts another one.
    compile_reference(&mut observer, directory, "SetTrace", "class SetTrace {}").map(drop)
}

fn verify_javac_command(cfg: &Config, directory: &Path, program: &ClassSet) -> Result<(), String> {
    let source = write_source(directory, ENTRY, PROGRAM)?;
    let output_directory = directory.join("javac");
    create_directory(&output_directory)?;
    let output = Command::new(&cfg.javac)
        .arg("-d")
        .arg(&output_directory)
        .arg(&source)
        .output()
        .map_err(|error| format!("cannot run {}: {error}", cfg.javac))?;
    require(output.status.success(), || {
        format!(
            "{} failed with status {}; stderr: {}",
            cfg.javac,
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        )
    })?;
    require(read_classes(&output_directory)? == *program, || {
        "the javac command and the reference compilation gave other classes".to_string()
    })
}

/// `h` of the unused class returns its argument as a reference.
fn broken_code(unused: &[u8]) -> Result<Vec<u8>, String> {
    let position = unused
        .windows(2)
        .position(|code| code == [0x1b, 0xac])
        .ok_or("the unused class has no iload_1, ireturn")?;
    let mut broken = unused.to_vec();
    broken[position] = 0x2b;
    Ok(broken)
}

fn class<'a>(set: &'a ClassSet, name: &str) -> Result<&'a [u8], String> {
    set.get(name)
        .ok_or_else(|| format!("{name}: reference compilation gave no such class"))
}

fn without(set: &ClassSet, removed: &str) -> ClassSet {
    set.iter().filter(|(name, _)| *name != removed).collect()
}

fn with(set: &ClassSet, name: &str, bytes: &[u8]) -> ClassSet {
    set.iter().chain([(name, bytes)]).collect()
}

fn create_directory(directory: &Path) -> Result<(), String> {
    std::fs::create_dir_all(directory)
        .map_err(|error| format!("cannot create {}: {error}", directory.display()))
}
