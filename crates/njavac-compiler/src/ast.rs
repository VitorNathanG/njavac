//! Abstract syntax tree for the supported Java subset.
//!
//! The subset is interfaces, and classes with an optional superclass and superinterfaces, at the top level or as
//! `static` members, holding constructors, methods, fields, and initializer blocks in textual declaration order.
//! Bodies hold blocks, empty statements, multi-declarator local declarations (optionally `final`),
//! `if`/`else`, `while`, `do-while`, basic `for`, labeled statements,
//! `break`/`continue`, `return`, `throw`, `try` with `catch` and `finally`, `switch`, constructor calls, and
//! statement expressions (calls, object creation, assignments, compound assignments, and
//! `++`/`--`). Expressions are typed across the eight primitives, `Object`,
//! `String`, the source classes, the classes of the library, their arrays, and
//! `null`, with arithmetic, bitwise, shift, comparison, logical, conditional (`?:`),
//! assignment, update, call, member selection, object creation, array creation and
//! access, and conversion operators.
//!
//! Expressions live in a program-owned arena and refer to children by
//! stable `ExprId`. Every statement, declarator, `for` initializer or update
//! item, `while` or `do` condition, and expression carries a 1-based source line
//! so codegen can build the `LineNumberTable` from source positions.

use std::ops::Range;

use crate::java_string::JavaString;
use crate::library::{
    ACC_ABSTRACT, ACC_FINAL, ACC_INTERFACE, ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC,
};
use crate::primitive::PrimitiveType;
use crate::span::{Anchor, Span};

/// One source-level name occurrence.
#[derive(Clone, Debug)]
pub struct Name {
    /// The identifier without its ignorable characters.
    pub text: Box<str>,
    pub span: Span,
    /// Whether the identifier is a valid `TypeIdentifier` (JLS 25 §3.8). This depends on its
    /// ignorable characters: `v\u200Bar` can name a type, and `var` cannot.
    pub can_name_type: bool,
}

/// A name of one or more identifiers, such as `a.b.C`.
#[derive(Clone, Debug)]
pub struct QualifiedName {
    /// The identifiers before the last one.
    pub qualifier: Vec<Name>,
    pub name: Name,
}

impl QualifiedName {
    pub fn span(&self) -> Span {
        let first = self.qualifier.first().unwrap_or(&self.name);
        first.span.join(self.name.span)
    }

    pub fn segments(&self) -> impl Iterator<Item = &Name> {
        self.qualifier.iter().chain([&self.name])
    }
}

/// A class or interface as a type, such as `a.b.C` after `extends`. The name in `C.this`, which
/// cannot have type arguments, is a `QualifiedName` instead.
#[derive(Clone, Debug)]
pub struct ClassTypeSyntax {
    /// The parts of the type before a dot that end with type arguments, as `a.C<X>` and `D<Y>` in
    /// `a.C<X>.D<Y>.E.F`.
    pub outer: Vec<OuterTypeSyntax>,
    /// The identifiers after these, such as `E.F` there.
    pub name: QualifiedName,
    /// The type arguments after the last identifier. The types of fields, parameters, results,
    /// local variables, exceptions, created objects and arrays, casts and `instanceof`, and the
    /// types inside them, can have some.
    pub arguments: Vec<TypeArgumentSyntax>,
}

/// A part of a type that stands before a dot and ends with type arguments.
#[derive(Clone, Debug)]
pub struct OuterTypeSyntax {
    pub name: QualifiedName,
    pub arguments: Vec<TypeArgumentSyntax>,
}

impl ClassTypeSyntax {
    /// The span from the first identifier to the last one.
    pub fn span(&self) -> Span {
        let name = self.name.span();
        let outer = self.outer.first();
        outer.map_or(name, |it| it.name.span().join(name))
    }

    /// The last identifier.
    pub fn simple_name(&self) -> &Name {
        &self.name.name
    }

    /// Whether a name of the type has type arguments (JLS 25 §4.3).
    pub fn has_arguments(&self) -> bool {
        !self.outer.is_empty() || !self.arguments.is_empty()
    }
}

#[derive(Debug)]
pub enum Import {
    /// `import a.b.C;`
    Class(QualifiedName),
    /// `import a.b.*;`, where `a.b` is a package or a class.
    OnDemand(QualifiedName),
    /// `import static a.b.C.name;`
    Member { class: QualifiedName, name: Name },
    /// `import static a.b.C.*;`
    MembersOnDemand(QualifiedName),
}

/// What one source unit declares.
#[derive(Debug)]
pub struct Unit {
    pub package: Option<QualifiedName>,
    pub imports: Vec<Import>,
    /// The positions of its classes among those of the program.
    pub classes: Range<usize>,
}

/// The source units that are compiled together.
#[derive(Debug)]
pub struct Program {
    pub units: Vec<Unit>,
    /// The classes in the order of the units and then of the text, each before the classes
    /// that its body declares.
    pub classes: Vec<Class>,
    pub exprs: ExprArena,
    pub array_inits: ArrayInitArena,
    /// The number of [`LocalDeclId`]s.
    pub local_decl_count: u32,
}

/// Source-level access visibility of a class member.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Visibility {
    Public,
    Protected,
    PackagePrivate,
    Private,
}

impl Visibility {
    /// The flags that a class file has for it.
    pub(crate) fn flags(self) -> u16 {
        match self {
            Visibility::Public => ACC_PUBLIC,
            Visibility::Protected => ACC_PROTECTED,
            Visibility::PackagePrivate => 0,
            Visibility::Private => ACC_PRIVATE,
        }
    }
}

/// One parsed JLS member modifier keyword.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ModifierKind {
    Public,
    Private,
    Protected,
    Static,
    Final,
    Abstract,
    Default,
    Native,
    Synchronized,
    Strictfp,
    Transient,
    Volatile,
}

