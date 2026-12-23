//! The supertypes of a class and the methods it has from them.

use std::sync::Arc;

use super::{
    ACC_ABSTRACT, ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC, ClassFileRecord, ErasedType,
    JAVA_LANG_OBJECT, Kind, Library, LibraryError, MethodRecord, TypeParameter, TypeUse,
};

/// A class or one of its supertypes.
#[derive(Debug)]
pub(crate) struct Supertype {
    pub(crate) record: Arc<ClassFileRecord>,
    /// The positions of the superclass and superinterfaces in the list. They are
    /// greater than that of this type.
    parents: Vec<usize>,
    /// The erasure of the type argument for each type parameter.
    arguments: Vec<(String, ErasedType)>,
}

/// The class and its supertypes, each once and before its own supertypes, without
/// `Object`.
pub(super) fn supertypes(
    library: &Library,
    class: &Arc<ClassFileRecord>,
) -> Result<Vec<Supertype>, LibraryError> {
    struct Visit {
        record: Arc<ClassFileRecord>,
        next: usize,
    }
    // Finish each type after its supertypes, then reverse the order.
    let mut open = vec![Visit {
        record: Arc::clone(class),
        next: 0,
    }];
    let mut finished: Vec<Arc<ClassFileRecord>> = Vec::new();
    while let Some(visit) = open.last_mut() {
        let kind = match visit.record.superclass {
            Some(_) if visit.next == 0 => Kind::Class,
            _ => Kind::Interface,
        };
        let Some(name) = direct_supertypes(&visit.record)
            .nth(visit.next)
            .map(str::to_owned)
        else {
            finished.extend(open.pop().map(|visit| visit.record));
            continue;
        };
        visit.next += 1;
        if name == JAVA_LANG_OBJECT && kind == Kind::Class {
            continue;
        }
        let record = library.require_kind(&name, kind)?;
        if finished.iter().any(|it| it.name == name) {
            continue;
        }
        if open.iter().any(|it| it.record.name == name) {
            return Err(library.error(format!("{name}: the class is its own supertype")));
        }
        open.push(Visit { record, next: 0 });
    }
    finished.reverse();

    let mut types: Vec<Supertype> = finished
        .into_iter()
        .map(|record| Supertype {
            record,
            parents: Vec::new(),
            arguments: Vec::new(),
        })
        .collect();
    let mut substituted = vec![false; types.len()];
    for position in 0..types.len() {
        let record = Arc::clone(&types[position].record);
        let declared = record.signature.as_ref();
        if !substituted[position] {
            types[position].arguments = declared
                .iter()
                .flat_map(|it| &it.parameters)
                .map(|it| (it.name.clone(), it.erasure.clone()))
                .collect();
        }
        for (nth, name) in direct_supertypes(&record).enumerate() {
            let Some(parent) = types.iter().position(|it| it.record.name == name) else {
                continue;
            };
            types[position].parents.push(parent);
            let arguments = declared
                .and_then(|it| it.supertype_arguments.get(nth))
                .map_or(&[][..], Vec::as_slice);
            let parameters = types[parent].record.signature.as_ref();
            let parameters = parameters.map_or(&[][..], |it| it.parameters.as_slice());
            if !substituted[parent] && !arguments.is_empty() && arguments.len() == parameters.len()
            {
                types[parent].arguments = std::iter::zip(parameters, arguments)
                    .map(|(it, argument)| (it.name.clone(), types[position].erase(argument, &[])))
                    .collect();
                substituted[parent] = true;
            }
        }
    }
    Ok(types)
}

/// The superclass and then the superinterfaces.
fn direct_supertypes(record: &ClassFileRecord) -> impl Iterator<Item = &str> {
    let interfaces = record.interfaces.iter().map(String::as_str);
    record.superclass.as_deref().into_iter().chain(interfaces)
}

