//! The synthetic methods through which code of a nested class uses members that only a class
//! around it can use. The nest gives access only to `private` members (JVMS 25 §5.4.4).

use super::{FieldAccess, LibraryField, ResolvedCall, ResolvedInvocation, ResolvedVar};
use crate::ast::ExprId;
use crate::fxhash::{FxHashMap, FxHashSet};
use crate::library::LibraryError;
use crate::source_type::{ClassId, ClassType};
use crate::types::{ClassTable, Type};

use super::subtyping::is_class_subtype;

/// The start of the name of each accessor. A number follows.
pub(super) const NAME_PREFIX: &str = "access$";

/// Index of an accessor in [`Accessors`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct AccessorId(u32);

/// A method of a class that performs one operation on one member, for the classes in its body.
pub(crate) struct Accessor {
    host: ClassId,
    /// The accessor itself, a method of its host.
    pub(crate) method: ResolvedInvocation,
    /// Whether the member is static, and with it the accessor.
    pub(crate) is_static: bool,
    /// The subclass of the host to which `this` is cast, because the use names the member as
    /// one of this class (JLS 25 §13.1).
    pub(crate) cast: Option<ClassType>,
    pub(crate) operation: AccessorOperation,
}

pub(crate) enum AccessorOperation {
    /// Return the value of a field.
    Read(ResolvedVar),
    /// Store the parameter in a field.
    Write(ResolvedVar),
    /// Call a method with the parameters. `is_super` tells whether the class of the object does
    /// not choose the method.
    Call {
        method: ResolvedInvocation,
        is_super: bool,
    },
}

/// Index of a use of a field through accessors in [`Accessors`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct AccessedFieldId(u32);

/// A use of a field through accessors.
pub(crate) struct AccessedField {
    /// The name or member selection.
    pub(crate) expr: ExprId,
    /// What the expression denotes.
    pub(crate) variable: ResolvedVar,
    pub(crate) read: Option<AccessorId>,
    pub(crate) write: Option<AccessorId>,
}

/// What a use of a field does with it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum FieldUse {
    Read,
    /// `=`
    Assign,
    /// Another assignment operator, `++`, or `--`, which reads the field, too.
    Update,
}

/// The kind of [`AccessorOperation`].
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum OperationKind {
    Read,
    Write,
    Call,
    SuperCall,
}

/// What tells apart the accessors of a program.
#[derive(PartialEq, Eq, Hash)]
struct Key {
    host: ClassId,
    kind: OperationKind,
    /// The class that the reference to the member names.
    owner: ClassType,
    member: String,
    /// That of a method. A class has one field of a name.
    descriptor: String,
}

/// The accessors of a program and the uses of fields through them.
#[derive(Default)]
pub(super) struct Accessors {
    accessors: Vec<Accessor>,
    by_key: FxHashMap<Key, AccessorId>,
    fields: Vec<AccessedField>,
}

/// The facts of a field that its accessors need.
pub(super) struct AccessedMember<'a> {
    pub(super) variable: ResolvedVar,
    pub(super) owner: ClassType,
    pub(super) name: &'a str,
    pub(super) ty: Type,
    pub(super) is_static: bool,
}

impl<'a> AccessedMember<'a> {
    pub(super) fn of_library(field: &'a LibraryField, variable: ResolvedVar) -> Self {
        Self {
            variable,
            owner: field.owner,
            name: &field.name,
            ty: field.ty,
            is_static: field.is_static,
        }
    }
}

impl Accessors {
    pub(super) fn is_empty(&self) -> bool {
        self.accessors.is_empty()
    }

    pub(super) fn accessor(&self, id: AccessorId) -> &Accessor {
        &self.accessors[id.0 as usize]
    }

    pub(super) fn field(&self, id: AccessedFieldId) -> &AccessedField {
        &self.fields[id.0 as usize]
    }

