//! The synthetic methods through which code of a nested class uses members that only a class
//! around it can use. The nest gives access only to `private` members (JVMS 25 §5.4.4).

use super::{
    FieldAccess, FieldFacts, InvocationMode, MethodOwner, ResolvedCall, ResolvedInvocation,
    SelectedField,
};
use crate::fxhash::FxHashMap;
use crate::library::LibraryError;
use crate::source_type::{ClassId, ClassType};
use crate::types::{ClassTable, Type};

use super::subtyping::is_class_subtype;

/// Index of an accessor in [`Accessors`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct AccessorId(u32);

/// A method of a class that performs one operation on one member, for the classes in its body.
pub(crate) struct Accessor {
    /// The accessor itself, a method of its host.
    pub(crate) method: ResolvedInvocation,
    /// The subclass of the host to which `this` is cast, because the use names the member as
    /// one of this class (JLS 25 §13.1).
    pub(crate) cast: Option<ClassType>,
    pub(crate) operation: AccessorOperation,
}

pub(crate) enum AccessorOperation {
    /// Return the value of a field.
    Read(SelectedField),
    /// Store the parameter in a field.
    Write(SelectedField),
    /// Call a method with the parameters.
    Call(ResolvedInvocation),
}

/// How the class file uses a field that an expression denotes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FieldRoute {
    /// The code itself reads and writes the field.
    Direct,
    /// The value of the constant variable replaces the read.
    Constant,
    /// Accessors read and write the field, each only if the expression does so.
    Accessors {
        read: Option<AccessorId>,
        write: Option<AccessorId>,
    },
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
    Call(InvocationMode),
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

/// The accessors of a program.
#[derive(Default)]
pub(super) struct Accessors {
    accessors: Vec<Accessor>,
    by_key: FxHashMap<Key, AccessorId>,
    /// Those of each host, in the order of their first use.
    by_host: FxHashMap<ClassId, Vec<AccessorId>>,
}

impl Accessors {
    /// Remove and return the list of the accessors of `host`, in the order of their first use.
    pub(super) fn take_hosted(&mut self, host: ClassId) -> Vec<AccessorId> {
        self.by_host.remove(&host).unwrap_or_default()
    }

    pub(super) fn accessor(&self, id: AccessorId) -> &Accessor {
        &self.accessors[id.0 as usize]
    }

    /// The accessors of `host` for `usage` of `field`, which has `facts`.
    pub(super) fn field_accessors(
        &mut self,
        classes: &ClassTable<'_>,
        host: ClassId,
        field: SelectedField,
        facts: FieldFacts<'_>,
        usage: FieldUse,
    ) -> Result<FieldRoute, LibraryError> {
        let read = match usage {
            FieldUse::Read | FieldUse::Update => {
                Some(self.field_accessor(classes, host, field, facts, OperationKind::Read)?)
            }
            FieldUse::Assign => None,
        };
        let write = match usage {
            FieldUse::Assign | FieldUse::Update => {
                Some(self.field_accessor(classes, host, field, facts, OperationKind::Write)?)
            }
            FieldUse::Read => None,
        };
        Ok(FieldRoute::Accessors { read, write })
    }

    fn field_accessor(
        &mut self,
        classes: &ClassTable<'_>,
        host: ClassId,
        field: SelectedField,
        facts: FieldFacts<'_>,
        kind: OperationKind,
    ) -> Result<AccessorId, LibraryError> {
        let FieldFacts {
            name,
            ty,
            is_static,
            ..
        } = facts;
        let key = Key {
            host,
            kind,
            owner: field.owner,
            member: name.to_owned(),
            descriptor: String::new(),
        };
        let (params, result, operation) = if kind == OperationKind::Read {
            (Vec::new(), ty, AccessorOperation::Read(field))
        } else {
            let params = vec![ty];
            (params, Type::Void, AccessorOperation::Write(field))
        };
        self.accessor_for(classes, key, params, result, is_static, operation)
    }

    /// The accessor of `host` that performs `call`.
    pub(super) fn call_accessor(
        &mut self,
        classes: &ClassTable<'_>,
        host: ClassId,
        call: &ResolvedCall,
    ) -> Result<AccessorId, LibraryError> {
        let method = call.invocation();
        let MethodOwner::Class(owner) = method.owner() else {
            unreachable!("the methods of an array are public")
        };
        let key = Key {
            host,
            kind: OperationKind::Call(method.mode()),
            owner,
            member: method.member().to_owned(),
            descriptor: method.method_descriptor().to_owned(),
        };
        let params = method.parameter_types().to_vec();
        let operation = AccessorOperation::Call(method.clone());
        let result = method.return_type();
        let is_static = method.mode() == InvocationMode::Static;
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
        // The call of a private method of the nest selects no other method (JVMS 25 §5.4.6).
        let mode = if is_static {
            InvocationMode::Static
        } else {
            InvocationMode::Virtual
        };
        let hosted = self.by_host.entry(key.host).or_default();
        // The JVM also finds an accessor when it searches for a method from a class below the
        // host. No method of the Java language can have this name, but the JVM permits it (JVMS
        // 25 §4.2.2), so a class file of another language can have it.
        let supertypes = classes.supertypes(host)?;
        let is_declared = |name: &str| {
            let mut records = supertypes.iter().map(|it| &it.record);
            records.any(|it| it.methods_named(name).next().is_some())
        };
        let mut name = format!("access-{}", hosted.len());
        while is_declared(&name) {
            name.push('-');
        }
        hosted.push(id);
        self.accessors.push(Accessor {
            method: ResolvedInvocation::new(classes, mode, host, name, params, result),
            cast: is_cast.then_some(owner),
            operation,
        });
        self.by_key.insert(key, id);
        Ok(id)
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