impl ModifierKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Private => "private",
            Self::Protected => "protected",
            Self::Static => "static",
            Self::Final => "final",
            Self::Abstract => "abstract",
            Self::Default => "default",
            Self::Native => "native",
            Self::Synchronized => "synchronized",
            Self::Strictfp => "strictfp",
            Self::Transient => "transient",
            Self::Volatile => "volatile",
        }
    }

    fn bit(self) -> u16 {
        match self {
            Self::Public => 1 << 0,
            Self::Private => 1 << 1,
            Self::Protected => 1 << 2,
            Self::Static => 1 << 3,
            Self::Final => 1 << 4,
            Self::Abstract => 1 << 5,
            Self::Native => 1 << 6,
            Self::Synchronized => 1 << 7,
            Self::Strictfp => 1 << 8,
            Self::Transient => 1 << 9,
            Self::Volatile => 1 << 10,
            Self::Default => 1 << 11,
        }
    }
}

/// One member modifier occurrence with its source span.
#[derive(Clone, Copy, Debug)]
pub struct Modifier {
    pub kind: ModifierKind,
    pub span: Span,
}

/// Validated modifiers for a class field declaration (`final` and `volatile` are
/// mutually exclusive; illegal field modifiers cannot be represented).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FieldModifiers {
    visibility: Visibility,
    is_static: bool,
    is_final: bool,
    is_transient: bool,
    is_volatile: bool,
}

impl FieldModifiers {
    /// Those of a field of an interface, which it has also without the words (JLS 25 §9.3).
    pub fn of_interface(modifiers: &[Modifier]) -> Result<Self, (Span, String)> {
        let is_allowed = |kind| {
            matches!(
                kind,
                ModifierKind::Public | ModifierKind::Static | ModifierKind::Final
            )
        };
        if let Some(other) = modifiers.iter().find(|it| !is_allowed(it.kind)) {
            let modifier = other.kind.as_str();
            let message = format!("modifier `{modifier}` not allowed on interface field");
            return Err((other.span, message));
        }
        Ok(Self {
            visibility: Visibility::Public,
            is_static: true,
            is_final: true,
            is_transient: false,
            is_volatile: false,
        })
    }

    pub fn validate(modifiers: &[Modifier]) -> Result<Self, (Span, String)> {
        let mut visibility = None;
        let mut is_static = false;
        let mut is_final = false;
        let mut is_transient = false;
        let mut is_volatile = false;

        for &m in modifiers {
            match m.kind {
                ModifierKind::Public => set_visibility(&mut visibility, Visibility::Public, m)?,
                ModifierKind::Private => set_visibility(&mut visibility, Visibility::Private, m)?,
                ModifierKind::Protected => {
                    set_visibility(&mut visibility, Visibility::Protected, m)?
                }
                ModifierKind::Static => set_flag(&mut is_static, m)?,
                ModifierKind::Final => set_flag(&mut is_final, m)?,
                ModifierKind::Transient => set_flag(&mut is_transient, m)?,
                ModifierKind::Volatile => set_flag(&mut is_volatile, m)?,
                ModifierKind::Abstract
                | ModifierKind::Default
                | ModifierKind::Native
                | ModifierKind::Synchronized
                | ModifierKind::Strictfp => {
                    return Err((
                        m.span,
                        format!("modifier `{}` not allowed on field", m.kind.as_str()),
                    ));
                }
            }
        }
        if is_final && is_volatile {
            let span = modifiers
                .iter()
                .find(|m| m.kind == ModifierKind::Volatile)
                .map_or(modifiers[0].span, |m| m.span);
            return Err((
                span,
                "illegal combination of modifiers: `final` and `volatile`".to_string(),
            ));
        }

        Ok(Self {
            visibility: visibility.unwrap_or(Visibility::PackagePrivate),
            is_static,
            is_final,
            is_transient,
            is_volatile,
        })
    }

    pub fn visibility(self) -> Visibility {
        self.visibility
    }

    pub fn is_static(self) -> bool {
        self.is_static
    }

    pub fn is_final(self) -> bool {
        self.is_final
    }

    pub fn is_transient(self) -> bool {
        self.is_transient
    }

    pub fn is_volatile(self) -> bool {
        self.is_volatile
    }
}

/// Validated modifiers of a method. `MethodBody` stands for `abstract`, `native`, and
/// `strictfp`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MethodModifiers {
    visibility: Visibility,
    is_static: bool,
    is_final: bool,
    is_synchronized: bool,
}

/// What the modifiers say about the body of a method.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MethodKind {
    Block { is_strictfp: bool },
    Native,
    Abstract,
}

impl MethodModifiers {
    /// Those of a method of an interface, whose modifiers are not repeated. It is `public`
    /// unless it is `private`, and `abstract` unless a modifier requires a body (JLS 25
    /// §9.4).
    pub fn of_interface(modifiers: &[Modifier]) -> Result<(Self, MethodKind), (Span, String)> {
        use ModifierKind::{Abstract, Default, Private, Public, Static, Strictfp};
        let is_allowed = |kind| {
            matches!(
                kind,
                Public | Private | Abstract | Default | Static | Strictfp
            )
        };
        if let Some(other) = modifiers.iter().find(|it| !is_allowed(it.kind)) {
            let modifier = other.kind.as_str();
            let message = format!("modifier `{modifier}` not allowed on interface method");
            return Err((other.span, message));
        }
        let position = |kind| modifiers.iter().position(|it| it.kind == kind);
        for (a, b) in [
            (Abstract, Default),
            (Abstract, Static),
            (Abstract, Private),
            (Default, Static),
            (Default, Private),
        ] {
            if let (Some(first), Some(second)) = (position(a), position(b)) {
                let message = format!(
                    "illegal combination of modifiers: `{}` and `{}`",
                    a.as_str(),
                    b.as_str()
                );
                return Err((modifiers[first.max(second)].span, message));
            }
        }
        let has = |kind| position(kind).is_some();
        let has_body = has(Default) || has(Static) || has(Private);
        if let Some(strictfp) = position(Strictfp).filter(|_| !has_body) {
            let message = "modifier `strictfp` not allowed on a method without a body".to_owned();
            return Err((modifiers[strictfp].span, message));
        }
        let modifiers = Self {
            visibility: if has(Private) {
                Visibility::Private
            } else {
                Visibility::Public
            },
            is_static: has(Static),
            is_final: false,
            is_synchronized: false,
        };
        let kind = if has_body {
            MethodKind::Block {
                is_strictfp: has(Strictfp),
            }
        } else {
            MethodKind::Abstract
        };
        Ok((modifiers, kind))
    }

