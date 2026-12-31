//! The parameters of methods and constructors in class files.

use crate::types::{ClassTable, Type};

/// Why the descriptor of a method or constructor has a parameter.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ParameterRole {
    /// The instance of the class around an inner class (JLS 25 §13.1).
    EnclosingInstance,
    /// The instance of the class around the superclass of an anonymous class, which the qualifier
    /// of the creation expression gives (JLS 25 §15.9.5.1).
    SuperclassQualifier,
    /// A parameter of the declaration, or one of an anonymous class for an argument.
    Declared,
    /// The value of a variable that the class captures.
    Captured,
}

/// The place of a parameter in a descriptor.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct ParameterIndex(usize);

/// The erased types of the parameters in the order of the descriptor, with their roles.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Parameters {
    types: Vec<Type>,
    /// The roles of the first parameters, before the declared ones.
    leading: &'static [ParameterRole],
    /// The number of the declared parameters. The captured variables follow them.
    declared: usize,
}

impl Parameters {
    pub(crate) const NONE: Self = Self {
        types: Vec::new(),
        leading: &[],
        declared: 0,
    };

    /// The parameters of a method, or of a constructor that takes no others.
    pub(crate) fn declared_only(types: Vec<Type>) -> Self {
        Self {
            leading: &[],
            declared: types.len(),
            types,
        }
    }

    /// The parameters of a constructor before the captured variables of its class are known.
    pub(super) fn of_constructor(
        enclosing: Option<Type>,
        qualifier: Option<Type>,
        declared: Vec<Type>,
    ) -> Self {
        let leading: &[ParameterRole] = match (enclosing.is_some(), qualifier.is_some()) {
            (false, false) => &[],
            (true, false) => &[ParameterRole::EnclosingInstance],
            (false, true) => &[ParameterRole::SuperclassQualifier],
            (true, true) => &[
                ParameterRole::EnclosingInstance,
                ParameterRole::SuperclassQualifier,
            ],
        };
        let count = declared.len();
        let types = if leading.is_empty() {
            declared
        } else {
            let leading = enclosing.into_iter().chain(qualifier);
            leading.chain(declared).collect()
        };
        Self {
            types,
            leading,
            declared: count,
        }
    }

    /// These parameters of a constructor and those for the variables that its class captures.
    pub(super) fn with_captured(&self, captured: impl Iterator<Item = Type>) -> Self {
        assert!(self.captured().is_empty());
        Self {
            types: self.types.iter().copied().chain(captured).collect(),
            leading: self.leading,
            declared: self.declared,
        }
    }

    /// All types, as the descriptor has them.
    pub(crate) fn types(&self) -> &[Type] {
        &self.types
    }

    pub(crate) fn declared(&self) -> &[Type] {
        &self.types[self.leading.len()..self.first_captured()]
    }

    pub(crate) fn captured(&self) -> &[Type] {
        &self.types[self.first_captured()..]
    }

    fn first_captured(&self) -> usize {
        self.leading.len() + self.declared
    }

    pub(crate) fn has(&self, role: ParameterRole) -> bool {
        self.first(role).is_some()
    }

    /// The first parameter with this role.
    pub(crate) fn first(&self, role: ParameterRole) -> Option<ParameterIndex> {
        self.with_role(role).next()
    }

    /// The parameters with this role in their order.
    pub(crate) fn with_role(&self, role: ParameterRole) -> impl Iterator<Item = ParameterIndex> {
        let roles = self.roles().enumerate();
        roles.filter_map(move |(index, it)| (it == role).then_some(ParameterIndex(index)))
    }

    /// The role of each parameter.
    pub(crate) fn roles(&self) -> impl Iterator<Item = ParameterRole> {
        let declared = std::iter::repeat_n(ParameterRole::Declared, self.declared);
        let captured = std::iter::repeat_n(ParameterRole::Captured, self.captured().len());
        self.leading.iter().copied().chain(declared).chain(captured)
    }

    pub(crate) fn ty(&self, parameter: ParameterIndex) -> Type {
        self.types[parameter.0]
    }

    /// The number of the slots for local variables that the parameters before `parameter` take.
    pub(crate) fn slots_before(&self, parameter: ParameterIndex) -> usize {
        slots(&self.types[..parameter.0])
    }

    /// The number of the slots for local variables that all parameters take.
    pub(crate) fn slots(&self) -> usize {
        slots(&self.types)
    }

    /// The descriptor of a method with these parameters and the result `return_type`.
    pub(super) fn descriptor(&self, classes: &ClassTable<'_>, return_type: Type) -> String {
        // Long enough for most descriptors.
        let mut descriptor = String::with_capacity(48);
        descriptor.push('(');
        for ty in &self.types {
            ty.write_descriptor(classes, &mut descriptor);
        }
        descriptor.push(')');
        return_type.write_descriptor(classes, &mut descriptor);
        descriptor
    }
}

fn slots(types: &[Type]) -> usize {
    types.iter().map(|it| usize::from(it.width())).sum()
}
