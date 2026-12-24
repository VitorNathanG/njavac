//! Which members of a class some code can use (JLS 25 §6.6).

use super::{
    ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC, ClassFileRecord, Origin, Supertype,
};

/// How code selects a member.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Selection {
    /// By a simple name, the name of a class, or `super`, through a value of the class of
    /// the code or of a subclass, or with `super(...)`.
    Own,
    /// Through a value of any other type, or with `new`.
    Other,
}

/// The place of the code that uses a member.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Access<'a> {
    /// The package with slashes, empty for the unnamed one.
    pub(crate) package: &'a str,
    /// The binary name of the class whose body has the code.
    pub(crate) class: Option<&'a str>,
    /// This class and its supertypes, or nothing if it has no supertype other than
    /// `Object`.
    pub(crate) supertypes: &'a [Supertype],
    pub(crate) selection: Selection,
}

impl<'a> Access<'a> {
    /// The access of code outside the bodies of the classes of `package`.
    pub(crate) fn outside(package: &'a str) -> Self {
        Self {
            package,
            class: None,
            supertypes: &[],
            selection: Selection::Own,
        }
    }

    /// The same place, where a member is selected in another way.
    pub(crate) fn with(self, selection: Selection) -> Self {
        Self { selection, ..self }
    }

    /// Whether the code can use a field, method, or constructor with `flags` that `class`
    /// declares, if the selected class has it.
    pub(crate) fn permits(self, class: &ClassFileRecord, flags: u16) -> bool {
        if flags & ACC_PRIVATE != 0 {
            return self.class == Some(&class.name);
        }
        let is_selectable = self.selection == Selection::Own || flags & ACC_STATIC != 0;
        self.permits_inherited(class, &class.name, flags, is_selectable)
    }

    /// Whether the code can use a member class with `flags` that `outer` declares, which
    /// needs no object. `class` is its record or that of `outer`.
    pub(crate) fn permits_class(self, class: &ClassFileRecord, outer: &str, flags: u16) -> bool {
        flags & ACC_PRIVATE == 0 && self.permits_inherited(class, outer, flags, true)
    }

    fn permits_inherited(
        self,
        class: &ClassFileRecord,
        owner: &str,
        flags: u16,
        is_selectable: bool,
    ) -> bool {
        flags & ACC_PUBLIC != 0
            || class.origin != Origin::Jdk && class.package() == self.package
            || flags & ACC_PROTECTED != 0 && is_selectable && self.is_subclass_of(owner)
    }

    /// Whether the code is in the body of a class with the supertype `name`.
    pub(crate) fn is_subclass_of(self, name: &str) -> bool {
        self.supertypes.iter().any(|it| it.record.name == name)
    }
}
