//! The members of intersection types and of type variables (JLS 25 §4.4, §4.9), and the classes
//! that references to them name.

use super::MethodAnalyzer;
use super::attribution::{Candidates, MethodCandidate, MethodQualifier};
use crate::ast::{ExprArena, ExprId, Name};
use crate::diagnostic::{Diagnostic, SemaError, SemaResult};
use crate::library::{
    ACC_PRIVATE, Access, LibraryError, MemberPosition, MethodPlace, MethodRecord, NamedMethods,
    Supertype, View,
};
use crate::sema::library_member::type_or_reason;
use crate::sema::member::{Denied, Found, FoundField, undecided_methods};
use crate::sema::relation::{member_bounds, written_erasures};
use crate::sema::subtyping::{is_erased_subtype, is_interface};
use crate::source_type::{
    CaptureId, Certain, ClassType, ClassUse, Intersection, IntersectionId, SourceElement,
    SourceType, TypeArguments, UpperType,
};
use crate::types::Type;

/// The part of an intersection type, or the bound of a type variable, that has a member.
struct Part {
    class: ClassType,
    is_accessible: bool,
}

impl Part {
    const OBJECT: Self = Self {
        class: ClassType::Object,
        is_accessible: true,
    };

    /// The class that a reference to a member names. `retain_accessible` left out each other member
    /// of an intersection type, and the code can access the class of each other value.
    fn named_class(self) -> ClassType {
        assert!(self.is_accessible, "the code can use the member");
        self.class
    }
}

/// A call of the method `name` on a value of the type `ty`, a type variable.
struct VariableCall<'a, 'c> {
    ty: SourceType,
    /// The type in which the candidates were found.
    searched: ClassUse,
    candidates: &'a [MethodCandidate<'c>],
    name: &'a str,
    argument_count: usize,
}

