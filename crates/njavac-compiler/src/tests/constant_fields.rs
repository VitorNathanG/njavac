use super::units::compile;
use super::{DecodedFullClass, decode_full_class};
use crate::classfile::DecodedEntry;

/// The classes of the files, each with one top-level class, compiled in the order of `files`.
fn classes(files: &[&str]) -> Vec<DecodedFullClass> {
    let class_name = |source: &str| {
        let interface = source.split_once("interface ");
        let (_, rest) = interface.or(source.split_once("class ")).unwrap();
        rest.split_once(' ').unwrap().0.to_owned()
    };
    let names: Vec<String> = files.iter().map(|it| class_name(it) + ".java").collect();
    let files: Vec<_> = names
        .iter()
        .zip(files)
        .map(|(name, source)| (name.as_str(), *source))
        .collect();
    let units = compile(&files).unwrap_or_else(|error| panic!("{files:?}: {error:?}"));
    let classes = units.iter().flat_map(|it| &it.classes);
    classes.map(|it| decode_full_class(&it.bytes)).collect()
}

/// The fields with a `ConstantValue` attribute as `Class.field=value`, sorted. All are integers.
fn constants(files: &[&str]) -> Vec<String> {
    let mut names = Vec::new();
    for class in classes(files) {
        let fields = class.fields.iter();
        names.extend(fields.filter_map(|field| {
            let DecodedEntry::Integer(value) = class.pool.get(field.constant_value?) else {
                panic!("the constant of `{}` is no integer", field.name);
            };
            let value = value.cast_signed();
            Some(format!("{}.{}={value}", class.this_class, field.name))
        }));
    }
    names.sort();
    names
}

#[test]
fn the_constant_fields_do_not_depend_on_the_order_of_the_classes() {
    for (files, expected) in [
        // A cycle, and what depends on it.
        (
            [
                "class A { static final int X = B.X + 1, FREE = 1; }",
                "class B { static final int X = C.X; static final int USES = A.FREE; }",
                "class C { static final int X = A.X, AFTER = B.X + 1; }",
            ],
            &["A.FREE=1", "B.USES=1"][..],
        ),
        // A cycle through operands that are never evaluated.
        (
            [
                "class A { static final int X = true ? 1 : B.X; }",
                "class B { static final int X = A.X; static final boolean Z = true || C.Z; }",
                "class C { static final boolean Z = B.Z; static final int ONE = 1; }",
            ],
            &["C.ONE=1"][..],
        ),
        // A blank field that is assigned later, a call, and an object.
        (
            [
                "class A { static final int N = B.X + 1; static final String T = \"t\" + C.O; }",
                "class B { static final int X, Y = 4; static { X = 3; } static final int M = f();
                    static int f() { return 1; } }",
                "class C { static final Object O = \"o\"; static final Integer I = 5;
                    static int plain = 6; static final int P = plain; static final int Y = B.Y; }",
            ],
            &["B.Y=4", "C.Y=4"][..],
        ),
        // Fields of instances, by simple name and through `this`, and a member class.
        (
            [
                "class A { final int x = 1, y = x + 1; final int z = this.y; }",
                "class B { static final int K = C.In.K; static final int DIVIDED = 1 / 0; }",
                "class C { static class In { static final int K = LATE + 1; }
                    static final byte LATE = (byte) 200; static final int L = B.DIVIDED; }",
            ],
            &["A.x=1", "A.y=2", "B.K=-55", "C$In.K=-55", "C.LATE=-56"][..],
        ),
    ] {
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let files = order.map(|i| files[i]);
            assert_eq!(constants(&files), expected, "{files:?}");
        }
    }
}

/// An initializer that is no constant expression can use an accessor. It is analyzed with the
/// bodies of its class, so it gets its number there.
#[test]
fn accessors_do_not_depend_on_the_order_of_the_units() {
    let base = "package p; public class Base { protected static long s; \
                protected static int f() { return 1; } }";
    let user = "package q; class User extends p.Base { static class In { int m() { return f(); } } \
                static class Late { static final long K = s; } }";
    let reader = "package q; class Reader { static final long K = User.Late.K; }";
    for files in [[base, user, reader], [reader, user, base]] {
        let mut classes = classes(&files).into_iter();
        let user = classes.find(|it| it.this_class == "q/User").unwrap();
        let methods = user.methods.into_iter().map(|it| it.name + &it.descriptor);
        assert_eq!(
            methods.collect::<Vec<_>>(),
            ["<init>()V", "access$0()I", "access$1()J"],
            "{files:?}"
        );
    }
}
