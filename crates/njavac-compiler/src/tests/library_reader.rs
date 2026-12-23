use std::sync::Barrier;

use super::{Recorder, compile, source_error};
use crate::diagnostic::{CompileError, DiagnosticCode};
use crate::library::{ConstantRecord, Element, Library, LibraryError};
use crate::test_library::{
    ABSTRACT, ClassSpec, FINAL, INTERFACE, ImageFile, PRIVATE, PROTECTED, PUBLIC, Resource, STATIC,
    SYNTHETIC, Tables, Value, failing, library_of, library_of_file, library_of_image, resources,
    standard, standard_classes,
};
use crate::{CompilePhase, CompiledUnit, SourceUnit, compile_observed};

fn compile_with(source: &str, library: &Library) -> Result<Vec<CompiledUnit>, CompileError> {
    let unit = SourceUnit {
        source,
        source_file: "C.java",
    };
    crate::compile_units(&[unit], library)
}

/// The reason of the failure that a lookup of `class` gives.
fn failure(library: &Library, class: &str) -> String {
    match library.find(class) {
        Err(error) => error.reason,
        Ok(found) => panic!("no failure for {class}: {}", found.is_some()),
    }
}

/// A class with members of every kind that is kept.
fn sample() -> ClassSpec {
    ClassSpec::new(PUBLIC | ABSTRACT, "java/lang/Sample")
        .extends("java/lang/Throwable")
        .implements(&["java/io/Serializable", "java/lang/Comparable"])
        .signed("<T:Ljava/lang/Throwable;U::Ljava/io/Serializable;>Ljava/lang/Throwable;Ljava/io/Serializable;Ljava/lang/Comparable<TT;>;")
        .field(PUBLIC | STATIC | FINAL, "TEXT", "Ljava/lang/String;")
        .constant(Value::Text(vec![0xd800, 0, 0x7f, 0x80, 0xe9, 0x800, 0x20ac]))
        .field(PRIVATE | STATIC | FINAL, "F", "F")
        .constant(Value::Float(-0.0))
        .field(PROTECTED | STATIC | FINAL, "J", "J")
        .constant(Value::Long(i64::MIN))
        .field(PUBLIC, "all", "[[Ljava/lang/Throwable;")
        .signed("[[TT;")
        .preview()
        .method(PUBLIC, "of", "(I[JLjava/lang/Comparable;)Ljava/lang/Throwable;")
        .signed("<X:Ljava/lang/Object;>(I[JLjava/lang/Comparable<*>;)TT;")
        .throws(&["java/lang/Exception", "java/lang/Error"])
        .inner(PUBLIC, "java/lang/Sample$Inner", Some("java/lang/Sample"), Some("Inner"))
        .inner(0, "java/lang/Sample$1", None, None)
}

#[test]
fn a_class_file_keeps_its_declarations() {
    let mut classes = standard_classes();
    classes.push(sample());
    let library = library_of(&classes);
    let class = library.find("java/lang/Sample").unwrap().unwrap();
    assert_eq!(class.flags, PUBLIC | ABSTRACT);
    assert_eq!(class.superclass.as_deref(), Some("java/lang/Throwable"));
    assert_eq!(
        class.interfaces,
        ["java/io/Serializable", "java/lang/Comparable"]
    );
    assert!(!class.preview);
    let signature = class.signature.as_ref().unwrap();
    let erasures: Vec<_> = signature
        .parameters
        .iter()
        .map(|it| (it.name.as_str(), format!("{:?}", it.erasure.element)))
        .collect();
    assert_eq!(
        erasures,
        [
            ("T", "Class(\"java/lang/Throwable\")".to_owned()),
            ("U", "Class(\"java/io/Serializable\")".to_owned())
        ]
    );
    let arguments: Vec<_> = signature
        .supertype_arguments
        .iter()
        .map(|it| it.iter().map(|it| it.variable.clone()).collect::<Vec<_>>())
        .collect();
    assert_eq!(arguments, [vec![], vec![], vec![Some(("T".to_owned(), 0))]]);

    let fields: Vec<_> = class
        .fields
        .iter()
        .map(|it| {
            let marks = (it.ty.mentions_variable, it.preview);
            (it.flags, it.name.as_str(), it.descriptor.as_str(), marks)
        })
        .collect();
    let constant = STATIC | FINAL;
    assert_eq!(
        fields,
        [
            (
                PUBLIC | constant,
                "TEXT",
                "Ljava/lang/String;",
                (false, false)
            ),
            (PRIVATE | constant, "F", "F", (false, false)),
            (PROTECTED | constant, "J", "J", (false, false)),
            (PUBLIC, "all", "[[Ljava/lang/Throwable;", (true, true)),
        ]
    );
    let constants: Vec<_> = class.fields.iter().map(|it| it.constant.clone()).collect();
    assert_eq!(
        constants,
        [
            Some(ConstantRecord::String(vec![
                0xd800, 0, 0x7f, 0x80, 0xe9, 0x800, 0x20ac
            ])),
            Some(ConstantRecord::Float((-0.0_f32).to_bits())),
            Some(ConstantRecord::Long(i64::MIN)),
            None,
        ]
    );

    let [method] = class.methods.as_slice() else {
        panic!("expected one method");
    };
    assert_eq!(
        method.exceptions,
        ["java/lang/Exception", "java/lang/Error"]
    );
    assert!(!method.signature.type_parameters.is_empty());
    assert!(method.signature.result.as_ref().unwrap().mentions_variable);
    let has_arguments: Vec<_> = method
        .signature
        .parameters
        .iter()
        .map(|it| it.has_type_argument)
        .collect();
    assert_eq!(has_arguments, [false; 3]);
    let inner: Vec<_> = class
        .inner_classes
        .iter()
        .map(|it| {
            (
                it.class.as_str(),
                it.outer.as_deref(),
                it.name.as_deref(),
                it.flags,
            )
        })
        .collect();
    assert_eq!(
        inner,
        [
            (
                "java/lang/Sample$Inner",
                Some("java/lang/Sample"),
                Some("Inner"),
                PUBLIC
            ),
            ("java/lang/Sample$1", None, None, 0),
        ]
    );
}

