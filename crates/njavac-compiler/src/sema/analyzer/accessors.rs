//! The choice of the class whose accessor uses a member for the code of a class in its body
//! (JLS 25 §6.6.2.1, JVMS 25 §5.4.4).

use super::MethodAnalyzer;
use super::attribution::{Callee, CalleeKind, MethodCandidate};
use crate::ast::{ClassMember, ExprId, Name};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::library::{
    ACC_ABSTRACT, ACC_PROTECTED, ACC_STATIC, Access, ClassFileRecord, LibraryError, Origin,
    SERIALIZABLE, Supertype, is_supertype,
};
use crate::sema::accessor::FieldUse;
use crate::sema::member::FoundField;
use crate::sema::{FieldAccess, ResolvedCall, ResolvedVar};
use crate::source_type::{ClassId, ClassType, ClassUse, UpperType};
use crate::types::CodeContext;

impl<'c> MethodAnalyzer<'_, 'c, '_> {
    /// The class whose accessor uses `field` as a member of `class`, or nothing if the JVM
    /// permits the use in the code itself. The value of a constant variable needs no accessor.
    /// `permission` is that of the enclosing instance, if the object is one.
    pub(super) fn field_host(
        &self,
        class: ClassType,
        field: FoundField<'c>,
        name: &Name,
        access: FieldAccess,
        permission: Access<'c>,
    ) -> SemaResult<Option<ClassId>> {
        let members = self.class.sources.members;
        if permission.bodies.len() < 2
            || field.record().flags & ACC_PROTECTED == 0
            || members.is_constant(field)
        {
            return Ok(None);
        }
        let permission = match access.enclosing_object() {
            Some(object) if !field.is_static() => {
                let object = UpperType::erased(ClassType::Source(object));
                self.class.access_through(object)?
            }
            _ => permission,
        };
        let host = self.permitting_class(permission, |access| {
            let found = members.find_fields(ClassUse::erased(class), &name.text, access)?;
            Ok(found.usable.iter().any(|it| it.place() == field.place()))
        })?;
        if let Some(host) = host
            && field.is_static()
        {
            let callee = Callee {
                kind: CalleeKind::Field,
                name,
            };
            self.check_initialization(host, field.place().declaring(), callee)?;
        }
        Ok(host)
    }

    /// The class whose accessor calls `method` as a member of `class`, or nothing if the JVM
    /// permits the call in the code itself. `object` is the class of the enclosing instance that
    /// is the object, if it is one, and `access` is that of the call.
    #[inline(never)]
    pub(super) fn method_host(
        &self,
        class: ClassType,
        callee: Callee<'_>,
        method: &MethodCandidate<'c>,
        object: Option<ClassId>,
        access: Access<'c>,
    ) -> SemaResult<Option<ClassId>> {
        if access.bodies.len() < 2 || method.record().flags & ACC_PROTECTED == 0 {
            return Ok(None);
        }
        let access = match object {
            Some(object) => {
                let object = UpperType::erased(ClassType::Source(object));
                self.class.access_through(object)?
            }
            None => access,
        };
        let host = self.permitting_class(access, |access| {
            let members = self.class.sources.members;
            let found =
                members.find_methods(ClassUse::erased(class), &callee.name.text, None, access)?;
            Ok(found.usable.into_iter().any(|it| method.is_same_method(it)))
        })?;
        if let Some(host) = host
            && method.record().is_static()
        {
            self.check_initialization(host, method.place().declaring(), callee)?;
        }
        Ok(host)
    }