    /// Validate the modifiers of a method in a class against each other and the presence
    /// of a body (JLS 25 §8.4.3, §8.4.7).
    pub fn validate(
        modifiers: &[Modifier],
        has_body: bool,
        class: ClassKind,
        fallback_span: Span,
    ) -> Result<(Self, MethodKind), (Span, String)> {
        let mut visibility = None;
        let mut is_static = false;
        let mut is_final = false;
        let mut is_native = false;
        let mut is_synchronized = false;
        let mut is_strictfp = false;
        let mut abstract_span = None;

        for &m in modifiers {
            match m.kind {
                ModifierKind::Public => set_visibility(&mut visibility, Visibility::Public, m)?,
                ModifierKind::Private => set_visibility(&mut visibility, Visibility::Private, m)?,
                ModifierKind::Protected => {
                    set_visibility(&mut visibility, Visibility::Protected, m)?
                }
                ModifierKind::Static => set_flag(&mut is_static, m)?,
                ModifierKind::Final => set_flag(&mut is_final, m)?,
                ModifierKind::Native => set_flag(&mut is_native, m)?,
                ModifierKind::Synchronized => set_flag(&mut is_synchronized, m)?,
                ModifierKind::Strictfp => set_flag(&mut is_strictfp, m)?,
                ModifierKind::Abstract => {
                    if class != ClassKind::Abstract {
                        return Err((
                            m.span,
                            "abstract method is not allowed in a non-abstract class".to_string(),
                        ));
                    }
                    abstract_span = Some(m.span);
                }
                ModifierKind::Default | ModifierKind::Transient | ModifierKind::Volatile => {
                    return Err((
                        m.span,
                        format!("modifier `{}` not allowed on method", m.kind.as_str()),
                    ));
                }
            }
        }

        if let Some(span) = abstract_span {
            let other = modifiers.iter().find(|it| {
                !matches!(
                    it.kind,
                    ModifierKind::Public | ModifierKind::Protected | ModifierKind::Abstract
                )
            });
            if let Some(other) = other {
                let message = format!(
                    "illegal combination of modifiers: `abstract` and `{}`",
                    other.kind.as_str()
                );
                return Err((other.span, message));
            }
            if has_body {
                return Err((span, "abstract methods cannot have a body".to_string()));
            }
        }
        if is_native && is_strictfp {
            let span = modifiers
                .iter()
                .find(|m| m.kind == ModifierKind::Strictfp)
                .map_or(fallback_span, |m| m.span);
            return Err((
                span,
                "illegal combination of modifiers: `native` and `strictfp`".to_string(),
            ));
        }
        if has_body && is_native {
            let span = modifiers
                .iter()
                .find(|m| m.kind == ModifierKind::Native)
                .map_or(fallback_span, |m| m.span);
            return Err((span, "native methods cannot have a body".to_string()));
        }
        if !has_body && !is_native && abstract_span.is_none() {
            return Err((
                fallback_span,
                "missing method body, or declare `abstract` or `native`".to_string(),
            ));
        }

        Ok((
            Self {
                visibility: visibility.unwrap_or(Visibility::PackagePrivate),
                is_static,
                is_final,
                is_synchronized,
            },
            match (has_body, is_native) {
                (true, _) => MethodKind::Block { is_strictfp },
                (false, true) => MethodKind::Native,
                (false, false) => MethodKind::Abstract,
            },
        ))
    }

    #[cfg(test)]
    pub(crate) fn public_static() -> Self {
        Self {
            visibility: Visibility::Public,
            is_static: true,
            is_final: false,
            is_synchronized: false,
        }
    }

    pub fn visibility(self) -> Visibility {
        self.visibility
    }

    pub fn is_static(self) -> bool {
        self.is_static
    }

    pub fn is_final(self) -> bool {
        self.is_final
    }

    pub fn is_synchronized(self) -> bool {
        self.is_synchronized
    }
}

/// Validate constructor modifiers (at most one access modifier, JLS 25 §8.8.3)
/// and return the constructor's visibility.
pub fn validate_constructor_modifiers(
    modifiers: &[Modifier],
) -> Result<Visibility, (Span, String)> {
    let mut visibility = None;
    for &m in modifiers {
        match m.kind {
            ModifierKind::Public => set_visibility(&mut visibility, Visibility::Public, m)?,
            ModifierKind::Private => set_visibility(&mut visibility, Visibility::Private, m)?,
            ModifierKind::Protected => set_visibility(&mut visibility, Visibility::Protected, m)?,
            other => {
                return Err((
                    m.span,
                    format!("modifier `{}` not allowed on constructor", other.as_str()),
                ));
            }
        }
    }
    Ok(visibility.unwrap_or(Visibility::PackagePrivate))
}

/// Reject duplicate or conflicting access modifiers on a member header.
pub fn validate_no_duplicate_or_conflicting_access(
    modifiers: &[Modifier],
) -> Result<(), (Span, String)> {
    let mut visibility = None;
    let mut seen = 0u16;
    for &m in modifiers {
        match m.kind {
            ModifierKind::Public => set_visibility(&mut visibility, Visibility::Public, m)?,
            ModifierKind::Private => set_visibility(&mut visibility, Visibility::Private, m)?,
            ModifierKind::Protected => set_visibility(&mut visibility, Visibility::Protected, m)?,
            other => {
                let bit = other.bit();
                if seen & bit != 0 {
                    return Err((m.span, format!("repeated modifier `{}`", other.as_str())));
                }
                seen |= bit;
            }
        }
    }
    Ok(())
}

fn set_visibility(
    slot: &mut Option<Visibility>,
    next: Visibility,
    m: Modifier,
) -> Result<(), (Span, String)> {
    if let Some(prev) = *slot {
        let msg = if prev == next {
            format!("repeated modifier `{}`", m.kind.as_str())
        } else {
            format!("conflicting access modifier `{}`", m.kind.as_str())
        };
        return Err((m.span, msg));
    }
    *slot = Some(next);
    Ok(())
}