#[test]
fn a_compiled_class_can_be_read_back() {
    let source = "package p; public class C { public static final double D = 1.5; long[] f; \
        C(int a) {} static String m(Object[][] a, char b) { return null; } }";
    let bytes = compile(source, "C.java").unwrap();
    let library = library_of_file("p/C", bytes);
    let class = library.find("p/C").unwrap().unwrap();
    assert_eq!(class.flags & (PUBLIC | FINAL), PUBLIC);
    let fields: Vec<_> = class
        .fields
        .iter()
        .map(|it| (it.flags, it.name.as_str(), it.descriptor.as_str()))
        .collect();
    assert_eq!(
        fields,
        [(PUBLIC | STATIC | FINAL, "D", "D"), (0, "f", "[J")]
    );
    assert_eq!(
        class.fields[0].constant,
        Some(ConstantRecord::Double(1.5_f64.to_bits()))
    );
    let methods: Vec<_> = class
        .methods
        .iter()
        .map(|it| (it.flags, it.name.as_str(), it.descriptor.as_str()))
        .collect();
    assert_eq!(
        methods,
        [
            (0, "<init>", "(I)V"),
            (STATIC, "m", "([[Ljava/lang/Object;C)Ljava/lang/String;")
        ]
    );
}

#[test]
fn an_image_finds_exactly_its_classes() {
    let tables = Tables::new(&resources(&standard_classes()));
    assert!(tables.redirects.iter().any(|&it| it > 0));
    assert!(tables.redirects.iter().any(|&it| it < 0));
    assert!(tables.redirects.contains(&0));
    for class in standard_classes() {
        let found = standard().find(&class.name).unwrap().unwrap();
        assert_eq!(found.name, class.name);
    }
    // Among so many names some have a zero redirect and some reach another resource.
    let mut empty = 0;
    let mut other = 0;
    let mut probe = tables.clone();
    for index in 0..1_000 {
        let name = format!("java/lang/Absent{index}");
        assert_eq!(standard().find(&name), Ok(None));
        if *probe.redirect(&name) == 0 {
            empty += 1;
        } else {
            other += 1;
        }
    }
    assert!(empty > 0 && other > 0, "{empty} and {other}");
}