    /// The innermost class around the code for which `is_permitted` holds with the access that
    /// this class has on its own. Nothing if that is the class of the code.
    fn permitting_class(
        &self,
        access: Access<'c>,
        is_permitted: impl Fn(Access<'c>) -> SemaResult<bool>,
    ) -> SemaResult<Option<ClassId>> {
        let positions = (0..access.bodies.len()).rev();
        let around = self.scope.around().map(|it| it.class);
        for (class, position) in around.zip(positions) {
            if is_permitted(access.of_body(position))? {
                return Ok(Some(class).filter(|&it| it != self.class.this_class()));
            }
        }
        unreachable!("a class around the code permits the use of the member")
    }

    /// Record that `expr`, a field that was recorded, is used through accessors of `host`.
    pub(super) fn use_field_accessors(
        &mut self,
        host: ClassId,
        expr: ExprId,
        usage: FieldUse,
    ) -> SemaResult<()> {
        let classes = self.class.classes;
        let facts = &mut *self.expr_facts;
        let variable = facts.variables[expr.index()].expect("the field is recorded");
        let ResolvedVar::Field { field, .. } = variable else {
            unreachable!("the expression denotes a field")
        };
        let member = field.facts(self.class.fields, &facts.library_fields);
        let accessors = &mut facts.accessors;
        let id = accessors.add_field_use(classes, host, expr, variable, member, usage)?;
        facts.variables[expr.index()] = Some(ResolvedVar::Accessed(id));
        Ok(())
    }

    /// Let an accessor of `host`, if there is one, perform `call`.
    #[inline(never)]
    pub(super) fn through_accessor(
        &mut self,
        host: Option<ClassId>,
        mut call: ResolvedCall,
        is_static: bool,
        is_super: bool,
    ) -> SemaResult<ResolvedCall> {
        if let Some(host) = host {
            let classes = self.class.classes;
            let accessors = &mut self.expr_facts.accessors;
            let id = accessors.call_accessor(classes, host, &call, is_static, is_super)?;
            call.accessor = Some(id);
        }
        Ok(call)
    }

    /// Refuse the use of a static member of `declaring` through an accessor of `host`, which
    /// initializes `host`, if that is visible: the use of an inherited static member initializes
    /// only the class that declares it (JLS 25 §12.4.1).
    fn check_initialization(
        &self,
        host: ClassId,
        declaring: &ClassFileRecord,
        callee: Callee<'_>,
    ) -> SemaResult<()> {
        if self.runs_with_instance(host)? || !self.runs_other_initializer(host, declaring)? {
            return Ok(());
        }
        let message = format!(
            "the use of the static protected {callee} of another package is unsupported where it can initialize `{}`",
            self.class.classes.simple_name(host)
        );
        Err(Diagnostic::unsupported_semantic(callee.name.span, message).into())
    }

    /// Whether the code only runs with an instance of `host`, so after its initialization has
    /// begun. An object that is read from a stream can run its code earlier, and has no enclosing
    /// instance then. The arguments of a constructor call can be evaluated before the constructor
    /// checks the instance. Reflection can run other code of a local class at any time.
    fn runs_with_instance(&self, host: ClassId) -> SemaResult<bool> {
        if self.is_early() {
            return Ok(false);
        }
        for it in self.scope.around() {
            if it.class == host {
                return Ok(it.context == CodeContext::Instance);
            }
            if it.context == CodeContext::Instance && self.is_serializable(it.class)? {
                return Ok(false);
            }
        }
        Ok(false)
    }

    fn is_serializable(&self, class: ClassId) -> Result<bool, LibraryError> {
        let classes = self.class.classes;
        if !classes.has_supertypes(class) {
            return Ok(false);
        }
        let types = classes.supertypes(ClassType::Source(class))?;
        Ok(types.iter().any(|it| it.record.name == SERIALIZABLE))
    }

    /// Whether the initialization of `host` can run an initializer that the initialization of the
    /// class with the record `declaring` does not run (JVMS 25 §5.5).
    fn runs_other_initializer(
        &self,
        host: ClassId,
        declaring: &ClassFileRecord,
    ) -> SemaResult<bool> {
        let types = self.class.classes.supertypes(ClassType::Source(host))?;
        let declaring = Supertype::position_of(types, declaring);
        for (position, ty) in types.iter().enumerate() {
            let is_shared = position == declaring || is_supertype(types, position, declaring);
            if is_shared {
                continue;
            }
            if self.can_run_initializer(&ty.record) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether the initialization of a subclass can run an initializer of the class or interface
    /// with `record`. That of an interface runs if it has a method that is neither abstract nor
    /// static. A class of the class path can get one after the compilation (JLS 25 §13.4.25), and
    /// an interface can get one and such a method (§13.5.6, §13.5.7).
    fn can_run_initializer(&self, record: &ClassFileRecord) -> bool {
        if record.origin == Origin::ClassPath {
            return true;
        }
        let mut methods = record.jvm_methods();
        let has_code =
            !record.is_interface() || methods.any(|it| it.flags & (ACC_ABSTRACT | ACC_STATIC) == 0);
        has_code
            && match record.source_class() {
                Some(class) => self.has_initializer(class),
                None => record.methods().iter().any(|it| it.name == "<clinit>"),
            }
    }

    /// Whether the class file has an initializer. Even one that only stores literals is visible
    /// if the initialization of a superclass reads or writes the fields.
    fn has_initializer(&self, class: ClassId) -> bool {
        let fields = self.class.sources.members.of(class).fields.clone();
        let fields = self.class.fields.at(fields);
        let source = &self.class.sources.declarations[class.index()];
        let mut initialized = fields.filter(|it| it.is_static && it.init.is_some());
        let mut members = source.members.iter();
        source.has_assertion
            || members.any(|it| matches!(it, ClassMember::StaticInit(_)))
            || initialized.any(|it| it.constant_value().is_none())
    }

    /// The permission for a field of the type `object`, which `access` selects.
    pub(super) fn field_permission(
        &self,
        object: UpperType,
        access: FieldAccess,
    ) -> Result<Access<'c>, LibraryError> {
        let permission = self.scope.access;
        let is_super = matches!(access, FieldAccess::Super | FieldAccess::EnclosingSuper(_));
        // Only a subclass can use a field because of the selecting type.
        if is_super || !permission.is_in_subclass() {
            Ok(permission)
        } else {
            self.class.access_through(object)
        }
    }
}