fn set_flag(flag: &mut bool, m: Modifier) -> Result<(), (Span, String)> {
    if *flag {
        return Err((m.span, format!("repeated modifier `{}`", m.kind.as_str())));
    }
    *flag = true;
    Ok(())
}

/// Unresolved base type parsed in a class-member or local declaration.
#[derive(Clone, Debug)]
pub enum TypeBase {
    Primitive(PrimitiveType),
    Class(ClassTypeSyntax),
}

/// Unresolved syntactic type with array dimension count (`dims == 0` for non-arrays).
#[derive(Clone, Debug)]
pub struct TypeSyntax {
    pub base: TypeBase,
    pub dims: usize,
    pub span: Span,
}

impl TypeSyntax {
    /// Add `extra` bracket pairs and extend the span to `last`, the final bracket.
    pub fn add_dims(&mut self, extra: u32, last: Span) {
        if extra > 0 {
            self.dims = self.dims.saturating_add(extra as usize);
            self.span = self.span.join(last);
        }
    }
}

#[derive(Clone, Debug)]
pub struct TypeArgumentSyntax {
    pub kind: TypeArgumentKind,
    pub span: Span,
}

/// A type argument (JLS 25 §4.5.1). Each type in it is a reference type.
#[derive(Clone, Debug)]
pub enum TypeArgumentKind {
    Type(TypeSyntax),
    /// `?`
    Unbounded,
    /// `? extends` and this type.
    Extends(TypeSyntax),
    /// `? super` and this type.
    Super(TypeSyntax),
}

/// Unresolved return type of a method declaration, or type of a class literal.
#[derive(Debug)]
pub enum ReturnTypeSyntax {
    Void(Span),
    Type(TypeSyntax),
}

/// What a declaration declares, and whether it can have subtypes and instances of its own.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClassKind {
    Open,
    Abstract,
    Final,
    Interface,
}

/// Where a class or interface is declared.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClassPlace {
    TopLevel,
    InClass,
    InInterface,
    /// In a block (JLS 25 §14.3).
    InBlock,
}

/// What the modifiers of a class or interface say.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ClassModifiers {
    pub visibility: Visibility,
    /// Also without the word, for an interface and in one (JLS 25 §8.5.1, §9.5).
    pub is_static: bool,
    pub kind: ClassKind,
}

impl ClassModifiers {
    /// Those of a declaration, whose modifiers are not repeated.
    pub fn validate(
        modifiers: &[Modifier],
        place: ClassPlace,
        is_interface: bool,
    ) -> Result<Self, (Span, String)> {
        let mut visibility = match place {
            ClassPlace::InInterface => Visibility::Public,
            ClassPlace::TopLevel | ClassPlace::InClass | ClassPlace::InBlock => {
                Visibility::PackagePrivate
            }
        };
        let mut is_static = match place {
            ClassPlace::TopLevel => false,
            ClassPlace::InClass | ClassPlace::InBlock => is_interface,
            ClassPlace::InInterface => true,
        };
        let mut kind = if is_interface {
            ClassKind::Interface
        } else {
            ClassKind::Open
        };
        for modifier in modifiers {
            let combined = match (modifier.kind, place) {
                (
                    ModifierKind::Public,
                    ClassPlace::TopLevel | ClassPlace::InClass | ClassPlace::InInterface,
                ) => {
                    visibility = Visibility::Public;
                    continue;
                }
                (ModifierKind::Protected, ClassPlace::InClass) => {
                    visibility = Visibility::Protected;
                    continue;
                }
                (ModifierKind::Private, ClassPlace::InClass) => {
                    visibility = Visibility::Private;
                    continue;
                }
                (ModifierKind::Static, ClassPlace::InClass | ClassPlace::InInterface) => {
                    is_static = true;
                    continue;
                }
                (ModifierKind::Abstract, _) => ClassKind::Abstract,
                (ModifierKind::Final, _) if !is_interface => ClassKind::Final,
                (other, _) => {
                    let noun = match (place, is_interface) {
                        (ClassPlace::InBlock, true) => "local interface",
                        (ClassPlace::InBlock, false) => "local class",
                        (_, true) => "interface",
                        (_, false) => "class",
                    };
                    let message = format!("modifier `{}` not allowed on {noun}", other.as_str());
                    return Err((modifier.span, message));
                }
            };
            match kind {
                ClassKind::Interface => {}
                ClassKind::Open => kind = combined,
                ClassKind::Abstract | ClassKind::Final => {
                    return Err((
                        modifier.span,
                        "illegal combination of modifiers: `abstract` and `final`".to_owned(),
                    ));
                }
            }
        }
        Ok(Self {
            visibility,
            is_static,
            kind,
        })
    }
}

/// Where the body of a class has a local or anonymous class.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LocalPlace {
    /// The position of the member with the declaration among [`Class::members`].
    pub member: usize,
    /// The position in the program of the local class that the same member declares before and
    /// that is in scope. If there are several, it is the last one.
    pub previous: Option<usize>,
    pub kind: LocalKind,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LocalKind {
    /// Declared by a statement.
    Named,
    /// The body of an object creation expression (JLS 25 §15.9.5).
    Anonymous,
}

/// `modifiers class Name [extends Superclass] [implements Interfaces] { ... }` or
/// `modifiers interface Name [extends Interfaces] { ... }`.
#[derive(Debug)]
pub struct Class {
    /// The position of its source unit, which its spans and lines refer to.
    pub unit: usize,
    /// The position in the program of the class whose body declares it, if it is a member
    /// class, a local one, or an anonymous one.
    pub outer: Option<usize>,
    /// Present for a local or anonymous class.
    pub local: Option<LocalPlace>,
    /// Whether it is static, explicitly or implicitly (JLS 25 §8.5.1, §9.5, §14.3).
    pub is_static: bool,
    pub span: Span,
    /// The access, which the implicit constructor shares.
    pub visibility: Visibility,
    pub kind: ClassKind,
    /// The simple name, or what messages call an anonymous class.
    pub name: String,
    /// For an anonymous class, that of the type which it extends or implements.
    pub name_span: Span,
    /// The type that `extends` names, or the class or interface before the arguments and the
    /// body of an anonymous class.
    pub superclass: Option<ClassTypeSyntax>,
    /// Whether the class is that of `e.new In() { }`. The type of `e` decides then what
    /// `superclass` names.
    pub has_qualifier: bool,
    /// The types that `implements` names, or `extends` of an interface.
    pub interfaces: Vec<ClassTypeSyntax>,
    /// Source line of the `class` or `interface` keyword, or of the `{` of an anonymous class,
    /// used by the implicit constructor and the bridge methods.
    pub line: u32,
    /// Declared fields, constructors, methods, and initializer blocks in exact
    /// textual order, without the member classes.
    pub members: Vec<ClassMember>,
    /// Whether its code contains an `assert` statement, outside the classes in its body.
    pub has_assertion: bool,
}