#[test]
fn a_malformed_image_is_a_library_failure() {
    let tables = Tables::new(&resources(&[sample()]));
    let mutate = |change: &dyn Fn(&mut Tables)| {
        let mut tables = tables.clone();
        change(&mut tables);
        tables.encode()
    };
    let with_resource = |change: &dyn Fn(&mut Resource)| {
        let mut files = resources(&[sample()]);
        change(&mut files[0]);
        Tables::new(&files).encode()
    };
    let with_class = |change: &dyn Fn(&mut ClassSpec)| {
        let mut class = sample();
        change(&mut class);
        let mut files = resources(&[sample()]);
        files[0] = files[0].with_content(class.encode());
        Tables::new(&files).encode()
    };
    let rows: Vec<(Vec<u8>, &str)> = vec![
        (Vec::new(), "the image is cut off"),
        (vec![0; 100], "the file is not a JDK image"),
        (
            mutate(&|it| it.header[0] = it.header[0].swap_bytes()),
            "the image has an unsupported byte order",
        ),
        (
            mutate(&|it| it.header[1] = 1 << 16 | 1),
            "the image has the unsupported format version 1.1",
        ),
        (
            mutate(&|it| it.header[4] = 0),
            "the image has an empty index",
        ),
        (
            mutate(&|it| it.header[4] = u32::MAX),
            "the image is cut off in its index",
        ),
        (
            mutate(&|it| it.redirects.fill(0)),
            "the image has no module java.base",
        ),
        (
            mutate(&|it| *it.redirect("java/lang/Sample") = -1000),
            "java/lang/Sample: the image has a wrong index entry",
        ),
        (
            mutate(&|it| {
                it.offsets.fill(u32::MAX);
            }),
            "the image has a wrong offset in its index",
        ),
        (
            mutate(&|it| {
                it.strings.pop();
                it.header[6] -= 1;
            }),
            "java/lang/Sample: package java/lang: the image has a string without an end",
        ),
        (
            mutate(&|it| it.locations.fill(0xff)),
            "the image has a malformed location",
        ),
        (
            with_resource(&|it| it.compressed = 1),
            "java/lang/Sample: the resource /java.base/java/lang/Sample.class is compressed",
        ),
        (
            with_resource(&|it| it.stated_len = u64::MAX),
            "java/lang/Sample: the resource /java.base/java/lang/Sample.class is cut off",
        ),
        // More than any memory holds.
        (
            with_resource(&|it| it.stated_len = 1 << 60),
            "java/lang/Sample: the resource /java.base/java/lang/Sample.class is cut off",
        ),
        (
            with_class(&|it| it.major = 68),
            "java/lang/Sample: the class file has major version 68, but a JDK 25 with version 69 is needed",
        ),
        (
            with_class(&|it| it.name = "java/lang/Other".to_owned()),
            "java/lang/Sample: the class file declares java/lang/Other",
        ),
        (
            with_class(&|it| {
                let twice = it.clone().method(PUBLIC, "x", "()V");
                *it = twice.method(PUBLIC | SYNTHETIC, "x", "()V");
            }),
            "java/lang/Sample: the class file repeats a method",
        ),
        (
            with_class(&|it| {
                *it = it.clone().signed("<T::I>Ljava/lang/Object;");
            }),
            "java/lang/Sample: the class file has a malformed descriptor or signature",
        ),
        (
            with_class(&|it| {
                *it = it.clone().signed("<T:[I>Ljava/lang/Object;");
            }),
            "java/lang/Sample: the class file has a malformed descriptor or signature",
        ),
        (
            with_class(&|it| *it = it.clone().field(PUBLIC, "x", "Q")),
            "java/lang/Sample: the class file has a malformed descriptor or signature",
        ),
        (
            with_class(&|it| *it = it.clone().field(PUBLIC, "x", "I").field(PUBLIC, "x", "I")),
            "java/lang/Sample: the class file repeats a field",
        ),
        (
            with_class(&|it| {
                *it = it
                    .clone()
                    .method(PUBLIC, "x", "()V")
                    .method(STATIC, "x", "()V")
            }),
            "java/lang/Sample: the class file repeats a method",
        ),
        (
            with_class(&|it| {
                let twice = it.clone().method(PUBLIC, "<init>", "(J)V");
                *it = twice.method(PUBLIC, "<init>", "(J)V");
            }),
            "java/lang/Sample: the class file repeats a method",
        ),
        (
            with_class(&|it| *it = ClassSpec::new(PUBLIC | INTERFACE, &it.name)),
            "java/lang/Sample: the class file has a malformed kind",
        ),
        (
            with_class(&|it| *it = ClassSpec::new(PUBLIC | FINAL | ABSTRACT, &it.name)),
            "java/lang/Sample: the class file has a malformed kind",
        ),
        (
            with_class(&|it| it.superclass = None),
            "java/lang/Sample: the class file has a malformed superclass",
        ),
        (
            with_class(&|it| {
                *it = ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, &it.name).extends("a/B");
            }),
            "java/lang/Sample: the class file has a malformed superclass",
        ),
        (
            with_class(&|it| *it = it.clone().method(PUBLIC, "<init>", "()I")),
            "java/lang/Sample: the class file has a malformed constructor",
        ),
        (
            with_class(&|it| *it = it.clone().method(PUBLIC | STATIC, "<init>", "()V")),
            "java/lang/Sample: the class file has a malformed constructor",
        ),
        (
            with_resource(&|it| {
                it.content.push(0);
                it.stated_len += 1;
            }),
            "java/lang/Sample: the class file has a malformed end",
        ),
    ];
    for (image, reason) in rows {
        let library = library_of_image(&image);
        assert_eq!(failure(&library, "java/lang/Sample"), reason);
        // The result is kept.
        assert_eq!(failure(&library, "java/lang/Sample"), reason);
    }
}

#[test]
fn missing_files_and_modules_are_library_failures() {
    let path = std::env::temp_dir().join("njavac-no-such-image");
    let error = Library::new(&path).find("java/lang/Math").unwrap_err();
    assert_eq!(error.path, Some(path));
    assert_eq!(
        failure(&Library::new(std::env::temp_dir()), "java/lang/Math"),
        "the image is not a regular file"
    );
    let no_module = Tables::new(&resources(&[sample()])[..1]);
    assert_eq!(
        failure(&library_of_image(&no_module.encode()), "java/lang/Sample"),
        "the image has no module java.base"
    );
    let not_a_module = Tables::new(&[Resource::new("java.base", "module-info", sample().encode())]);
    assert_eq!(
        failure(
            &library_of_image(&not_a_module.encode()),
            "java/lang/Sample"
        ),
        "module java.base: the class file has a malformed module descriptor"
    );
    let expected = LibraryError {
        path: None,
        reason: "no JDK".to_owned(),
    };
    assert_eq!(failing().find("java/lang/Math"), Err(expected));
}

#[test]
fn no_cut_of_an_image_or_class_file_is_taken_for_an_absent_class() {
    let files = resources(&[sample()]);
    let image = Tables::new(&files).encode();
    let whole = library_of_image(&image);
    let expected = whole.find("java/lang/Sample").unwrap();
    assert!(expected.is_some());
    for len in 0..image.len() {
        let library = library_of_image(&image[..len]);
        match library.find("java/lang/Sample") {
            Ok(found) => assert_eq!(found, expected, "cut at {len}"),
            Err(error) => assert!(error.path.is_some()),
        }
    }
    // The class, the first module, and the package.
    for position in [0, 1, files.len() - 1] {
        for len in 0..files[position].content.len() {
            let mut files = files.clone();
            let content = files[position].content[..len].to_vec();
            files[position] = files[position].with_content(content);
            let library = library_of_image(&Tables::new(&files).encode());
            let found = library.find("java/lang/Sample");
            assert!(found.is_err(), "{position} cut at {len}");
        }
    }
    // A damaged class file does not panic either.
    for position in 0..files[0].content.len() {
        let mut files = files.clone();
        files[0].content[position] = 0xff;
        let found = library_of_image(&Tables::new(&files).encode()).find("java/lang/Sample");
        assert_ne!(found, Ok(None), "damaged at {position}");
    }
}