impl Supertype {
    /// The positions of the first types that satisfy `declares` on each path from the
    /// class at the start of `types` upwards.
    pub(crate) fn declaring(
        types: &[Supertype],
        declares: impl Fn(&ClassFileRecord) -> bool,
    ) -> Vec<usize> {
        let mut reached = vec![false; types.len()];
        reached[0] = true;
        let mut found = Vec::new();
        for (position, ty) in types.iter().enumerate() {
            if !reached[position] {
                continue;
            }
            if declares(&ty.record) {
                found.push(position);
            } else {
                ty.parents.iter().for_each(|&parent| reached[parent] = true);
            }
        }
        found
    }

    /// The erasure of a type used in this class, after its type arguments are put in
    /// place of its type parameters. The type parameters `hiding` of a method hide
    /// those of the class.
    fn erase(&self, ty: &TypeUse, hiding: &[TypeParameter]) -> ErasedType {
        let variable = ty.variable.as_ref();
        let variable = variable.filter(|(name, _)| hiding.iter().all(|it| it.name != *name));
        let argument = variable.and_then(|(variable, dims)| {
            let (_, argument) = self.arguments.iter().find(|(name, _)| name == variable)?;
            Some(ErasedType {
                element: argument.element.clone(),
                dims: argument.dims.checked_add(*dims)?,
            })
        });
        argument.unwrap_or_else(|| ty.erased.clone())
    }

    fn parameters(&self, method: &MethodRecord) -> Vec<ErasedType> {
        let hiding = &method.signature.type_parameters;
        let parameters = method.signature.parameters.iter();
        parameters.map(|it| self.erase(it, hiding)).collect()
    }
}

/// A method and the position of the type that declares it.
#[derive(Clone, Copy)]
pub(crate) struct Member<'t> {
    pub(crate) owner: usize,
    pub(crate) method: &'t MethodRecord,
}

/// The methods named `name` of the class whose supertypes are `types`, without those
/// that another one overrides or hides (JLS 25 §8.4.8), and without static methods of
/// superinterfaces.
pub(crate) fn methods<'t>(types: &'t [Supertype], name: &str) -> Vec<Member<'t>> {
    let mut members: Vec<Member<'t>> = Vec::new();
    for (owner, ty) in types.iter().enumerate() {
        for method in ty.record.methods.iter().filter(|it| it.name == name) {
            let is_inherited = owner == 0 || !ty.record.is_interface() || {
                method.flags & (ACC_STATIC | ACC_PRIVATE) == 0
            };
            if is_inherited {
                members.push(Member { owner, method });
            }
        }
    }
    // The methods of one class do not override each other.
    if members.iter().any(|it| it.owner != members[0].owner) {
        let parameters: Vec<_> = members
            .iter()
            .map(|it| types[it.owner].parameters(it.method))
            .collect();
        let is_replaced = |position: usize| {
            let member = &members[position];
            std::iter::zip(&members, &parameters).any(|(other, others)| {
                other.owner != member.owner
                    && *others == parameters[position]
                    && replaces(types, other, member)
            })
        };
        let kept = (0..members.len()).filter(|&it| !is_replaced(it));
        return kept.map(|it| members[it]).collect();
    }
    members
}

/// Whether `other` removes `member`, which has the same parameters.
fn replaces(types: &[Supertype], other: &Member<'_>, member: &Member<'_>) -> bool {
    if is_supertype(types, member.owner, other.owner) {
        return true;
    }
    let class = &types[other.owner].record;
    let flags = other.method.flags;
    let has_package_access = flags & (ACC_PUBLIC | ACC_PROTECTED | ACC_PRIVATE) == 0;
    types[member.owner].record.is_interface()
        && !class.is_interface()
        && flags & (ACC_ABSTRACT | ACC_PRIVATE) == 0
        && (!has_package_access || class.package() == types[0].record.package())
}

fn is_supertype(types: &[Supertype], supertype: usize, of: usize) -> bool {
    let mut reached = vec![false; types.len()];
    reached[of] = true;
    // Parents come after their subtypes, so one pass reaches every supertype.
    for position in of..supertype {
        if reached[position] {
            let parents = &types[position].parents;
            parents.iter().for_each(|&parent| reached[parent] = true);
        }
    }
    of != supertype && reached[supertype]
}