impl Class {
    pub fn is_anonymous(&self) -> bool {
        self.local.is_some_and(|it| it.kind == LocalKind::Anonymous)
    }

    /// Whether the member at `position` runs without an instance of the class.
    pub fn is_static_member(&self, position: usize) -> bool {
        match &self.members[position] {
            ClassMember::Field(field) => field.modifiers.is_static(),
            ClassMember::Method(method) => method.modifiers.is_static(),
            ClassMember::StaticInit(_) => true,
            ClassMember::Constructor(_) | ClassMember::InstanceInit(_) => false,
        }
    }

    /// Whether the class at `position` of the program, which the member at `member` declares, is
    /// in the arguments or the qualifier of a constructor call.
    pub fn is_in_constructor_call(&self, member: usize, position: usize) -> bool {
        let ClassMember::Constructor(constructor) = &self.members[member] else {
            return false;
        };
        let call = constructor.call.map(|it| &constructor.body[it].kind);
        let Some(StmtKind::ConstructorCall { classes, .. }) = call else {
            return false;
        };
        classes.contains(&position)
    }

    /// The flags of the declaration, with those that it has without the words.
    pub fn declared_flags(&self) -> u16 {
        let kind = match self.kind {
            ClassKind::Open => 0,
            ClassKind::Abstract => ACC_ABSTRACT,
            ClassKind::Final => ACC_FINAL,
            ClassKind::Interface => ACC_INTERFACE | ACC_ABSTRACT,
        };
        let is_static = if self.is_static { ACC_STATIC } else { 0 };
        self.visibility.flags() | is_static | kind
    }

    pub fn is_interface(&self) -> bool {
        self.kind == ClassKind::Interface
    }

    /// How a message calls the declaration.
    pub fn noun(&self) -> &'static str {
        if self.is_interface() {
            "interface"
        } else {
            "class"
        }
    }
}

/// One member inside a class body, stored in exact textual order.
#[derive(Debug)]
pub enum ClassMember {
    Field(FieldDecl),
    Constructor(ConstructorDecl),
    Method(MethodDecl),
    StaticInit(InitializerBlock),
    InstanceInit(InitializerBlock),
}

/// One declarator inside a `FieldDecl` (`name []* [= init]`).
#[derive(Debug)]
pub struct FieldDeclarator {
    pub span: Span,
    /// 1-based source line of `name`, used for a static initializer's
    /// `LineNumberTable` entry.
    pub line: u32,
    /// Bracket pairs after `name`, added to the declaration type's own.
    pub extra_dims: u32,
    pub name: Name,
    pub init: Option<VarInit>,
}

/// A class field declaration (`<modifiers> <ty> name []* [= init], ...;`).
#[derive(Debug)]
pub struct FieldDecl {
    pub span: Span,
    /// 1-based source line of the declaration's first token, used for the
    /// `LineNumberTable` entries of instance initializers.
    pub line: u32,
    pub modifiers: FieldModifiers,
    pub ty: TypeSyntax,
    pub declarators: Vec<FieldDeclarator>,
}

/// A method body, or the reason why there is none.
#[derive(Debug)]
pub enum MethodBody {
    Block {
        is_strictfp: bool,
        stmts: Vec<Stmt>,
        /// Source line of the method's closing brace (target of trailing `return`).
        close_line: u32,
    },
    Native,
    Abstract,
}

/// `@Name` or `@Name()`.
#[derive(Debug)]
pub struct Annotation {
    pub span: Span,
    pub name: QualifiedName,
}

/// A method declaration inside a class body.
#[derive(Debug)]
pub struct MethodDecl {
    pub span: Span,
    pub annotations: Vec<Annotation>,
    pub modifiers: MethodModifiers,
    pub return_type: ReturnTypeSyntax,
    pub name: Name,
    pub params: Vec<Param>,
    /// The classes of the `throws` clause.
    pub throws: Vec<ClassTypeSyntax>,
    pub body: MethodBody,
}

/// A constructor declaration inside a class body.
#[derive(Debug)]
pub struct ConstructorDecl {
    pub visibility: Visibility,
    pub name_span: Span,
    pub params: Vec<Param>,
    /// The classes of the `throws` clause.
    pub throws: Vec<ClassTypeSyntax>,
    /// Source line of the body's opening brace, used by an implicit `super()`.
    pub open_line: u32,
    pub body: Vec<Stmt>,
    /// The position in `body` of the first constructor call.
    pub call: Option<usize>,
    /// Source line of the body's closing brace (target of trailing `return`).
    pub close_line: u32,
}

/// An initializer block `{ stmt* }`, static or not.
#[derive(Debug)]
pub struct InitializerBlock {
    pub span: Span,
    pub close_line: u32,
    pub body: Vec<Stmt>,
}

/// One formal parameter: optional `final`, syntactic type, and name.
#[derive(Debug)]
pub struct Param {
    pub span: Span,
    pub is_final: bool,
    /// Whether `...` follows the type. `ty` has the dimension for it.
    pub is_variable_arity: bool,
    pub name: Name,
    pub ty: TypeSyntax,
}

/// A single statement, tagged with the source line it begins on.
#[derive(Debug)]
pub struct Stmt {
    pub span: Span,
    pub line: u32,
    pub kind: StmtKind,
}