#[test]
fn supertypes_are_followed_to_a_failure_or_an_end() {
    let class = |name: &str, superclass: &str| ClassSpec::new(PUBLIC, name).extends(superclass);
    let interface = |name: &str, parent: &str| {
        ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, name).implements(&[parent])
    };
    let user = |ty: &str| {
        ClassSpec::new(PUBLIC, "java/lang/User")
            .method(PUBLIC | STATIC, "take", &format!("(L{ty};)V"))
            .method(PUBLIC | STATIC, "fail", "()V")
            .throws(&["java/lang/Missing"])
    };
    let as_interface = || ClassSpec::new(PUBLIC, "java/lang/A").implements(&["java/lang/B"]);
    let rows = [
        (
            vec![as_interface(), ClassSpec::new(PUBLIC, "java/lang/B")],
            "B f(A a) { return a; }",
            "java/lang/B: a class is used as an interface",
        ),
        (
            vec![
                as_interface().extends("java/lang/B"),
                ClassSpec::new(PUBLIC, "java/lang/B"),
            ],
            "B f(A a) { return a; }",
            "java/lang/B: a class is used as an interface",
        ),
        (
            vec![
                class("java/lang/A", "java/lang/B"),
                ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, "java/lang/B"),
            ],
            "A a;",
            "java/lang/B: a class extends the interface",
        ),
        // Also if the interface was used before.
        (
            vec![
                class("java/lang/A", "java/lang/B"),
                ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, "java/lang/B"),
            ],
            "B b; A a;",
            "java/lang/B: a class extends the interface",
        ),
        (
            vec![
                class("java/lang/A", "java/lang/B"),
                ClassSpec::new(PUBLIC | FINAL, "java/lang/B"),
            ],
            "A a;",
            "java/lang/B: a class extends the final class",
        ),
        (
            vec![class("java/lang/A", "java/lang/String")],
            "String f(A a) { return a; }",
            "java/lang/A: the class file has a malformed superclass",
        ),
        (
            vec![ClassSpec::new(PUBLIC, "java/lang/Cloneable")],
            "Cloneable f(boolean b, int[] i, long[] l) { return b ? i : l; }",
            "java/lang/Cloneable: the class file has a malformed kind",
        ),
        (
            vec![
                ClassSpec::new(PUBLIC, "java/lang/A").implements(&["java/io/Serializable"]),
                ClassSpec::new(PUBLIC, "java/io/Serializable"),
            ],
            "int f(A a) { return a.x; }",
            "java/io/Serializable: the class file has a malformed kind",
        ),
        (
            vec![ClassSpec::new(
                PUBLIC | INTERFACE | ABSTRACT,
                "java/lang/String",
            )],
            "int f(String s) { return s.length(); }",
            "java/lang/String: the class file has a malformed kind",
        ),
        (
            vec![
                class("java/lang/String", "java/lang/B"),
                ClassSpec::new(PUBLIC, "java/lang/B"),
            ],
            "B f(String s) { return s; }",
            "java/lang/String: the class file has a malformed superclass",
        ),
        (
            vec![
                class("java/lang/A", "java/lang/B"),
                class("java/lang/B", "java/lang/A"),
            ],
            "A a;",
            "java/lang/A: the class extends itself",
        ),
        (
            vec![class("java/lang/A", "java/lang/Missing")],
            "A a;",
            "java/lang/Missing: the class is missing",
        ),
        (
            vec![
                ClassSpec::new(PUBLIC, "java/lang/A").implements(&["java/lang/I"]),
                interface("java/lang/I", "java/lang/J"),
                interface("java/lang/J", "java/lang/I"),
            ],
            "int f(A a) { return a.x; }",
            "java/lang/I: the class is its own supertype",
        ),
        (
            vec![ClassSpec::new(PUBLIC, "java/lang/A").implements(&["java/lang/Missing"])],
            "int f(A a) { return a.x; }",
            "java/lang/Missing: the class is missing",
        ),
        (
            vec![user("java/lang/Missing")],
            "void f() { User.take(null); }",
            "java/lang/Missing: the class is missing",
        ),
        (
            vec![user("java/lang/User")],
            "void f() { User.fail(); }",
            "java/lang/Missing: the class is missing",
        ),
    ];
    for (classes, body, reason) in rows {
        let library = library_of(&classes);
        match compile_with(&format!("class C {{ {body} }}"), &library) {
            Err(CompileError::Library(error)) => assert_eq!(error.reason, reason, "{body}"),
            other => panic!("{body}: {other:?}"),
        }
    }
}

