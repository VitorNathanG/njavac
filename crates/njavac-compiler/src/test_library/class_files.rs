//! Directories with class files, for tests with a class path.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::{
    ABSTRACT, ClassSpec, FINAL, INTERFACE, PRIVATE, PROTECTED, PUBLIC, STATIC, SYNTHETIC, Tables,
    VARARGS, library_of_image, resources, standard_classes,
};
use crate::library::Library;

/// A directory with subdirectories for class paths, deleted when dropped.
pub(crate) struct Root(pub(crate) PathBuf);

impl Root {
    pub(crate) fn new() -> Self {
        static SERIAL: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "njavac-test-class-path-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    /// Write a file, for a class `p/C` in the directory `d` to `d/p/C.class`.
    pub(crate) fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        path
    }

    pub(crate) fn with(classes: &[ClassSpec]) -> Self {
        let root = Self::new();
        for class in classes {
            root.write(&format!("d/{}.class", class.name), &class.encode());
        }
        root
    }

    pub(crate) fn library(&self, directories: &[&str]) -> Library {
        let directories = directories.iter().map(|it| self.0.join(it)).collect();
        jdk().with_class_path(directories)
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The standard library with a class in a hidden and in an unresolved package.
pub(crate) fn jdk() -> Library {
    let mut classes = standard_classes();
    classes.push(ClassSpec::new(PUBLIC, "request/Other"));
    for name in ["logging/internal/Other", "logging/internal/Other$In"] {
        classes.push(ClassSpec::new(PUBLIC, name).inner(
            PUBLIC | STATIC,
            "logging/internal/Other$In",
            Some("logging/internal/Other"),
            Some("In"),
        ));
    }
    // Both have code, but only one has an initializer, of which the JVM ignores the other flags.
    let interface =
        |name: &str| ClassSpec::new(PUBLIC | INTERFACE | ABSTRACT, name).method(PUBLIC, "d", "()V");
    classes.push(interface("java/util/Quiet"));
    classes.push(interface("java/util/Loud").method(STATIC | SYNTHETIC, "<clinit>", "()V"));
    library_of_image(&Tables::new(&resources(&classes)).encode())
}

/// Add the entry for the class `name` that `outer` declares.
pub(crate) fn nest_in(outer: &str, class: ClassSpec, flags: u16, name: &str) -> ClassSpec {
    class.inner(flags, &format!("{outer}${name}"), Some(outer), Some(name))
}

/// A class path from lines such as these, where `-` is `Object`, the types after `=` are
/// signatures, and a class with `$` in its name is a member class, which the class before it
/// declares. Its constructor takes the enclosing instance unless it is `static`. A class or method
/// is `public` unless it is `package`, and a method can be `private` or `protected`. A method has a
/// body unless it is `abstract`. A class can be `abstract` or `final`. `bridge` makes a method
/// synthetic, and it calls the method with the descriptor after `>`. A field has its descriptor
/// after its name. It is `public` unless it is `protected`, and can be `final` or `static`. `{O}`,
/// `{C}`, `{S}`, and `{I}` stand for `Object`, `CharSequence`, `String`, and `Integer`:
///
/// ```text
/// class D : Outer$In I = LOuter<{S}>.In;LI;
///   field v {O} = TE;
///   varargs m([{O})V = ([TE;)V
///   run()V throws java/lang/Exception,java/lang/Error = ()V^TE;^Ljava/lang/Error;
/// ```
pub(crate) fn class_path(text: &str) -> (Root, Library) {
    let text = text
        .replace("{O}", "Ljava/lang/Object;")
        .replace("{C}", "Ljava/lang/CharSequence;")
        .replace("{S}", "Ljava/lang/String;")
        .replace("{I}", "Ljava/lang/Integer;");
    let mut classes: Vec<ClassSpec> = Vec::new();
    for line in text.lines().map(str::trim).filter(|it| !it.is_empty()) {
        let (line, signature) = match line.split_once(" = ") {
            Some((line, signature)) => (line, Some(signature)),
            None => (line, None),
        };
        let (line, called) = match line.split_once(" > ") {
            Some((line, called)) => (line, Some(called)),
            None => (line, None),
        };
        let (line, thrown) = match line.split_once(" throws ") {
            Some((line, thrown)) => (line, Some(thrown)),
            None => (line, None),
        };
        let words: Vec<&str> = line.split(' ').collect();
        if let Some(at) = words
            .iter()
            .position(|it| ["class", "interface"].contains(it))
        {
            let name = words[at + 1];
            let mut flags = match words[..at] {
                [] | ["static"] => PUBLIC,
                ["package"] => 0,
                ["abstract"] => PUBLIC | ABSTRACT,
                ["final"] if words[at] == "class" => PUBLIC | FINAL,
                _ => panic!("{line}"),
            };
            if words[at] == "interface" {
                flags |= INTERFACE | ABSTRACT;
            }
            assert!(
                classes.iter().all(|it| it.name != name),
                "two classes {name}"
            );
            let mut spec = ClassSpec::new(flags, name);
            if let Some((outer, simple)) = name.rsplit_once('$') {
                let is_static = words[0] == "static";
                let flags = flags & PUBLIC | if is_static { STATIC } else { 0 };
                spec = nest_in(outer, spec, flags, simple);
                if let Some(at) = classes.iter().position(|it| it.name == outer) {
                    let declaring = classes.remove(at);
                    classes.insert(at, nest_in(outer, declaring, flags, simple));
                }
            }
            assert!(matches!(words.get(at + 2), None | Some(&":")), "{line}");
            if let Some((superclass, interfaces)) = words.get(at + 3..).and_then(<[_]>::split_first)
            {
                if *superclass != "-" {
                    spec = spec.extends(superclass);
                }
                spec = spec.implements(interfaces);
            }
            if let Some(signature) = signature {
                spec = spec.signed(signature);
            }
            if words[at] == "class" {
                let enclosing = name.rsplit_once('$').filter(|_| words[0] != "static");
                let parameter = enclosing.map(|(outer, _)| format!("L{outer};"));
                let descriptor = format!("({})V", parameter.unwrap_or_default());
                spec = spec.method(PUBLIC, "<init>", &descriptor);
            }
            classes.push(spec);
        } else if let [modifiers @ .., "field", name, descriptor] = &words[..] {
            let is_protected = modifiers.contains(&"protected");
            let mut flags = if is_protected { PROTECTED } else { PUBLIC };
            for modifier in modifiers {
                flags |= match *modifier {
                    "protected" => 0,
                    "final" => FINAL,
                    "static" => STATIC,
                    other => panic!("{other}"),
                };
            }
            let mut spec = classes.pop().unwrap().field(flags, name, descriptor);
            if let Some(signature) = signature {
                spec = spec.signed(signature);
            }
            classes.push(spec);
        } else {
            let (method, modifiers) = words.split_last().unwrap();
            let has_access = |it: &&str| matches!(*it, "package" | "private" | "protected");
            let is_public = !modifiers.iter().any(has_access);
            let mut flags = if is_public { PUBLIC } else { 0 };
            for modifier in modifiers {
                flags |= match *modifier {
                    "private" => PRIVATE,
                    "protected" => PROTECTED,
                    "static" => STATIC,
                    "abstract" => ABSTRACT,
                    "varargs" => VARARGS,
                    "bridge" => SYNTHETIC,
                    "package" => 0,
                    other => panic!("{other}"),
                };
            }
            let (name, _) = method.split_once('(').unwrap();
            let mut spec = classes.pop().unwrap();
            spec = spec.method(flags, name, &method[name.len()..]);
            if let Some(signature) = signature {
                spec = spec.signed(signature);
            }
            if let Some(thrown) = thrown {
                spec = spec.throws(&thrown.split(',').collect::<Vec<_>>());
            }
            if let Some(called) = called {
                spec = spec.passes_on(called);
            }
            classes.push(spec);
        }
    }
    let root = Root::with(&classes);
    let library = root.library(&["d"]);
    (root, library)
}

/// The descriptor of the type with the signature `signature`, or the erasure of a type as the source
/// has it.
pub(crate) fn erased(signature: &str) -> String {
    let mut depth = 0;
    let mut erased = String::new();
    for it in signature.replace(">.", ">$").chars() {
        match it {
            '<' => depth += 1,
            '>' => depth -= 1,
            _ if depth == 0 => erased.push(it),
            _ => {}
        }
    }
    erased
}