/// One declarator inside a `LocalDecl` statement (`name []* [= init]`).
#[derive(Debug)]
pub struct LocalDeclarator {
    pub id: LocalDeclId,
    pub span: Span,
    /// 1-based source line of `name`, used for `LineNumberTable` entries.
    pub line: u32,
    /// Bracket pairs after `name`, added to the declaration type's own.
    pub extra_dims: u32,
    pub name: Name,
    pub init: Option<VarInit>,
}

/// Parser-assigned identity of one [`LocalDeclarator`], [`CatchClause`], [`TryResource`], or
/// [`EnhancedFor`] of the program. A resource that is a declaration has the identity of its
/// declarator.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct LocalDeclId(pub u32);

/// Parser-assigned identity of a `break` or `continue` statement or a `try` statement with a
/// `finally` clause.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct StatementId(pub(crate) u32);

/// `[final] <ty> name []* [= init], ...` in a block, the header of a basic `for`, or a resource.
#[derive(Debug)]
pub struct LocalDecl {
    pub is_final: bool,
    pub ty: TypeSyntax,
    pub declarators: Vec<LocalDeclarator>,
}

/// A `try` statement with one resource and no clauses. Further resources of the source are
/// statements of this kind in the block, and clauses belong to a statement around it.
#[derive(Debug)]
pub struct TryResource {
    pub id: LocalDeclId,
    pub resource: Resource,
    /// The position of the resource.
    pub span: Span,
    pub block: Vec<Stmt>,
    /// 1-based source line of the closing brace of the block in the source.
    pub close_line: u32,
}

#[derive(Debug)]
pub struct Synchronized {
    pub object: ExprId,
    pub block: Vec<Stmt>,
    /// 1-based source line of the closing brace of the block.
    pub close_line: u32,
}

/// What a `try` statement closes.
#[derive(Debug)]
pub enum Resource {
    /// A declaration of one variable, which is `final` and has an initializer.
    Declaration(LocalDecl),
    /// A name or a field access.
    Variable(ExprId),
}

/// One expression in the `init` or `update` clause of a basic `for` header,
/// carrying its source line and span for diagnostics and `LineNumberTable`.
#[derive(Debug)]
pub struct ForExpr {
    pub expr: ExprId,
    pub line: u32,
    pub span: Span,
}

/// The condition of a basic `for` header.
#[derive(Debug)]
pub struct ForCond {
    pub expr: ExprId,
    pub span: Span,
}

/// Initializer clause of a basic `for` statement.
#[derive(Debug)]
pub enum ForInit {
    None,
    LocalDecl(LocalDecl),
    Exprs(Vec<ForExpr>),
}

/// Payload of a C-style basic `for (init; cond; update) body` statement.
#[derive(Debug)]
pub struct ForStmt {
    pub init: ForInit,
    pub cond: Option<ForCond>,
    pub update: Vec<ForExpr>,
    pub body: Box<Stmt>,
}

/// What the block of a `switch` consists of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchForm {
    /// Statements after labels with `:`. A group runs into the next one.
    Groups,
    /// Labels with `->`, each before one expression statement, block, or `throw` statement.
    Rules,
}

/// One constant of a `case` label, or `default`.
#[derive(Debug)]
pub enum SwitchLabel {
    Case(ExprId),
    Default(Span),
}

/// The labels of a rule or of a statement group, and its statements. Only the last group can have
/// none.
#[derive(Debug)]
pub struct SwitchGroup {
    pub labels: Vec<SwitchLabel>,
    pub stmts: Vec<Stmt>,
}

/// A loop over the elements of an array.
#[derive(Debug)]
pub struct EnhancedFor {
    /// Identifies the variable.
    pub id: LocalDeclId,
    pub is_final: bool,
    /// With the bracket pairs after the name.
    pub ty: TypeSyntax,
    pub name: Name,
    pub array: ExprId,
    pub body: Stmt,
}

/// `catch ([final] <class> {| <class>} name) { stmt* }`
#[derive(Debug)]
pub struct CatchClause {
    /// Identifies the exception parameter.
    pub id: LocalDeclId,
    /// The line of `catch`.
    pub line: u32,
    pub is_final: bool,
    pub classes: Vec<ClassTypeSyntax>,
    pub name: Name,
    pub block: Vec<Stmt>,
}

#[derive(Debug)]
pub enum StmtKind {
    /// `;`
    Empty,
    /// `{ stmt* }`
    Block(Vec<Stmt>),
    /// `assert condition [: message];`
    Assert {
        condition: ExprId,
        message: Option<ExprId>,
    },
    /// `synchronized (object) { stmt* }`
    Synchronized(Box<Synchronized>),
    /// `[final] <ty> name [= init], ...;`
    LocalDecl(LocalDecl),
    /// The declaration of the local class or interface at this position in the program.
    LocalClass(usize),
    /// `if (cond) <then> [else <else>]`. `else if` is an `If` nested as `else_branch`.
    /// Codegen marks the enclosing `Stmt`'s line before the condition, only when
    /// the condition emits runtime code.
    If {
        cond: ExprId,
        then_branch: Box<Stmt>,
        else_branch: Option<Box<Stmt>>,
    },
    /// `while (cond) <body>`. `cond_line` is the line of the `(`.
    While {
        cond: ExprId,
        cond_line: u32,
        body: Box<Stmt>,
    },
    /// `do <body> while (cond);`. `cond_line` is the line of the `(`.
    Do {
        body: Box<Stmt>,
        cond: ExprId,
        cond_line: u32,
    },
    /// `for (init; cond; update) <body>`
    For(Box<ForStmt>),
    /// `for ([final] <ty> name : array) <body>`
    EnhancedFor(Box<EnhancedFor>),
    /// `label: <body>`
    Labeled { label: Name, body: Box<Stmt> },
    /// `break [label];`
    Break {
        id: StatementId,
        label: Option<Name>,
    },
    /// `continue [label];`
    Continue {
        id: StatementId,
        label: Option<Name>,
    },
    /// `throw expr;`
    Throw { expr: ExprId },
    /// `try { stmt* } <catches>`
    Try {
        block: Vec<Stmt>,
        catches: Vec<CatchClause>,
    },
    /// `try { stmt* } finally { stmt* }`. If the source also has `catch` clauses, the block holds
    /// a `Try` with them.
    TryFinally {
        id: StatementId,
        block: Vec<Stmt>,
        finally: Vec<Stmt>,
    },
    /// `try (resource) { stmt* }`, boxed to keep `StmtKind` small.
    TryResource(Box<TryResource>),
    /// `return [expr];`
    Return { expr: Option<ExprId> },
    /// `switch (selector) { group* }`
    Switch {
        selector: ExprId,
        form: SwitchForm,
        groups: Vec<SwitchGroup>,
    },
    /// `this(args);`, `super(args);`, or `qualifier.super(args);`. `paren_line` is the line of the `(`.
    ConstructorCall {
        callee: ConstructorCallee,
        /// The enclosing instance in `qualifier.super(args)`.
        qualifier: Option<ExprId>,
        args: Vec<ExprId>,
        paren_line: u32,
        /// The positions in the program of the classes in the qualifier and the arguments.
        classes: Range<usize>,
    },
    /// A statement expression (`Call`, `NewObject`, `Assign`, `CompoundAssign`, or
    /// `Update`).
    Expr(ExprId),
}

