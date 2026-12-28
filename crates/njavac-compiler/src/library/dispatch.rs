//! The method that the JVM finds for a name and a descriptor (JVMS 25 §5.4.3.3, §5.4.6).

use super::hierarchy::{is_overridable, is_supertype};
use super::members::{Member, MethodPlace};
use super::{
    ACC_PRIVATE, ACC_PUBLIC, ACC_STATIC, MethodRecord, SearchStart, Supertype, direct_supertypes,
};

/// More bridges than one call runs in class files that a compiler wrote.
const MAX_BRIDGES: usize = 255;

/// A method or bridge, and the position of the type that declares it.
#[derive(Clone, Copy)]
pub(crate) struct JvmMethod<'t> {
    pub(crate) owner: usize,
    /// The position among the methods of that type. A synthetic method and a bridge have none.
    position: Option<usize>,
    pub(crate) method: &'t MethodRecord,
}

impl<'t> From<Member<'t>> for JvmMethod<'t> {
    fn from(member: Member<'t>) -> Self {
        Self {
            owner: member.owner,
            position: Some(member.position),
            method: member.method,
        }
    }
}

impl<'t> JvmMethod<'t> {
    /// The place of this method, if its type declares it.
    pub(crate) fn place(self, types: &'t [Supertype]) -> Option<MethodPlace<'t>> {
        Some(self.as_member()?.place(types))
    }

    /// This method as a member of its type, if that declares it.
    pub(crate) fn as_member(self) -> Option<Member<'t>> {
        Some(Member {
            owner: self.owner,
            position: self.position?,
            method: self.method,
        })
    }

    /// The method for the type at the start of `types`: the first one of the class and its
    /// superclasses, whether or not the class inherits it, or else one of the interfaces.
    pub(crate) fn find(types: &'t [Supertype], name: &str, descriptor: &str) -> Option<Self> {
        Self::find_from(types, 0, name, descriptor)
    }

    /// The method that is found for the type at `start`.
    fn find_from(
        types: &'t [Supertype],
        start: usize,
        name: &str,
        descriptor: &str,
    ) -> Option<Self> {
        let declared = |owner| Self::declared(types, owner, name, descriptor);
        let of_class = if types[start].record.is_interface() {
            // An interface finds the public methods of `Object` before those of superinterfaces.
            declared(start).or_else(|| {
                let of_object = declared(types.len() - 1);
                of_object.filter(|it| it.method.flags & (ACC_PUBLIC | ACC_STATIC) == ACC_PUBLIC)
            })
        } else {
            // The superclasses are in order.
            let mut classes = (start..types.len()).filter(|&it| !types[it].record.is_interface());
            classes.find_map(declared)
        };
        of_class.or_else(|| Self::find_in_interfaces(types, start, name, descriptor))
    }

    fn declared(
        types: &'t [Supertype],
        owner: usize,
        name: &str,
        descriptor: &str,
    ) -> Option<Self> {
        let (position, method) = types[owner].record.jvm_method(name, descriptor)?;
        Some(Self {
            owner,
            position,
            method,
        })
    }

    /// The most specific method of the superinterfaces of the type at `start`.
    fn find_in_interfaces(
        types: &'t [Supertype],
        start: usize,
        name: &str,
        descriptor: &str,
    ) -> Option<Self> {
        let interfaces = (start + 1..types.len())
            .filter(|&it| types[it].record.is_interface() && is_supertype(types, it, start));
        let inherited: Vec<Self> = interfaces
            .filter_map(|it| Self::declared(types, it, name, descriptor))
            .filter(Self::can_be_replaced)
            .collect();
        let is_replaced = |it: &Self| {
            let mut others = inherited.iter();
            others.any(|other| is_supertype(types, it.owner, other.owner))
        };
        let specific = || inherited.iter().filter(|it| !is_replaced(it));
        let mut concrete = specific().filter(|it| !it.method.is_abstract());
        match (concrete.next(), concrete.next()) {
            (Some(only), None) => Some(*only),
            (None, _) => specific().next().copied(),
            (Some(_), Some(_)) => None,
        }
    }

    fn can_be_replaced(&self) -> bool {
        self.method.flags & (ACC_PRIVATE | ACC_STATIC) == 0
    }

    /// The method that an object of the type at the start of `types` runs for a call that
    /// finds this instance method. One with package access is only replaced within its package,
    /// or by a method that replaces such a replacement (JVMS 25 §5.4.5).
    pub(crate) fn selected(self, types: &'t [Supertype]) -> Option<Self> {
        if !self.can_be_replaced() {
            return Some(self);
        }
        let (name, descriptor) = (&self.method.name, &self.method.descriptor);
        let is_interface = |owner: usize| types[owner].record.is_interface();
        let is_of_interface = is_interface(self.owner);
        let end = if is_of_interface {
            types.len()
        } else {
            self.owner
        };
        let mut replacing = vec![self];
        for owner in (0..end).rev().filter(|&it| it == 0 || !is_interface(it)) {
            let Some(method) = Self::declared(types, owner, name, descriptor) else {
                continue;
            };
            let mut replaced = replacing.iter();
            if method.can_be_replaced()
                && replaced.any(|it| is_overridable(types, it.owner, it.method.flags, owner))
            {
                replacing.push(method);
            }
        }
        match replacing.pop() {
            Some(last) if !is_of_interface || !replacing.is_empty() => Some(last),
            _ => Self::find_in_interfaces(types, 0, name, descriptor),
        }
    }

    /// This method and those that run after it because it is a bridge, for an object of the
    /// type at the start of `types`.
    pub(crate) fn path(self, types: &'t [Supertype]) -> impl Iterator<Item = Self> {
        // The bridges of malformed class files can call each other.
        std::iter::successors(Some(self), |it| it.called(types)).take(1 + MAX_BRIDGES)
    }

    /// The method that this one calls, if it is a bridge that only does that.
    fn called(self, types: &'t [Supertype]) -> Option<Self> {
        let record = &types[self.owner].record;
        let call = self.method.call.as_ref()?;
        let target = match &call.start {
            SearchStart::Object(name) => name,
            SearchStart::Superclass if record.is_interface() => return None,
            SearchStart::Superclass => record.superclass.as_deref()?,
            SearchStart::Interface(name) => {
                direct_supertypes(record).skip(1).find(|it| it == name)?
            }
        };
        let start = types.iter().position(|it| it.record.name == target)?;
        let found = Self::find_from(types, start, &self.method.name, &call.descriptor)?;
        match call.start {
            SearchStart::Object(_) => found.selected(types),
            SearchStart::Superclass | SearchStart::Interface(_) => Some(found),
        }
    }
}
