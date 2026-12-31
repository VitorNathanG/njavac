//! The local variables around local and anonymous classes: those that the code of a class can
//! name, and those whose values its objects keep (JLS 25 §6.5.6.1, §8.1.3).

use std::collections::BTreeSet;

use super::locals::{LocalId, Locals};
use crate::ast::{Class, Name};
use crate::diagnostic::{CompileError, Diagnostic, SemaError};
use crate::fxhash::FxHashMap;
use crate::source_type::{ClassId, SourceType};
use crate::span::Span;
use crate::types::{ClassTable, CodeContext, SurroundingClass, Type};

/// The variables of the enclosing code that are in scope at a local or anonymous class.
pub(super) struct Environment<'a> {
    pub(super) class: ClassId,
    pub(super) variables: FxHashMap<String, LocalId>,
    /// That of the innermost local or anonymous class around the declaration.
    pub(super) parent: Option<&'a Environment<'a>>,
    /// Present for an anonymous class.
    pub(super) creation: Option<&'a AnonymousCreation<'a>>,
}

/// What the expression that declares an anonymous class decides about its constructor (JLS 25
/// §15.9.5.1).
pub(super) struct AnonymousCreation<'a> {
    /// The name of the type before the body.
    pub(super) name: &'a Name,
    /// The parameters of the superclass constructor, which that of the class has too.
    pub(super) params: Vec<SourceType>,
    /// The parameters in the declaration of the superclass constructor.
    pub(super) super_params: Vec<Type>,
    /// Whether the constructor takes the enclosing instance for the superclass before `params`.
    pub(super) has_qualifier: bool,
}

/// A use of a variable in the body of `class`, which is inside the class of the variable.
struct Use {
    variable: LocalId,
    class: ClassId,
}

/// A constructor call in the body of `user`, with `new` or from a subclass.
struct Creation {
    user: ClassId,
    /// Whether the member with the call is static.
    is_static: bool,
    created: ClassId,
    span: Span,
}

/// A variable whose value the objects of a class keep.
pub(crate) struct CapturedVariable {
    pub(crate) id: LocalId,
    pub(crate) ty: Type,
    /// The name of the synthetic field with the value.
    pub(crate) field: String,
}

/// What the analyzed bodies do with variables of enclosing code.
#[derive(Default)]
pub(super) struct Captures {
    uses: Vec<Use>,
    creations: Vec<Creation>,
}

impl Captures {
    pub(super) fn add_use(&mut self, variable: LocalId, class: ClassId) {
        self.uses.push(Use { variable, class });
    }

    /// Record that `user` calls a constructor of `created`, if it can take captured values.
    pub(super) fn add_creation(
        &mut self,
        classes: &ClassTable<'_>,
        (user, is_static): (ClassId, bool),
        created: ClassId,
        span: Span,
    ) {
        let analyzed_with = classes.unit_of_analysis(created);
        if classes.local_scope(analyzed_with).is_some() {
            self.creations.push(Creation {
                user,
                is_static,
                created,
                span,
            });
        }
    }

    /// The variables that each class captures: those that its body uses, and those that the
    /// classes capture that its body creates or extends. Constant variables do not count.
    pub(super) fn captured(
        &self,
        classes: &ClassTable<'_>,
        source_classes: &[Class],
        locals: &Locals,
    ) -> Result<Vec<BTreeSet<LocalId>>, CompileError> {
        let mut captured = vec![BTreeSet::new(); source_classes.len()];
        // Whether something is new.
        let capture = |captured: &mut Vec<BTreeSet<LocalId>>, id: LocalId, user| {
            let mut is_new = false;
            for class in keeping_classes(classes, user, locals[id].class) {
                is_new |= captured[class.index()].insert(id);
            }
            is_new
        };
        for it in &self.uses {
            if locals[it.variable].constant.is_none() {
                capture(&mut captured, it.variable, it.class);
            }
        }
        let mut is_complete = false;
        while !is_complete {
            is_complete = true;
            for creation in &self.creations {
                for id in captured[creation.created.index()].clone() {
                    is_complete &= !capture(&mut captured, id, creation.user);
                }
            }
        }
        for creation in &self.creations {
            for &id in &captured[creation.created.index()] {
                if !has_value(classes, creation, locals[id].class) {
                    let error = missing_value(classes, creation, &locals[id].name);
                    let unit = source_classes[creation.user.index()].unit;
                    return Err(SemaError::from(error).in_unit(unit));
                }
            }
        }
        Ok(captured)
    }
}

/// The classes whose objects keep a variable of `declaring` for code of `user`: that class and
/// those around it, inside `declaring`, up to and including the first one whose objects cannot use
/// what the code around the class can.
fn keeping_classes(
    classes: &ClassTable<'_>,
    user: ClassId,
    declaring: ClassId,
) -> impl Iterator<Item = ClassId> {
    let around = classes.around(SurroundingClass::new(user, CodeContext::Instance));
    let keeping = around.take_while(|it| it.context != CodeContext::Static);
    keeping
        .map(|it| it.class)
        .take_while(move |&it| it != declaring)
}

/// Whether the code of `creation` has the value of a variable of `declaring`: as a local variable,
/// or in an object of its class, which gets it from the code that creates it.
fn has_value(classes: &ClassTable<'_>, creation: &Creation, declaring: ClassId) -> bool {
    let mut keeping = keeping_classes(classes, creation.user, declaring).peekable();
    if keeping.peek().is_some() && creation.is_static {
        return false;
    }
    // An interface has no objects of its own that could keep the value.
    keeping.all(|class| !classes.is_interface(class))
}

fn missing_value(classes: &ClassTable<'_>, creation: &Creation, variable: &str) -> Diagnostic {
    let message = format!(
        "calling a constructor of `{}` in code that does not have the value of the variable `{variable}`, which the class uses, is unsupported",
        classes.source_name(creation.created),
    );
    Diagnostic::unsupported_semantic(creation.span, message)
}