#[test]
fn an_index_outside_the_constant_pool_is_a_library_failure() {
    let class = ClassSpec::new(PUBLIC, "java/lang/Sample").field(PUBLIC, "x", "I");
    let bytes = class.encode();
    // The file ends with the flags, this class, the superclass, no interfaces, and one
    // field, whose attributes and those of the class have the same bytes.
    let start = [PUBLIC.to_be_bytes(), [0, 0]].concat();
    let positions: Vec<usize> = (0..bytes.len() - 16)
        .filter(|&it| bytes[it..it + 2] == start[..2] && bytes[it + 6..it + 10] == [0, 0, 0, 1])
        .collect();
    let [header] = positions[..] else {
        panic!("the header is found at {positions:?}")
    };
    for (offset, reason) in [
        (2, "class index"),
        (4, "class index"),
        (12, "string index"),
        (14, "string index"),
    ] {
        let mut files = resources(std::slice::from_ref(&class));
        files[0].content[header + offset..][..2].fill(0xff);
        let library = library_of_image(&Tables::new(&files).encode());
        assert_eq!(
            failure(&library, "java/lang/Sample"),
            format!("java/lang/Sample: the class file has a malformed {reason}")
        );
    }
}

#[test]
fn copies_of_a_shared_string_are_limited() {
    let class = |count: usize, text: &str| {
        let name = text.repeat(30_000 / text.len());
        let names = vec![name.as_str(); count];
        library_of(&[ClassSpec::new(PUBLIC, "java/lang/Sample")
            .method(PUBLIC, "m", "()V")
            .throws(&names)])
    };
    for text in ["a", "é"] {
        let accepted = class(14, text).find("java/lang/Sample");
        assert!(accepted.unwrap().is_some());
        assert_eq!(
            failure(&class(20, text), "java/lang/Sample"),
            "java/lang/Sample: the class file repeats its strings too often"
        );
    }
}

#[test]
fn a_class_that_encloses_itself_is_listed_once() {
    let name = "java/lang/Own";
    let library = library_of(&[
        ClassSpec::new(PUBLIC, name).inner(PUBLIC, name, Some(name), Some("Own")),
        ClassSpec::new(PUBLIC, "java/lang/Sample").extends(name),
    ]);
    assert!(compile_with("class C { Sample s; }", &library).is_ok());
}

#[test]
fn descriptors_are_checked() {
    let is_read = |class: ClassSpec| library_of(&[class]).find("java/lang/Sample").is_ok();
    let method = |flags: u16, descriptor: &str| {
        is_read(ClassSpec::new(PUBLIC, "java/lang/Sample").method(flags, "m", descriptor))
    };
    let parameters = |types: &str, count: usize| format!("({})V", types.repeat(count));
    assert!(is_read(ClassSpec::new(PUBLIC, "java/lang/Sample").field(
        PUBLIC,
        "f",
        &format!("{}I", "[".repeat(255))
    )));
    assert!(!is_read(ClassSpec::new(PUBLIC, "java/lang/Sample").field(
        PUBLIC,
        "f",
        &format!("{}I", "[".repeat(256))
    )));
    for (flags, types, limit) in [
        (STATIC, "I", 255),
        (STATIC, "[J", 255),
        (STATIC, "J", 127),
        (0, "I", 254),
        (0, "D", 127),
    ] {
        assert!(method(flags, &parameters(types, limit)), "{types}");
        assert!(!method(flags, &parameters(types, limit + 1)), "{types}");
    }
    // The syntax of signatures is no part of descriptors.
    let generic = ["Ljava/util/List<*>;", "Ljava/util/Map.Entry;", "TT;"];
    for ty in generic {
        let class = || ClassSpec::new(PUBLIC, "java/lang/Sample");
        assert!(!is_read(class().field(PUBLIC, "f", ty)), "{ty}");
        assert!(!method(PUBLIC, &format!("({ty})V")), "{ty}");
        assert!(!method(PUBLIC, &format!("(){ty}")), "{ty}");
    }
    assert!(!method(PUBLIC, "<T:Ljava/lang/Object;>()V"));
    assert!(!method(PUBLIC, "()V^Ljava/lang/Exception;"));
}

#[test]
fn a_constant_has_the_kind_of_its_field() {
    let values = [
        Value::Int(1),
        Value::Float(1.0),
        Value::Long(1),
        Value::Double(1.0),
        Value::Text(vec![u16::from(b'a')]),
    ];
    for (descriptor, kind) in [
        ("Z", Some(0)),
        ("B", Some(0)),
        ("S", Some(0)),
        ("C", Some(0)),
        ("I", Some(0)),
        ("F", Some(1)),
        ("J", Some(2)),
        ("D", Some(3)),
        ("Ljava/lang/String;", Some(4)),
        ("Ljava/lang/Object;", None),
        ("[I", None),
    ] {
        for (position, value) in values.iter().enumerate() {
            let class = ClassSpec::new(PUBLIC, "java/lang/Sample")
                .field(PUBLIC | STATIC | FINAL, "K", descriptor)
                .constant(value.clone());
            let library = library_of(&[class]);
            if kind == Some(position) {
                assert!(library.find("java/lang/Sample").is_ok(), "{descriptor}");
            } else {
                assert_eq!(
                    failure(&library, "java/lang/Sample"),
                    "java/lang/Sample: the class file has a malformed constant value",
                    "{descriptor} with {value:?}"
                );
            }
        }
    }
}