    /// Record that `expr` uses `field` through accessors of `host`.
    pub(super) fn add_field_use(
        &mut self,
        classes: &ClassTable<'_>,
        host: ClassId,
        expr: ExprId,
        field: &AccessedMember<'_>,
        usage: FieldUse,
    ) -> Result<AccessedFieldId, LibraryError> {
        let read = match usage {
            FieldUse::Read | FieldUse::Update => {
                Some(self.field_accessor(classes, host, field, OperationKind::Read)?)
            }
            FieldUse::Assign => None,
        };
        let write = match usage {
            FieldUse::Assign | FieldUse::Update => {
                Some(self.field_accessor(classes, host, field, OperationKind::Write)?)
            }
            FieldUse::Read => None,
        };
        let id = AccessedFieldId(index(self.fields.len()));
        self.fields.push(AccessedField {
            expr,
            variable: field.variable,
            read,
            write,
        });
        Ok(id)
    }

    fn field_accessor(
        &mut self,
        classes: &ClassTable<'_>,
        host: ClassId,
        field: &AccessedMember<'_>,
        kind: OperationKind,
    ) -> Result<AccessorId, LibraryError> {
        let key = Key {
            host,
            kind,
            owner: field.owner,
            member: field.name.to_owned(),
            descriptor: String::new(),
        };
        let variable = field.variable;
        let (params, result, operation) = if kind == OperationKind::Read {
            (Vec::new(), field.ty, AccessorOperation::Read(variable))
        } else {
            let params = vec![field.ty];
            (params, Type::Void, AccessorOperation::Write(variable))
        };
        self.accessor_for(classes, key, params, result, field.is_static, operation)
    }

    /// The accessor of `host` that performs `call`.
    pub(super) fn call_accessor(
        &mut self,
        classes: &ClassTable<'_>,
        host: ClassId,
        call: &ResolvedCall,
        is_static: bool,
        is_super: bool,
    ) -> Result<AccessorId, LibraryError> {
        let method = call.invocation();
        let key = Key {
            host,
            kind: if is_super {
                OperationKind::SuperCall
            } else {
                OperationKind::Call
            },
            owner: method.owner(),
            member: method.member().to_owned(),
            descriptor: method.descriptor().to_owned(),
        };
        let params = method.parameter_types().to_vec();
        let operation = AccessorOperation::Call {
            method: method.clone(),
            is_super,
        };
        let result = method.return_type();
        self.accessor_for(classes, key, params, result, is_static, operation)
    }

    fn accessor_for(
        &mut self,
        classes: &ClassTable<'_>,
        key: Key,
        params: Vec<Type>,
        result: Type,
        is_static: bool,
        operation: AccessorOperation,
    ) -> Result<AccessorId, LibraryError> {
        if let Some(&known) = self.by_key.get(&key) {
            return Ok(known);
        }
        let host = ClassType::Source(key.host);
        let owner = key.owner;
        let is_cast = !is_static && owner != host && is_class_subtype(classes, owner, host)?;
        let id = AccessorId(index(self.accessors.len()));
        self.accessors.push(Accessor {
            host: key.host,
            method: ResolvedInvocation::new(classes, host, NAME_PREFIX, params, result),
            is_static,
            cast: is_cast.then_some(owner),
            operation,
        });
        self.by_key.insert(key, id);
        Ok(id)
    }

    /// Number the accessors of each class in the order of their first use, without the names in
    /// `taken`. Return those of each of the `class_count` classes.
    pub(super) fn name_methods(
        &mut self,
        class_count: usize,
        taken: &FxHashSet<String>,
    ) -> Vec<Vec<AccessorId>> {
        let mut by_host = vec![Vec::new(); class_count];
        let mut next = vec![0_u32; class_count];
        for (position, accessor) in self.accessors.iter_mut().enumerate() {
            let host = accessor.host.index();
            let name = loop {
                let name = format!("{NAME_PREFIX}{}", next[host]);
                next[host] += 1;
                if !taken.contains(&name) {
                    break name;
                }
            };
            accessor.method.member = name.into();
            by_host[host].push(AccessorId(index(position)));
        }
        by_host
    }
}

fn index(position: usize) -> u32 {
    u32::try_from(position).expect("a program has fewer uses of members")
}

impl FieldAccess {
    /// The class around the code whose instance is the object of the field.
    pub(super) fn enclosing_object(self) -> Option<ClassId> {
        match self {
            FieldAccess::Enclosing(class) | FieldAccess::EnclosingSuper(class) => Some(class),
            FieldAccess::Direct | FieldAccess::Expression | FieldAccess::Super => None,
        }
    }
}