impl<'c> MethodAnalyzer<'_, 'c, '_> {
    /// Leave out the methods that a value of the type `ty`, a type variable, does not have,
    /// although `class`, which gives it its members, has them. The class that the bounds induce
    /// extends `class` and inherits a concrete method rather than an `abstract` or `default` one of
    /// which it has the signature or its erasure (JLS 25 §4.4, §4.9, §8.4.2, §8.4.8).
    // Few values have such a type.
    #[inline(never)]
    pub(super) fn retain_inherited_methods(
        &self,
        ty: SourceType,
        class: ClassUse,
        candidates: &mut Candidates<'c>,
        name: &Name,
    ) -> SemaResult<()> {
        let classes = self.class.classes;
        let can_lose = |it: &MethodCandidate<'c>| {
            let place = it.place();
            place.declaring().is_interface() || place.method().is_abstract()
        };
        if !ty.is_of_type_variable()
            || classes.upper(ty).as_class().is_none()
            || is_interface(classes, class.class)
            || !candidates.usable.iter().any(can_lose)
        {
            return Ok(());
        }
        let id = classes.add_intersection(Intersection {
            class,
            interfaces: Vec::new(),
        })?;
        let induced = self.class.induced_class(id)?;
        let hierarchy = classes.hierarchy(induced.class)?;
        let Ok(members) = hierarchy.methods(classes.types(), &name.text) else {
            let message = format!(
                "a call of method `{}` on a value whose type variable can lack a method of its \
                 bound is unsupported",
                name.text
            );
            return Err(Diagnostic::unsupported_semantic(name.span, message).into());
        };
        candidates.usable.retain(|it| {
            members.iter().any(|member| {
                let declaring = &hierarchy.types[member.owner].record;
                MethodPlace::new(declaring, member.position) == it.place()
            })
        });
        Ok(())
    }

    /// Refuse a call on a value of the type `ty` if this is a captured type variable whose bounds
    /// can give the value other members than `candidates` (JLS 25 §4.4, §4.9, §8.4.8, §9.4.1).
    /// They were found in `searched`, the type of the value, which leaves out some bounds.
    pub(super) fn require_same_members(
        &self,
        ty: SourceType,
        searched: ClassUse,
        candidates: &Candidates<'c>,
        name: &Name,
        argument_count: usize,
    ) -> SemaResult<()> {
        if ty.is_array() || !ty.is_of_type_variable() {
            return Ok(());
        }
        let call = VariableCall {
            ty,
            searched,
            candidates: &candidates.usable,
            name: &name.text,
            argument_count,
        };
        if self.has_same_members(&call)? {
            return Ok(());
        }
        let message = format!(
            "a call of method `{}` on a value whose type variable has several bounds that can \
             give it different members is unsupported",
            name.text
        );
        Err(Diagnostic::unsupported_semantic(name.span, message).into())
    }

    /// Whether the candidates are certainly the members that all bounds together give the value.
    // Few values have such a type.
    #[inline(never)]
    fn has_same_members(&self, call: &VariableCall<'_, 'c>) -> Result<bool, LibraryError> {
        let classes = self.class.classes;
        let Some((capture, position)) = classes.types().captured_variable(call.ty) else {
            return Ok(true);
        };
        let Ok(bounds) = type_or_reason(member_bounds(classes, &capture, position))? else {
            return Ok(false);
        };
        if bounds.classes.len() < 2 || self.has_only_methods_of_object(call, &bounds.classes)? {
            return Ok(true);
        }
        let upper = classes.upper(call.ty);
        let kept: Vec<ClassUse> = match upper.as_intersection() {
            Some(id) => classes.intersection(id).parts().collect(),
            None => upper.as_class().into_iter().collect(),
        };
        // It is open whether a member of an inaccessible bound is one that the code can use, and
        // which methods the interface overrides that a type variable as a bound induces.
        if bounds.has_variable || kept.len() > 1 && !self.are_accessible(&kept)? {
            return Ok(false);
        }
        // The value inherits from the class that stays and from each interface (JLS 25 §4.9).
        let counts = |it: &ClassUse| kept.contains(it) || is_interface(classes, it.class);
        let bounds: Vec<ClassUse> = bounds
            .classes
            .into_iter()
            .flatten()
            .filter(counts)
            .collect();
        for &bound in bounds.iter().filter(|it| !kept.contains(it)) {
            if !self.adds_no_method(call, bound, &bounds)? || self.can_replace(call, bound)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn are_accessible(&self, types: &[ClassUse]) -> Result<bool, LibraryError> {
        for ty in types {
            if !self
                .class
                .is_accessible_type(SourceType::erased(ty.class))?
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether there are candidates and no bound has a method for the call other than the `public`
    /// ones of `Object`, which every bound has.
    fn has_only_methods_of_object(
        &self,
        call: &VariableCall<'_, 'c>,
        bounds: &[Option<ClassUse>],
    ) -> Result<bool, LibraryError> {
        for bound in bounds.iter().flatten() {
            let methods = self.methods_for(call, bound.class)?;
            if !methods.is_some_and(|it| it.is_empty()) {
                return Ok(false);
            }
        }
        Ok(!call.candidates.is_empty())
    }

    fn is_public_in_object(&self, method: &MethodRecord) -> Result<bool, LibraryError> {
        let object = self.class.classes.record(ClassType::Object)?;
        let found = object.jvm_method(&method.name, &method.descriptor);
        Ok(found.is_some_and(|(_, it)| it.is_public()))
    }

    /// The methods for the call that `class` has or inherits, whether or not the code can use them,
    /// or nothing if they are not known. A `private` method, a `static` one of an interface, and a
    /// `public` one of `Object` are left out.
    fn methods_for(
        &self,
        call: &VariableCall<'_, 'c>,
        class: ClassType,
    ) -> Result<Option<Vec<MemberPosition>>, LibraryError> {
        let classes = self.class.classes;
        let hierarchy = classes.hierarchy(class)?;
        let Ok(members) = hierarchy.methods(classes.types(), call.name) else {
            return Ok(None);
        };
        let mut found = Vec::new();
        for &member in members.iter() {
            let declaring = &hierarchy.types[member.owner].record;
            let method = &declaring.methods()[member.position];
            let is_member = method.flags & ACC_PRIVATE == 0
                && !(method.is_static() && declaring.is_interface())
                && method.is_potentially_applicable(call.argument_count);
            if is_member && !self.is_public_in_object(method)? {
                found.push(member);
            }
        }
        Ok(Some(found))
    }

    /// Whether each method for the call in `bound`, an interface that the type of the value leaves
    /// out, is a candidate with the same types, or a method of another bound overrides it.
    fn adds_no_method(
        &self,
        call: &VariableCall<'_, 'c>,
        bound: ClassUse,
        bounds: &[ClassUse],
    ) -> Result<bool, LibraryError> {
        let Some(methods) = self.methods_for(call, bound.class)? else {
            return Ok(false);
        };
        let types = self.class.classes.supertypes(bound.class)?;
        'methods: for member in methods {
            let place = MethodPlace::new(&types[member.owner].record, member.position);
            for candidate in call.candidates {
                if self.is_same_member(call, candidate, bound, (member.owner, place))? {
                    continue 'methods;
                }
            }
            for other in bounds {
                if self.overrides_method(call, other.class, place)? == Ok(true) {
                    continue 'methods;
                }
            }
            return Ok(false);
        }
        Ok(true)
    }

    /// Whether `candidate` is the method `place` of `bound`, and certainly has the same types.
    /// `owner` is the position of its class in the hierarchy of `bound`.
    fn is_same_member(
        &self,
        call: &VariableCall<'_, 'c>,
        candidate: &MethodCandidate<'c>,
        bound: ClassUse,
        (owner, place): (usize, MethodPlace<'c>),
    ) -> Result<bool, LibraryError> {
        let classes = self.class.classes;
        let method = place.method();
        let signature = &method.signature;
        if candidate.place() != place || signature.unmatched.is_some() {
            return Ok(false);
        }
        let throws_parameter = method.throws_type_parameter();
        if signature.is_erased() && !throws_parameter {
            return Ok(true);
        }
        let searched = classes.supertypes(call.searched.class)?;
        let at = Supertype::position_of(searched, place.declaring());
        let (own, _) = classes.seen(call.searched, at)?;
        let (other, _) = classes.seen(bound, owner)?;
        match (own, other) {
            (View::Raw, View::Raw) => Ok(true),
            (View::NotRaw, View::NotRaw)
                if !throws_parameter && signature.type_parameters.is_empty() =>
            {
                // This view serves only the comparison, so its capture is not recorded.
                let capture = CaptureId::Comparison(1);
                let members = self.class.sources.members;
                let method = members.found_method(bound, capture, owner, place)?;
                candidate.found().has_types_of(classes, method)
            }
            _ => Ok(false),
        }
    }

    /// Whether `bound`, an interface that the type of the value leaves out, can override a
    /// candidate, which the value then does not have.
    fn can_replace(
        &self,
        call: &VariableCall<'_, 'c>,
        bound: ClassUse,
    ) -> Result<bool, LibraryError> {
        for candidate in call.candidates {
            if self.overrides_method(call, bound.class, candidate.place())? != Ok(false) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether a method of `class` overrides `method` from there. A value that also inherits from
    /// `class` then does not inherit `method` (JLS 25 §8.4.8, §9.4.1).
    fn overrides_method(
        &self,
        call: &VariableCall<'_, 'c>,
        class: ClassType,
        method: MethodPlace<'_>,
    ) -> Result<Certain, LibraryError> {
        let classes = self.class.classes;
        let types = classes.supertypes(class)?;
        if !types.iter().any(|it| it.record.is_same(method.declaring())) {
            return Ok(Ok(false));
        }
        let methods = NamedMethods::new(classes.types(), types, call.name);
        Ok(methods.is_overridden(0, &method.member_of(types)))
    }

    /// Leave out the methods that no accessible part of the intersection type has. `access` is that
    /// of the call. If other methods stay, the call is refused, because the specification does not
    /// say whether such a method counts (JLS 25 §4.9, §6.6.1), unless one that stays can stand for
    /// each of them.
    pub(super) fn retain_accessible_methods(
        &self,
        id: IntersectionId,
        candidates: &mut Candidates<'c>,
        name: &Name,
        access: Access<'c>,
    ) -> SemaResult<()> {
        let classes = self.class.classes;
        let Candidates { usable, denied } = candidates;
        let left_out = self.retain_accessible(usable, denied, |it| {
            let intersection = classes.intersection(id);
            self.part_with_method(intersection.parts(), it, name, access)
        })?;
        if usable.is_empty() {
            return Ok(());
        }
        for method in left_out {
            let mut has_same = false;
            for other in usable.iter() {
                has_same |= other.can_stand_for(&method, classes)?;
            }
            if !has_same {
                return Err(hidden_member("method", name));
            }
        }
        Ok(())
    }

    /// Leave out the fields that no accessible part of the intersection type has. The class that
    /// the type induces does not inherit them (JLS 25 §4.9, §8.3). An interface does (§9.2), and
    /// the specification does not say whether the name is ambiguous if one other field stays
    /// (§6.6.1, §15.11.1), so the access is refused.
    pub(super) fn retain_accessible_fields(
        &self,
        id: IntersectionId,
        found: &mut Found<FoundField<'c>>,
        name: &Name,
        access: Access<'c>,
    ) -> SemaResult<()> {
        let Found { usable, denied, .. } = found;
        let left_out = self.retain_accessible(usable, denied, |it| {
            self.part_with_field(id, *it, name, access)
        })?;
        let induces_interface =
            self.class.classes.intersection(id).class.class == ClassType::Object;
        if induces_interface && !left_out.is_empty() && usable.len() == 1 {
            return Err(hidden_member("field", name));
        }
        Ok(())
    }

    /// Leave the members in `usable` that an accessible part has, and return the others.
    fn retain_accessible<T, E>(
        &self,
        usable: &mut Vec<T>,
        denied: &mut Option<Denied>,
        part_with: impl Fn(&T) -> Result<Part, E>,
    ) -> Result<Vec<T>, E> {
        let mut left_out = Vec::new();
        for member in std::mem::take(usable) {
            let part = part_with(&member)?;
            if part.is_accessible {
                usable.push(member);
            } else {
                *denied = Some(Denied::Class(part.class.source_name(self.class.classes)));
                left_out.push(member);
            }
        }
        Ok(left_out)
    }

    /// The class that a reference to `method` names, a member of `qualifier`, if the type of that
    /// is an intersection type or a type variable with another leftmost bound than the one that
    /// gives a value its type. In the erasure of the type the JVM would not find a method of
    /// another part or bound.
    /// Outside `resolve_method_call`, whose stack frame repeats for nested calls.
    #[inline(never)]
    pub(super) fn part_for_method(
        &self,
        qualifier: MethodQualifier,
        method: &MethodCandidate<'c>,
        name: &Name,
    ) -> SemaResult<Option<ClassType>> {
        let MethodQualifier::Expression(ty) = qualifier else {
            return Ok(None);
        };
        let upper = self.class.classes.upper(ty);
        let intersection = upper.as_intersection();
        // A class among the bounds is the leftmost one in each declaration (JLS 25 §4.4), and gives
        // a value its type. Each method of an array, apart from `clone`, is one of `Object`.
        let bounds = self.written_bounds(ty)?;
        let bounds = bounds.filter(|it| !it.iter().any(|&it| self.is_below_object(it)));
        let class_of_each = |it: Vec<UpperType>| it.into_iter().map(UpperType::as_class).collect();
        let bounds: Option<Vec<ClassUse>> = bounds.and_then(class_of_each);
        let part = match (bounds, intersection) {
            (Some(bounds), _)
                if intersection.is_some() || self.leftmost_of(bounds[0].into(), ty)?.is_some() =>
            {
                let access = self.method_access(qualifier)?;
                self.part_with_method(bounds, method, name, access)?
            }
            (None, Some(id)) => {
                let access = self.method_access(qualifier)?;
                let intersection = self.class.classes.intersection(id);
                self.part_with_method(intersection.parts(), method, name, access)?
            }
            _ => return Ok(None),
        };
        let part = part.named_class();
        Ok(Some(part).filter(|&it| upper.as_class().is_none_or(|own| own.class != it)))
    }

    /// The class that a reference to `field`, a member of the intersection type, names.
    pub(super) fn part_for_field(
        &self,
        id: IntersectionId,
        field: FoundField<'c>,
        name: &Name,
        access: Access<'c>,
    ) -> Result<ClassType, LibraryError> {
        let part = self.part_with_field(id, field, name, access)?;
        Ok(part.named_class())
    }

    /// The erasure of the type `ty` of a value, whose members are searched (JLS 25 §4.6, §15.12.1).
    ///
    /// For a type variable, that is the erasure of its upper bound. With several bounds, the bound
    /// is an intersection type, which is its own erasure, but the erasure of the type variable is
    /// that of the leftmost one. There is an answer if the erasure of the leftmost bound is a
    /// subtype of those of the others, so that both readings permit the same uses. There is none
    /// for another intersection type and for an unknown bound.
    pub(super) fn erasure_of_searched(
        &self,
        ty: SourceType,
    ) -> Result<Option<SourceType>, LibraryError> {
        let classes = self.class.classes;
        if ty.is_of_type_variable() {
            let Some(bounds) = self.written_bounds(ty)? else {
                return Ok(None);
            };
            let leftmost = bounds[0].ty();
            // The erasure of an array type has that of its element type.
            if !ty.is_array() {
                for bound in &bounds[1..] {
                    let bound = bound.ty().erasure(classes);
                    if !is_erased_subtype(classes, leftmost.erasure(classes), bound)? {
                        return Ok(None);
                    }
                }
            }
            return Ok(leftmost.array(ty.dims()).ok());
        }
        Ok(match ty.element().0 {
            SourceElement::Intersection(_) | SourceElement::Unknown(_) => None,
            _ => Some(ty.with_arguments(TypeArguments::None)),
        })
    }

    /// The erasures of the bounds of the type variable that `ty` is or has as array element, as they
    /// are written, if they are known.
    fn written_bounds(&self, ty: SourceType) -> Result<Option<Vec<UpperType>>, LibraryError> {
        if !ty.is_of_type_variable() {
            return Ok(None);
        }
        let classes = self.class.classes;
        let Some((capture, position)) = classes.types().captured_variable(ty) else {
            return Ok(None);
        };
        Ok(type_or_reason(written_erasures(classes, &capture, position))?.ok())
    }

    /// Whether `ty` is a class other than `Object`, and no interface or array.
    fn is_below_object(&self, ty: UpperType) -> bool {
        ty.as_class().is_some_and(|it| {
            it.class != ClassType::Object && !is_interface(self.class.classes, it.class)
        })
    }

    /// The erasure of `ty`, a type variable or an array of one (JLS 25 §4.6), if another bound than
    /// the leftmost one gives a value its type, and the code can access the leftmost one. A value
    /// of a type variable with a class or an array among its bounds has that type.
    ///
    /// An array of such values from a call with variable arity has only the class of the leftmost
    /// bound (§15.12.4.2). If that is an interface beside a class, the array can have either,
    /// because it must fit the descriptor of the method. The type is then an array of `Object`.
    pub(super) fn leftmost_erasure(&self, ty: SourceType) -> Result<Option<Type>, LibraryError> {
        let Some(bounds) = self.written_bounds(ty)? else {
            return Ok(None);
        };
        let has_class = bounds.iter().any(|&it| self.is_below_object(it));
        let leftmost = if !ty.is_array() && (has_class || bounds.iter().any(|it| it.is_array())) {
            return Ok(None);
        } else if has_class && !self.is_below_object(bounds[0]) {
            UpperType::object()
        } else {
            bounds[0]
        };
        self.leftmost_of(leftmost, ty)
    }

    /// The function `leftmost_erasure` for a type with the bound `leftmost`.
    fn leftmost_of(
        &self,
        leftmost: UpperType,
        ty: SourceType,
    ) -> Result<Option<Type>, LibraryError> {
        let classes = self.class.classes;
        let erasure = leftmost.ty().erasure(classes);
        let erasure = SourceType::from(erasure).array(ty.dims());
        let erasure = erasure
            .expect("a type has as many dimensions")
            .erasure(classes);
        let is_other = erasure != ty.erasure(classes) || classes.upper(ty).intersection().is_some();
        Ok((is_other && self.class.is_accessible_erasure(erasure)?).then_some(erasure))
    }

    /// Cast the value of `expr`, of the type `ty`, for a call that names `owner`: to the leftmost
    /// bound if that is a subtype of `owner`, or to `owner`. For a value that can lack the class of
    /// its type, and for each other type, `convert_receiver` decides.
    /// Outside `validate_call`, whose stack frame repeats for nested calls.
    #[inline(never)]
    pub(super) fn take_receiver(
        &mut self,
        expr: ExprId,
        ty: SourceType,
        owner: Type,
        exprs: &ExprArena,
    ) -> Result<(), LibraryError> {
        let cast = match self.leftmost_erasure(ty)? {
            Some(_) if self.can_lack_class(expr, exprs) => None,
            Some(leftmost) if is_erased_subtype(self.class.classes, leftmost, owner)? => {
                Some(leftmost)
            }
            Some(_) => Some(owner),
            None => None,
        };
        match cast {
            Some(cast) => self.take(expr, cast, exprs).map(|_| ()),
            None => self.convert_receiver(expr, ty, owner, exprs),
        }
    }

    /// Decide the cast of `object`, of the type `ty`, for a use that takes each object.
    /// Outside `validate_call`, whose stack frame repeats for nested calls.
    #[inline(never)]
    pub(super) fn take_any_object(
        &mut self,
        object: ExprId,
        ty: SourceType,
        exprs: &ExprArena,
    ) -> Result<(), LibraryError> {
        if !self.leave_unchecked(object, exprs)?
            && let Some(erasure) = self.leftmost_erasure(ty)?
        {
            self.take(object, erasure, exprs)?;
        }
        Ok(())
    }

    fn part_with_method(
        &self,
        parts: impl IntoIterator<Item = ClassUse>,
        method: &MethodCandidate<'c>,
        name: &Name,
        access: Access<'c>,
    ) -> SemaResult<Part> {
        if method.owner() == ClassType::Object || self.is_method_of_object(method)? {
            return Ok(Part::OBJECT);
        }
        self.part_with(parts, |part| {
            let found = self.class.sources.members;
            let found = found.find_methods(part, &name.text, None, access)?;
            if let Some(reason) = found.undecided {
                return Err(undecided_methods(&name.text, reason, name.span));
            }
            Ok(found.usable.into_iter().any(|it| method.is_same_method(it)))
        })
    }

    /// Whether `method` was found in an interface, or in one that an intersection type induces, and
    /// is one that every interface has (JLS 25 §9.2), even if an interface declares it again.
    fn is_method_of_object(&self, method: &MethodCandidate<'c>) -> Result<bool, LibraryError> {
        let types = self.class.classes.supertypes(method.owner())?;
        // After the interfaces come the methods that they declare implicitly.
        let last = &types
            .last()
            .expect("a class is a supertype of itself")
            .record;
        let is_declared = || {
            last.jvm_method(&method.record().name, &method.record().descriptor)
                .is_some()
        };
        Ok(last.is_interface() && is_declared())
    }

    fn part_with_field(
        &self,
        id: IntersectionId,
        field: FoundField<'c>,
        name: &Name,
        access: Access<'c>,
    ) -> Result<Part, LibraryError> {
        let intersection = self.class.classes.intersection(id);
        self.part_with(intersection.parts(), |part| {
            let found = self
                .class
                .sources
                .members
                .find_fields(part, &name.text, access)?;
            Ok(found
                .usable
                .into_iter()
                .any(|it| it.place() == field.place()))
        })
    }

    /// The first accessible part for which `has_member` holds, or else the first one. A part that
    /// only has a subtype relation to the declaring type is not enough: its own field can hide the
    /// member, and the JVM would find that one (JVMS 25 §5.4.3.2).
    fn part_with<E: From<LibraryError>>(
        &self,
        parts: impl IntoIterator<Item = ClassUse>,
        has_member: impl Fn(ClassUse) -> Result<bool, E>,
    ) -> Result<Part, E> {
        let mut inaccessible = None;
        for part in parts {
            if !has_member(part)? {
                continue;
            }
            let class = part.class;
            if self.class.is_accessible_type(SourceType::erased(class))? {
                return Ok(Part {
                    class,
                    is_accessible: true,
                });
            }
            inaccessible.get_or_insert(class);
        }
        Ok(Part {
            class: inaccessible.expect("each member of the type is one of a part"),
            is_accessible: false,
        })
    }
}

/// The refusal of a use of `name` if only inaccessible parts of an intersection type have one of
/// the members of this `kind` with the name, and accessible ones have others.
fn hidden_member(kind: &str, name: &Name) -> SemaError {
    let message = format!(
        "a use of {kind} `{}` on a value with an inaccessible supertype that has another {kind} of \
         this name is unsupported",
        name.text
    );
    Diagnostic::unsupported_semantic(name.span, message).into()
}