/// The keyword that starts a constructor call.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConstructorCallee {
    This,
    Super,
}

impl StmtKind {
    pub fn is_loop(&self) -> bool {
        matches!(
            self,
            StmtKind::While { .. }
                | StmtKind::Do { .. }
                | StmtKind::For(_)
                | StmtKind::EnhancedFor(_)
        )
    }
}

/// Stable parser-assigned identity for one expression node.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ExprId(usize);

impl ExprId {
    pub(crate) fn index(self) -> usize {
        self.0
    }
}

/// Append-only storage for every expression payload of one program.
/// Parser allocation order is child-before-parent, preserving the exact tree
/// shape while allowing semantic facts to use `ExprId` as a dense table index.
#[derive(Default, Debug)]
pub struct ExprArena {
    nodes: Vec<ExprKind>,
    anchors: Vec<Anchor>,
}

impl ExprArena {
    pub(crate) fn alloc(&mut self, kind: ExprKind, anchor: Anchor) -> ExprId {
        let id = ExprId(self.nodes.len());
        self.nodes.push(kind);
        self.anchors.push(anchor);
        id
    }

    /// The source line of `id` in stack traces.
    pub(crate) fn line(&self, id: ExprId) -> u32 {
        self.anchors[id.index()].line
    }

    /// The position of `id` in diagnostics.
    pub(crate) fn span(&self, id: ExprId) -> Span {
        self.anchors[id.index()].span
    }

    pub(crate) fn identity(&self) -> (usize, usize) {
        (self.nodes.as_ptr() as usize, self.nodes.len())
    }

    pub(crate) fn len(&self) -> usize {
        self.nodes.len()
    }

    /// The line of the first token of an expression.
    pub(crate) fn first_line(&self, mut expr: ExprId) -> u32 {
        loop {
            expr = match self[expr] {
                ExprKind::Binary { left, .. }
                | ExprKind::Compare { left, .. }
                | ExprKind::Logical { left, .. } => left,
                ExprKind::Conditional { cond, .. } => cond,
                ExprKind::InstanceOf { expr, .. } => expr,
                ExprKind::Assign { target, .. }
                | ExprKind::CompoundAssign { target, .. }
                | ExprKind::Update {
                    form: UpdateForm::Postfix,
                    target,
                    ..
                }
                | ExprKind::Call { target, .. } => target,
                ExprKind::Index { array, .. } => array,
                ExprKind::Select { qualifier, .. } => qualifier,
                _ => return self.line(expr),
            };
        }
    }

    /// Strip any surrounding `ExprKind::Paren` wrappers and return the inner node.
    pub(crate) fn unwrap_parens(&self, mut expr: ExprId) -> ExprId {
        while let ExprKind::Paren(inner) = self[expr] {
            expr = inner;
        }
        expr
    }

    /// Whether `expr` is `this` without a class name, parenthesized or not.
    pub(crate) fn is_this(&self, expr: ExprId) -> bool {
        matches!(self[self.unwrap_parens(expr)], ExprKind::This(None))
    }
}

impl std::ops::Index<ExprId> for ExprArena {
    type Output = ExprKind;

    fn index(&self, id: ExprId) -> &Self::Output {
        &self.nodes[id.index()]
    }
}

/// Stable parser-assigned identity for one array initializer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ArrayInitId(pub u32);

/// `{ element, ... }` in a declarator, another array initializer, or `new T[] {}`.
#[derive(Debug)]
pub struct ArrayInit {
    pub span: Span,
    pub elements: Vec<VarInit>,
}

/// Append-only storage for every array initializer of one program.
#[derive(Default, Debug)]
pub struct ArrayInitArena {
    nodes: Vec<ArrayInit>,
}

impl ArrayInitArena {
    pub(crate) fn alloc(&mut self, init: ArrayInit) -> ArrayInitId {
        let index = u32::try_from(self.nodes.len()).expect("array initializer count fits in u32");
        self.nodes.push(init);
        ArrayInitId(index)
    }

    pub(crate) fn len(&self) -> usize {
        self.nodes.len()
    }
}

impl std::ops::Index<ArrayInitId> for ArrayInitArena {
    type Output = ArrayInit;

    fn index(&self, id: ArrayInitId) -> &Self::Output {
        &self.nodes[id.0 as usize]
    }
}

/// A variable or array element initializer. Array initializers are not
/// expressions, so they cannot appear anywhere else.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VarInit {
    Expr(ExprId),
    ArrayInit(ArrayInitId),
}

/// An object creation expression `new C(args)`, `new C(args) { ... }`, or
/// `qualifier.new C(args)`.
#[derive(Debug)]
pub struct NewObjectExpr {
    /// The enclosing instance. With it, `class` is a simple name.
    pub qualifier: Option<ExprId>,
    pub class: ClassTypeSyntax,
    pub args: Vec<ExprId>,
    /// The position in the program of the anonymous class that a body declares.
    pub body: Option<usize>,
}

/// An array creation expression.
#[derive(Debug)]
pub struct NewArrayExpr {
    pub base: TypeBase,
    pub base_span: Span,
    pub kind: NewArrayKind,
}