#[test]
fn chains_of_type_parameters_are_erased() {
    // The bound of each parameter is the next one.
    let signature = |last: &str| {
        let chain: String = (0..5_000)
            .map(|it| format!("a{it}:Ta{};", it + 1))
            .collect();
        format!("<{chain}a5000:{last}>Ljava/lang/Object;")
    };
    let class = ClassSpec::new(PUBLIC, "java/lang/Sample");
    let library = library_of(&[class.clone().signed(&signature("Ljava/lang/Error;"))]);
    let found = library.find("java/lang/Sample").unwrap().unwrap();
    let parameters = &found.signature.as_ref().unwrap().parameters;
    assert_eq!(parameters.len(), 5_001);
    for parameter in parameters {
        let expected = Element::Class("java/lang/Error".into());
        assert_eq!(parameter.erasure.element, expected, "{}", parameter.name);
    }
    let cycle = library_of(&[class.signed(&signature("Ta7;"))]);
    assert_eq!(
        failure(&cycle, "java/lang/Sample"),
        "java/lang/Sample: the class file has a malformed descriptor or signature"
    );
}

#[test]
fn interfaces_with_many_paths_between_them_are_searched_once() {
    let interface = |name: String, parents: &[&str]| {
        ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, &name).implements(parents)
    };
    let greeting = |class: ClassSpec| class.method(PUBLIC | ABSTRACT, "greet", "()I");
    let mut classes = vec![
        greeting(interface("java/lang/Other".to_owned(), &[])),
        ClassSpec::new(PUBLIC | ABSTRACT, "java/lang/Both")
            .implements(&["java/lang/Other", "java/lang/A0"]),
    ];
    for layer in 0..64 {
        let parents = ["A", "B"].map(|side| format!("java/lang/{side}{}", layer + 1));
        let parents = parents.each_ref().map(String::as_str);
        for side in ["A", "B"] {
            let class = interface(format!("java/lang/{side}{layer}"), &parents);
            classes.push(if layer == 0 { greeting(class) } else { class });
        }
    }
    classes.extend(["A", "B"].map(|side| interface(format!("java/lang/{side}64"), &[])));
    let library = library_of(&classes);
    let error = compile_with("class C { int f(Both b) { return b.greet(); } }", &library);
    let error = source_error(error.unwrap_err());
    assert_eq!(error.code, DiagnosticCode::UnsupportedSemantic);
}

#[test]
fn nesting_is_limited() {
    let field = |signature: String| {
        let class = ClassSpec::new(PUBLIC, "java/lang/Deep")
            .field(PUBLIC, "x", "Ljava/lang/Comparable;")
            .signed(&signature);
        library_of(&[class])
    };
    let nested = |depth: usize| {
        let open = "Ljava/lang/Comparable<".repeat(depth);
        format!("{open}Ljava/lang/String;{}", ">;".repeat(depth))
    };
    let accepted = field(nested(255));
    assert!(accepted.find("java/lang/Deep").unwrap().is_some());
    for depth in [256, 2_000] {
        assert_eq!(
            failure(&field(nested(depth)), "java/lang/Deep"),
            "java/lang/Deep: the class file has a malformed descriptor or signature"
        );
    }
    let annotated = |depth: usize| {
        let mut class = ClassSpec::new(PUBLIC, "java/lang/Deep");
        class.annotation_nesting = depth;
        library_of(&[class])
    };
    assert!(annotated(254).find("java/lang/Deep").unwrap().is_some());
    for depth in [255, 20_000] {
        assert_eq!(
            failure(&annotated(depth), "java/lang/Deep"),
            "java/lang/Deep: the class file has a malformed annotation"
        );
    }
}

#[test]
fn a_library_failure_does_not_hide_an_earlier_error() {
    let fails = |source: &str| {
        let mut recorder = Recorder::default();
        let unit = SourceUnit {
            source,
            source_file: "C.java",
        };
        let error = compile_observed(&[unit], failing(), &mut recorder).unwrap_err();
        for events in recorder.0.chunks(2) {
            assert_eq!(events, [(true, events[0].1), (false, events[0].1)]);
        }
        (error, recorder.0.last().unwrap().1)
    };
    let needs_library = "int f() { return Math.max(1, 2); }";
    for (source, code, phase) in [
        ("'", DiagnosticCode::LexicalError, CompilePhase::Lex),
        ("class C {", DiagnosticCode::ParseError, CompilePhase::Parse),
        (
            "class C { int f() { return 1; } int f() { return Math.max(1, 2); } }",
            DiagnosticCode::SemanticError,
            CompilePhase::Sema,
        ),
    ] {
        let (error, last) = fails(source);
        let CompileError::Source(error) = error else {
            panic!("{source}: {error}", error = error.render(&[]));
        };
        assert_eq!((error.diagnostic.code, last), (code, phase), "{source}");
    }
    let (error, last) = fails(&format!("class C {{ {needs_library} }}"));
    assert!(matches!(error, CompileError::Library(_)));
    assert_eq!(last, CompilePhase::Sema);
}

