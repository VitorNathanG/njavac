//! Which members of a class some code can use (JLS 25 §6.6).

use super::{
    ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC, ClassFileRecord, JAVA_LANG_OBJECT, Origin,
    Supertype,
};

/// How code selects a member.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Selection<'a> {
    /// By a simple name, the name of a class, `super`, or with `super(...)`.
    Own,
    /// Through a value of a class, given with its supertypes.
    Through(&'a [Supertype]),
    /// With `new`.
    New,
}

/// A class whose body contains some code.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Body<'a> {
    /// The binary name of the class.
    pub(crate) name: &'a str,
    /// The class and its supertypes, or nothing if it has no supertype other than `Object`.
    pub(crate) supertypes: &'a [Supertype],
    pub(crate) is_interface: bool,
}

/// The place of the code that uses a member.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Access<'a> {
    /// The package with slashes, empty for the unnamed one.
    pub(crate) package: &'a str,
    /// The classes whose bodies contain the code, each inside the one before it.
    pub(crate) bodies: &'a [Body<'a>],
    pub(crate) selection: Selection<'a>,
}

impl<'a> Access<'a> {
    /// The access of code outside the bodies of the classes of `package`.
    pub(crate) fn outside(package: &'a str) -> Self {
        Self {
            package,
            bodies: &[],
            selection: Selection::Own,
        }
    }

    /// The same place, where a member is selected in another way.
    pub(crate) fn with(self, selection: Selection<'a>) -> Self {
        Self { selection, ..self }
    }

    /// The access that the class at `position` of the bodies has on its own.
    pub(crate) fn of_body(self, position: usize) -> Self {
        Self {
            bodies: std::slice::from_ref(&self.bodies[position]),
            ..self
        }
    }

    /// Whether the code can use a field, method, or constructor with `flags` that `class`
    /// declares, if the selected class has it.
    pub(crate) fn permits(self, class: &ClassFileRecord, flags: u16) -> bool {
        if flags & ACC_PRIVATE != 0 {
            let innermost = self.bodies.last();
            return innermost.is_some_and(|it| it.name == class.name)
                || self.shares_nest(class.top_level.as_deref());
        }
        flags & ACC_PUBLIC != 0
            || class.origin != Origin::Jdk && class.package() == self.package
            || flags & ACC_PROTECTED != 0
                && self.bodies.iter().any(|body| {
                    body.has_supertype(&class.name)
                        && (flags & ACC_STATIC != 0 || self.selects_instance_of(body))
                })
    }

    /// Whether the code can use a member class with `flags` that `outer` declares, which
    /// needs no object. `top_level` is the class around `outer` if the source declares it.
    pub(crate) fn permits_class(
        self,
        origin: Origin,
        top_level: Option<&str>,
        outer: &str,
        flags: u16,
    ) -> bool {
        if flags & ACC_PRIVATE != 0 {
            return self.shares_nest(top_level);
        }
        let package = outer.rsplit_once('/').map_or("", |(package, _)| package);
        flags & ACC_PUBLIC != 0
            || origin != Origin::Jdk && package == self.package
            || flags & ACC_PROTECTED != 0 && self.is_subclass_of(outer)
    }

    /// Whether the code can use the `protected` methods of `Object` that a selected class has.
    pub(crate) fn permits_protected_of_object(self) -> bool {
        match self.selection {
            Selection::Own => true,
            Selection::Through(_) => {
                // An interface is no subclass of `Object`.
                let mut classes = self.bodies.iter().filter(|it| !it.is_interface);
                classes.any(|it| self.selects_instance_of(it))
            }
            Selection::New => false,
        }
    }

    /// Whether the code is in the body of a class with the supertype `name`.
    pub(crate) fn is_subclass_of(self, name: &str) -> bool {
        self.bodies.iter().any(|body| body.has_supertype(name))
    }

    /// Whether the code is in the body of a class with a supertype other than `Object`.
    pub(crate) fn is_in_subclass(self) -> bool {
        self.bodies.iter().any(|body| {
            let mut supertypes = body.supertypes.iter().skip(1);
            supertypes.any(|it| it.record.name != JAVA_LANG_OBJECT)
        })
    }

    /// Whether the selected member belongs to the class of `body` or a subclass of it (JLS 25
    /// §6.6.2.1).
    fn selects_instance_of(self, body: &Body<'_>) -> bool {
        match self.selection {
            Selection::Own => true,
            Selection::Through(types) => types.iter().any(|it| it.record.name == body.name),
            Selection::New => false,
        }
    }

    /// Whether the code is in the body of the class `top_level` of the source.
    fn shares_nest(self, top_level: Option<&str>) -> bool {
        let outermost = self.bodies.first();
        outermost.is_some_and(|it| Some(it.name) == top_level)
    }
}

impl Body<'_> {
    fn has_supertype(&self, name: &str) -> bool {
        self.supertypes.iter().any(|it| it.record.name == name)
    }
}