#[derive(Debug)]
pub enum NewArrayKind {
    /// `new T[e1]...[en][]...[]`, with at least one dimension expression.
    Dims {
        dim_exprs: Vec<ExprId>,
        empty_dims: u32,
    },
    /// `new T[]...[] { ... }`.
    Init { dims: u32, init: ArrayInitId },
}

/// Unary prefix operators (`+`, `-`, `~`, `!`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UnaryOp {
    Plus,
    Neg,
    BitNot,
    Not,
}

/// Increment or decrement update operator (`++`, `--`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UpdateOp {
    Inc,
    Dec,
}

/// Prefix (`++x`) versus postfix (`x++`) evaluation form.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UpdateForm {
    Prefix,
    Postfix,
}

/// Expression payload. Recursive children are stable arena indices.
#[derive(Debug)]
pub enum ExprKind {
    /// An `int` literal, already parsed to its 32-bit value.
    IntLit(i32),
    /// A `long` literal (`123L`).
    LongLit(i64),
    /// A `float` literal (`1.5f`).
    FloatLit(f32),
    /// A `double` literal (`1.5`, `1e9`).
    DoubleLit(f64),
    /// A `boolean` literal (`true`/`false`).
    BoolLit(bool),
    /// The `null` literal (JLS 25 §3.10.8).
    NullLit,
    /// A character literal (`'a'`), stored as its UTF-16 code unit. Its static
    /// type is `char`; it loads by magnitude like an `int`.
    CharLit(u16),
    /// A string literal or text block, decoded to lossless UTF-16 code units.
    StringLit(JavaString),
    /// A class literal `Type.class` or `void.class`.
    ClassLiteral(Box<ReturnTypeSyntax>),
    /// A reference to a local variable, parameter, or field by name.
    Name(Name),
    /// The current object, `this`, or with a name `C` the instance of an enclosing class, `C.this`.
    This(Option<Box<QualifiedName>>),
    /// `super`, or `I.super` for an interface `I`, which is only the qualifier of a `Select`.
    Super(Option<Box<QualifiedName>>),
    /// A member selection on a name or any other primary (`ClassName.field`, `a[0].length`).
    Select { qualifier: ExprId, name: Name },
    /// An array element access `array[index]`.
    Index { array: ExprId, index: ExprId },
    /// An object creation expression, boxed to keep the payload enum small.
    NewObject(Box<NewObjectExpr>),
    /// An array creation expression, boxed to keep the payload enum small.
    NewArray(Box<NewArrayExpr>),
    /// Unary prefix operator (`+x`, `-x`, `~x`, `!x`).
    Unary { op: UnaryOp, expr: ExprId },
    /// A parenthesized expression, preserved in the AST as parsed grouping.
    Paren(ExprId),
    /// A cast `(Type) expr` to a primitive type.
    Cast { ty: PrimitiveType, expr: ExprId },
    /// A cast `(Type) expr` to a class, interface, or array type.
    ReferenceCast { ty: Box<TypeSyntax>, expr: ExprId },
    /// `expr instanceof Type`, which has the value `false` for `null`.
    InstanceOf { expr: ExprId, ty: Box<TypeSyntax> },
    /// A binary arithmetic / bitwise / shift expression.
    Binary {
        op: BinOp,
        left: ExprId,
        right: ExprId,
    },
    /// A relational / equality comparison (`< <= > >= == !=`). Its static type is
    /// `boolean`; codegen lowers it either as a conditional branch (condition
    /// context) or as a materialized 0/1 (value context).
    Compare {
        op: CmpOp,
        left: ExprId,
        right: ExprId,
    },
    /// Short-circuit `&&` / `||`. Distinct from the bitwise `Binary { And | Or }`
    /// on booleans (those push both operands and emit `iand`/`ior`); these lower
    /// to a jump chain and never evaluate the right operand when the left already
    /// decides the result, preserving Java short-circuit semantics.
    Logical {
        op: LogOp,
        left: ExprId,
        right: ExprId,
    },
    /// Conditional expression `cond ? then_expr : else_expr`.
    Conditional {
        cond: ExprId,
        then_expr: ExprId,
        else_expr: ExprId,
    },
    /// Plain assignment `target = value`.
    Assign { target: ExprId, value: ExprId },
    /// Compound assignment `target <op>= value`.
    CompoundAssign {
        op: BinOp,
        target: ExprId,
        value: ExprId,
    },
    /// Prefix or postfix increment/decrement (`++x`, `--x`, `x++`, `x--`).
    Update {
        op: UpdateOp,
        form: UpdateForm,
        target: ExprId,
    },
    /// A method invocation. The target is a `Name` or a `Select` whose qualifier
    /// may be any primary; semantic analysis resolves what it invokes.
    Call { target: ExprId, args: Vec<ExprId> },
}

/// The two short-circuit logical operators. Their operands are `boolean`; the
/// result is `boolean`, lowered as a conditional jump chain rather than stack ops.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LogOp {
    And, // &&
    Or,  // ||
}

/// The binary operators of the subset: arithmetic, bitwise, and shift. All are
/// left-associative. Comparisons live in their own `CmpOp`/`ExprKind::Compare` and
/// short-circuit `&&`/`||` in `LogOp`/`ExprKind::Logical` (all lower to branches, not
/// stack ops). The bitwise `And`/`Or` here are the non-short-circuit `&`/`|`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    And,  // &
    Or,   // |
    Xor,  // ^
    Shl,  // <<
    Shr,  // >>
    UShr, // >>>
}

impl BinOp {
    /// Whether this is a shift operator. Shifts promote each operand independently;
    /// lowering adapts a promoted `long` distance to the JVM's `int` stack input.
    pub fn is_shift(self) -> bool {
        matches!(self, BinOp::Shl | BinOp::Shr | BinOp::UShr)
    }
}

/// Relational and equality operators. Numeric operands undergo binary numeric
/// promotion (`boolean` and reference/`null` `==`/`!=` bypass numeric promotion);
/// the result is always `boolean`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CmpOp {
    Lt, // <
    Le, // <=
    Gt, // >
    Ge, // >=
    Eq, // ==
    Ne, // !=
}