#[test]
fn programs_without_library_classes_do_not_read_it() {
    let source = "class C { Object o = new Object(); String s = \"a\" + 1; int[] a = {1, 2}; \
        C() { super(); } \
        public boolean equals(Object other) { return this == other; } \
        public int hashCode() { return a.hashCode(); } \
        static Object id(Object x) { return x; } \
        int f(C c, String t) { \
            id(c); id(t); id(a); id(new C[1]); \
            c.toString(); c.equals(t); a.clone(); o.hashCode(); \
            Object p = f(c, t) > 1 ? t : a; p = p == null ? c : o; \
            o += t; t += c; t = t + a + c + 'x'; \
            switch (t) { case \"b\": return 1; default: } \
            for (int i = 0; i < a.length; i++) { if (t == s) { break; } } \
            return a[0]; } }";
    assert!(compile_with(source, failing()).is_ok());
    for refused in [
        "int f() { return Object.x; }",
        "void f() { Object.toString(); }",
    ] {
        let result = compile_with(&format!("class C {{ {refused} }}"), failing());
        assert!(matches!(result, Err(CompileError::Source(_))), "{refused}");
    }
    for reading in [
        "Math m;",
        "int f(String s) { return s.length(); }",
        "Object f() { return new String(); }",
    ] {
        let result = compile_with(&format!("class C {{ {reading} }}"), failing());
        assert!(matches!(result, Err(CompileError::Library(_))), "{reading}");
    }
}

#[test]
fn threads_share_a_library() {
    let programs = [
        "class C { int f() { return Math.max(1, 2); } }",
        "class C { long f() { return System.nanoTime(); } }",
        "class C { int f(StringBuilder s) { return s.append(1).length(); } }",
        "class C { void f(Exception e) { throwAway(new RuntimeException()); } void throwAway(Exception e) {} }",
        "class C { void f() { System.out.println(Integer.MAX_VALUE); } }",
        "class C { boolean f(String s) { return s.contentEquals(s); } }",
    ];
    // From an equal image at another path.
    let expected = programs.map(|program| compile_with(program, standard()));
    assert!(expected.iter().all(Result::is_ok));
    let image = ImageFile::new(&Tables::new(&resources(&standard_classes())).encode());
    let absent = image.0.with_extension("absent");
    let missing = compile_with(programs[0], &Library::new(&absent));
    assert!(matches!(missing, Err(CompileError::Library(_))));
    for round in 0..50 {
        // The threads also compete for the first use, which opens the image.
        let library = Library::new(&image.0);
        let broken = Library::new(&absent);
        let start = Barrier::new(2 * programs.len());
        std::thread::scope(|scope| {
            for thread in 0..2 * programs.len() {
                let (library, broken, start) = (&library, &broken, &start);
                let (expected, missing) = (&expected, &missing);
                scope.spawn(move || {
                    start.wait();
                    for step in 0..programs.len() {
                        let index = (thread + step * (1 + round % 2)) % programs.len();
                        assert_eq!(compile_with(programs[index], library), expected[index]);
                    }
                    assert_eq!(&compile_with(programs[0], broken), missing);
                });
            }
        });
    }
}

#[test]
fn access_follows_exports_and_enclosing_classes() {
    let member = |flags: u16, inner_flags: u16, outer: Option<&str>, name: &str| {
        ClassSpec::new(flags, name).inner(inner_flags, name, outer, Some("Member"))
    };
    let top = |flags: u16, name: &str| ClassSpec::new(flags, name);
    let library = library_of(&[
        top(PUBLIC, "java/lang/Open"),
        top(0, "java/lang/Closed"),
        top(PUBLIC, "named/Open"),
        top(PUBLIC, "hidden/Open"),
        member(
            PUBLIC,
            PUBLIC,
            Some("java/lang/Open"),
            "java/lang/Open$Public",
        ),
        member(
            PUBLIC,
            PROTECTED,
            Some("java/lang/Open"),
            "java/lang/Open$Protected",
        ),
        member(0, PRIVATE, Some("java/lang/Open"), "java/lang/Open$Private"),
        member(
            PUBLIC,
            PUBLIC,
            Some("java/lang/Closed"),
            "java/lang/Closed$Public",
        ),
        member(PUBLIC, PUBLIC, None, "java/lang/Open$1Local"),
        member(PUBLIC, PUBLIC, Some("java/lang/Loop"), "java/lang/Loop"),
    ]);
    for (class, expected) in [
        ("java/lang/Open", true),
        ("java/lang/Closed", false),
        ("named/Open", false),
        ("hidden/Open", false),
        ("java/lang/Open$Public", true),
        ("java/lang/Open$Protected", false),
        ("java/lang/Open$Private", false),
        ("java/lang/Closed$Public", false),
        ("java/lang/Open$1Local", false),
    ] {
        assert_eq!(library.is_accessible(class), Ok(expected), "{class}");
    }
    assert!(library.is_accessible("java/lang/Loop").is_err());
    assert_eq!(library.has_implicit_import("Open"), Ok(true));
    for name in ["Closed", "Open$Public", "Absent"] {
        assert_eq!(library.has_implicit_import(name), Ok(false), "{name}");
    }
}

#[test]
fn a_class_is_found_in_the_module_of_its_package() {
    let library = standard();
    for (class, is_visible) in [
        ("java/util/Date", true),
        ("java/util/logging/Level", true),
        ("logging/internal/Secret", false),
        ("request/Vector", false),
        ("hidden/Stream", false),
    ] {
        let found = library.find(class).unwrap().unwrap();
        assert_eq!(library.is_visible_package(found.package()), Ok(is_visible));
        assert_eq!(library.is_accessible(class), Ok(is_visible), "{class}");
    }
    // Only packages are below the first two.
    for package in ["java", "logging", "java/none", "none", ""] {
        assert_eq!(library.is_visible_package(package), Ok(false), "{package}");
    }
    for class in ["Date", "java/Date", "none/Date", "java/util/logging/Date"] {
        assert_eq!(library.find(class), Ok(None), "{class}");
    }
}

#[test]
fn a_malformed_package_is_a_library_failure() {
    let with_modules = |content: &dyn Fn(Vec<u8>) -> Vec<u8>, modules: &[(bool, &str)]| {
        let mut files = resources(&[sample()]);
        let package = Resource::package("java.lang", modules);
        let last = files.len() - 1;
        files[last] = package.with_content(content(package.content.clone()));
        library_of_image(&Tables::new(&files).encode())
    };
    let same = |content| content;
    let base = (false, "java.base");
    // The modules with only packages below the package do not count.
    let library = with_modules(&same, &[(true, "java.logging"), base, (true, "on.request")]);
    assert!(library.find("java/lang/Sample").unwrap().is_some());
    let library = with_modules(&same, &[(true, "java.base")]);
    assert_eq!(library.find("java/lang/Sample"), Ok(None));

    let malformed = "the list of its modules is malformed";
    let cut = |len: usize| move |content: Vec<u8>| content[..len].to_vec();
    let far = |content: Vec<u8>| [&content[..4], &[0xff; 4]].concat();
    for (library, reason) in [
        (with_modules(&same, &[]), malformed),
        (with_modules(&cut(7), &[base]), malformed),
        (with_modules(&cut(12), &[base, base]), malformed),
        (
            with_modules(&same, &[base, (false, "java.logging")]),
            "more than one module has classes in it",
        ),
        (
            with_modules(&far, &[base]),
            "the image has a wrong offset in its index",
        ),
    ] {
        let expected = format!("package java/lang: {reason}");
        let error = library.is_visible_package("java/lang").unwrap_err();
        assert_eq!(error.reason, expected);
        assert_eq!(
            failure(&library, "java/lang/Sample"),
            format!("java/lang/Sample: {expected}")
        );
    }
    // A package of a module without a descriptor.
    let files: Vec<_> = resources(&[ClassSpec::new(PUBLIC, "java/util/logging/Level")])
        .into_iter()
        .enumerate()
        .filter(|&(index, _)| index != 2)
        .map(|(_, file)| file)
        .collect();
    let library = library_of_image(&Tables::new(&files).encode());
    assert_eq!(
        library
            .is_visible_package("java/util/logging")
            .unwrap_err()
            .reason,
        "the image has no module java.logging"
    );
}

#[test]
fn the_methods_of_object_are_compared_with_its_class_file() {
    let object = || {
        ClassSpec::new(PUBLIC, "java/lang/Object")
            .method(PUBLIC, "<init>", "()V")
            .method(PUBLIC, "toString", "()Ljava/lang/String;")
            .method(PUBLIC, "equals", "(Ljava/lang/Object;)Z")
            .method(PUBLIC, "hashCode", "()I")
            .method(PUBLIC | FINAL, "getClass", "()Ljava/lang/Class;")
            .signed("()Ljava/lang/Class<*>;")
            .method(PUBLIC | FINAL, "notify", "()V")
            .method(PUBLIC | FINAL, "notifyAll", "()V")
            .method(PRIVATE, "internal", "()V")
    };
    let waiting = |class: ClassSpec, descriptor: &str| {
        let class = class.method(PUBLIC | FINAL, "wait", descriptor);
        class.throws(&["java/lang/InterruptedException"])
    };
    let copying = |class: ClassSpec| {
        let class = class.method(PROTECTED, "clone", "()Ljava/lang/Object;");
        class.throws(&["java/lang/Exception"])
    };
    let ending = |class: ClassSpec, flags: u16, exceptions: &[&str]| {
        class.method(flags, "finalize", "()V").throws(exceptions)
    };
    let waits = |class| waiting(waiting(waiting(class, "()V"), "(J)V"), "(JI)V");
    let rest = |class| ending(copying(class), PROTECTED, &["java/lang/Throwable"]);
    for (class, expected) in [
        (rest(waits(object())), None),
        (
            rest(waiting(waiting(object(), "()V"), "(J)V")),
            Some("wait is not declared"),
        ),
        (
            rest(waits(object())).method(PUBLIC, "isNew", "()Z"),
            Some("isNew is unknown"),
        ),
        (
            ending(copying(waits(object())), PUBLIC, &["java/lang/Throwable"]),
            Some("finalize is declared differently"),
        ),
        (
            ending(copying(waits(object())), PROTECTED, &["java/lang/Error"]),
            Some("finalize is declared differently"),
        ),
        (
            ending(
                copying(waits(object())),
                PROTECTED | STATIC,
                &["java/lang/Throwable"],
            ),
            Some("finalize is declared differently"),
        ),
        (
            rest(waits(ClassSpec::new(PUBLIC, "java/lang/Object").method(
                PUBLIC,
                "toString",
                "()Ljava/lang/Object;",
            ))),
            Some("toString is declared differently"),
        ),
    ] {
        let mut classes = standard_classes();
        classes.push(class);
        let difference = crate::sema::object_difference(&library_of(&classes)).unwrap();
        assert_eq!(difference.as_deref(), expected);
    }
}
