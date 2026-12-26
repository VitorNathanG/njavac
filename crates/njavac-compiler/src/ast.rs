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

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::hash_map::Entry;
use std::num::NonZeroU8;
use std::ops::Range;
use std::sync::Arc;

use crate::fxhash::{FxHashMap, FxHashSet};
use crate::java_string::JavaString;
use crate::library::{
    ACC_ABSTRACT, ACC_FINAL, ACC_INTERFACE, ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC,
    Access, Body, CaptureId, CapturedParameter, ClassFileRecord, ErasedType, FieldRecord,
    Hierarchy, InducedPart, InducedTypes, InnerClassRecord, JAVA_LANG_OBJECT, JAVA_LANG_STRING,
    LevelArguments, Library, LibraryClassId, LibraryError, MethodNames, MethodRecord, Nesting,
    Origin, SeenSupertype, SourceClasses, Supertype, TypeArgument, UsedClasses, View,
};
use crate::span::{Anchor, Span};

/// One source-level name occurrence.
#[derive(Clone, Debug)]
pub struct Name {
    pub text: String,
    pub span: Span,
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
#[derive(Debug)]
pub enum TypeBase {
    Primitive(PrimitiveType),
    Named(QualifiedName),
}

/// Unresolved syntactic type with array dimension count (`dims == 0` for non-arrays).
#[derive(Debug)]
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
    /// An anonymous class in the arguments or the qualifier of a constructor call, where the
    /// object of the class around it is not constructed (JLS 25 §8.8.7).
    InConstructorCall,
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
    pub superclass: Option<QualifiedName>,
    /// Whether the class is that of `e.new In() { }`. The type of `e` decides then what
    /// `superclass` names.
    pub has_qualifier: bool,
    /// The types that `implements` names, or `extends` of an interface.
    pub interfaces: Vec<QualifiedName>,
    /// Source line of the `class` or `interface` keyword, or of the `{` of an anonymous class,
    /// used by the implicit constructor and the bridge methods.
    pub line: u32,
    /// Declared fields, constructors, methods, and initializer blocks in exact
    /// textual order, without the member classes.
    pub members: Vec<ClassMember>,
    /// Whether its code contains an `assert` statement, outside the classes in its body.
    pub has_assertion: bool,
    /// The expressions of its body.
    pub exprs: ExprRange,
}

impl Class {
    pub fn is_anonymous(&self) -> bool {
        self.local.is_some_and(|it| it.kind != LocalKind::Named)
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
    pub throws: Vec<QualifiedName>,
    pub body: MethodBody,
}

/// A constructor declaration inside a class body.
#[derive(Debug)]
pub struct ConstructorDecl {
    pub visibility: Visibility,
    pub name_span: Span,
    pub params: Vec<Param>,
    /// The classes of the `throws` clause.
    pub throws: Vec<QualifiedName>,
    /// Source line of the body's opening brace, used by an implicit `super()`.
    pub open_line: u32,
    pub body: Vec<Stmt>,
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

/// A primitive Java type. This copyable leaf keeps numeric promotion and opcode
/// selection cheap without creating a second semantic type universe.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PrimitiveType {
    Int,
    Long,
    Float,
    Double,
    Boolean,
    Char,
    Byte,
    Short,
}

impl PrimitiveType {
    pub fn width(self) -> u16 {
        match self {
            PrimitiveType::Long | PrimitiveType::Double => 2,
            _ => 1,
        }
    }

    pub fn is_numeric(self) -> bool {
        self != PrimitiveType::Boolean
    }

    pub fn is_integral(self) -> bool {
        matches!(
            self,
            PrimitiveType::Int
                | PrimitiveType::Long
                | PrimitiveType::Char
                | PrimitiveType::Byte
                | PrimitiveType::Short
        )
    }

    /// The binary name of the class that boxes a value (JLS 25 §5.1.7).
    pub(crate) fn wrapper_name(self) -> &'static str {
        match self {
            PrimitiveType::Boolean => "java/lang/Boolean",
            PrimitiveType::Byte => "java/lang/Byte",
            PrimitiveType::Char => "java/lang/Character",
            PrimitiveType::Short => "java/lang/Short",
            PrimitiveType::Int => "java/lang/Integer",
            PrimitiveType::Long => "java/lang/Long",
            PrimitiveType::Float => "java/lang/Float",
            PrimitiveType::Double => "java/lang/Double",
        }
    }

    pub(crate) fn source_name(self) -> &'static str {
        match self {
            PrimitiveType::Int => "int",
            PrimitiveType::Long => "long",
            PrimitiveType::Float => "float",
            PrimitiveType::Double => "double",
            PrimitiveType::Boolean => "boolean",
            PrimitiveType::Char => "char",
            PrimitiveType::Byte => "byte",
            PrimitiveType::Short => "short",
        }
    }

    fn descriptor_str(self) -> &'static str {
        match self {
            PrimitiveType::Int => "I",
            PrimitiveType::Long => "J",
            PrimitiveType::Float => "F",
            PrimitiveType::Double => "D",
            PrimitiveType::Boolean => "Z",
            PrimitiveType::Char => "C",
            PrimitiveType::Byte => "B",
            PrimitiveType::Short => "S",
        }
    }
}

/// Index of a class declared in source, valid in the `ClassTable` that issued it.
/// Stored as bytes so that it does not raise the alignment of `Type`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ClassId([u8; 2]);

impl ClassId {
    pub(crate) fn index(self) -> usize {
        usize::from(u16::from_ne_bytes(self.0))
    }
}

/// The classes of one compilation: those declared in source, in the order of the
/// program, and those it uses from the library.
#[derive(Debug)]
pub struct ClassTable<'l> {
    entries: Vec<ClassEntry>,
    by_name: FxHashMap<String, ClassId>,
    /// The packages of the source units, and those that contain them.
    packages: FxHashMap<String, PackageKind>,
    library: UsedClasses<'l>,
    /// The class `Object` alone.
    object: OnceCell<Hierarchy>,
    intersections: RefCell<Interned<Intersection>>,
    /// The class or interface that an intersection type induces in a package.
    induced: RefCell<FxHashMap<(IntersectionId, String), Arc<InducedClass>>>,
    arguments: RefCell<Interned<Vec<LevelArguments>>>,
    /// The number of the next capture.
    next_capture: Cell<u32>,
}

/// The different values of one kind in a compilation, in the order of their first use.
#[derive(Debug)]
struct Interned<T> {
    values: Vec<Arc<T>>,
    ids: FxHashMap<Arc<T>, InternedId>,
}

impl<T> Default for Interned<T> {
    fn default() -> Self {
        Self {
            values: Vec::new(),
            ids: FxHashMap::default(),
        }
    }
}

impl<T: Eq + std::hash::Hash> Interned<T> {
    fn get(&self, id: InternedId) -> Arc<T> {
        Arc::clone(&self.values[usize::from(u16::from_ne_bytes(id.0))])
    }

    /// The identifier of `value`, which is the same for equal ones. Nothing for a new value if
    /// there are too many.
    fn add(&mut self, value: T) -> Option<InternedId> {
        if let Some(&id) = self.ids.get(&value) {
            return Some(id);
        }
        let id = InternedId(u16::try_from(self.values.len()).ok()?.to_ne_bytes());
        let value = Arc::new(value);
        self.values.push(Arc::clone(&value));
        self.ids.insert(value, id);
        Some(id)
    }
}

#[derive(Debug)]
struct ClassEntry {
    /// The binary name with slashes.
    name: String,
    /// The name with the package and the enclosing classes, as in source.
    source_name: String,
    /// Those of the class file.
    flags: u16,
    /// The class whose body declares it.
    outer: Option<ClassId>,
    /// The class of the immediately enclosing instance, if it is an inner class with one (JLS 25
    /// §8.1.3).
    instance_outer: Option<ClassId>,
    /// Present for a local or anonymous class.
    local: Option<LocalScope>,
    /// The nested classes among those that enclose it, each after its own enclosing one, the
    /// class itself if it is nested, and its member classes.
    inner_classes: Vec<InnerClassRecord>,
    /// Nothing as long as the class is not resolved, and for one without clauses.
    parents: OnceCell<Parents>,
    /// The declarations, made when they are first needed.
    record: OnceCell<Arc<ClassFileRecord>>,
    hierarchy: OnceCell<Hierarchy>,
    is_left_out: Cell<bool>,
}

impl ClassEntry {
    /// The entry for the class itself and its position, if it is a nested class.
    fn own_inner_class(&self) -> Option<(usize, &InnerClassRecord)> {
        self.outer?;
        let mut entries = self.inner_classes.iter().enumerate();
        entries.find(|(_, it)| it.class == self.name)
    }
}

/// The place of a local or anonymous class.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LocalScope {
    /// The next local class outwards that is in scope there in the same member.
    pub(crate) previous: Option<ClassId>,
    pub(crate) context: LocalContext,
}

/// Which objects the code around a local or anonymous class has.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum LocalContext {
    /// One of the class that contains the declaration.
    Instance,
    /// None of that class, but those of the classes around it: in a constructor call, which is
    /// no static context (JLS 25 §8.1.3, §8.8.7).
    ConstructorCall,
    Static,
}

/// The direct supertypes of a source class.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Parents {
    pub(crate) superclass: ClassType,
    /// The direct superinterfaces in textual order.
    pub(crate) interfaces: Vec<ClassType>,
}

impl Parents {
    /// Those of a class without clauses.
    pub(crate) const NONE: Self = Self {
        superclass: ClassType::Object,
        interfaces: Vec::new(),
    };
}

/// The fields and the methods without the constructors that a source class declares, in
/// textual order.
#[derive(Debug)]
pub(crate) struct SourceMembers {
    pub(crate) class: ClassId,
    pub(crate) fields: Vec<FieldRecord>,
    pub(crate) methods: Vec<MethodRecord>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PackageKind {
    Declared,
    /// Only packages below it are declared.
    Enclosing,
}

/// The binary name with slashes of the class or package `name` in `package`.
pub fn join_package(package: &str, name: &str) -> String {
    if package.is_empty() {
        name.to_owned()
    } else {
        format!("{package}/{name}")
    }
}

#[cfg(test)]
impl Default for ClassTable<'static> {
    /// A table with the standard library of the tests.
    fn default() -> Self {
        Self::new(crate::test_library::standard())
    }
}

/// Why a class cannot be added to a [`ClassTable`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassTableError {
    Full,
    Duplicate,
    /// A source package has the name of the class (JLS 25 §7.1).
    Package,
}

impl<'l> ClassTable<'l> {
    pub fn new(library: &'l Library) -> Self {
        Self {
            entries: Vec::new(),
            by_name: FxHashMap::default(),
            packages: FxHashMap::default(),
            library: UsedClasses::new(library),
            object: OnceCell::new(),
            intersections: RefCell::default(),
            induced: RefCell::default(),
            arguments: RefCell::default(),
            next_capture: Cell::new(0),
        }
    }

    pub(crate) fn library(&self) -> &UsedClasses<'l> {
        &self.library
    }

    pub(crate) fn intersection(&self, id: IntersectionId) -> Arc<Intersection> {
        self.intersections.borrow().get(id.0)
    }

    /// The identifier of an intersection type, which is the same for equal ones.
    pub(crate) fn add_intersection(
        &self,
        intersection: Intersection,
    ) -> Result<IntersectionId, LibraryError> {
        let id = self.intersections.borrow_mut().add(intersection);
        id.map(IntersectionId).ok_or_else(|| {
            let reason = "the program uses too many intersection types";
            self.library.library().error(reason.to_owned())
        })
    }

    /// The class or interface that the intersection type induces in `package` (JLS 25 §4.9). It has
    /// the parts as its direct supertypes and declares nothing. No name finds it. `is_subtype` tells
    /// whether it is known that one erased type is a subtype of another one.
    pub(crate) fn induced_class(
        &self,
        id: IntersectionId,
        package: &str,
        is_subtype: &dyn Fn(&ErasedType, &ErasedType) -> bool,
    ) -> Result<Arc<InducedClass>, LibraryError> {
        let key = (id, package.to_owned());
        if let Some(known) = self.induced.borrow().get(&key) {
            return Ok(Arc::clone(known));
        }
        let intersection = self.intersection(id);
        let parts = intersection.parts().map(|it| self.induced_part(it));
        let parts = parts.collect::<Result<Vec<_>, _>>()?;
        let induced = InducedTypes::of(&parts, is_subtype);
        // No class has such a name (JVMS 25 §4.2.2).
        let name = join_package(package, ";");
        let name_of = |part: &ClassUse| part.class.internal_name(self).to_owned();
        let is_interface = intersection.class.class == ClassType::Object;
        let record = ClassFileRecord::declared(
            name.clone(),
            if is_interface { ACC_INTERFACE } else { 0 },
            name_of(&intersection.class),
            intersection.interfaces.iter().map(name_of).collect(),
            Nesting {
                top_level: name,
                inner_classes: Vec::new(),
            },
        );
        let record = Arc::new(record.with_parameters(induced.parameters));
        let library = self.library.library();
        let links = &induced.links;
        let types = self.with_sources(|it| library.supertypes_of_induced(&record, it, links))?;
        let class = self.library.add_unnamed(record, Hierarchy::new(types))?;
        let class = Arc::new(InducedClass {
            class: ClassType::Library(class),
            captured: induced.captured,
        });
        self.induced.borrow_mut().insert(key, Arc::clone(&class));
        Ok(class)
    }

    /// The type in which an expression of the intersection type selects members: `induced`, the class
    /// that it induces, with the type variables of a new capture of each part.
    pub(crate) fn induced_type(
        &self,
        id: IntersectionId,
        induced: &InducedClass,
    ) -> Result<ClassUse, LibraryError> {
        if induced.captured.is_empty() {
            return Ok(ClassUse::named(induced.class));
        }
        let capture = |part| Ok(self.induced_part(part)?.types(self.new_capture(part)));
        let intersection = self.intersection(id);
        let types = intersection.parts().map(capture);
        let types = types.collect::<Result<Vec<_>, LibraryError>>()?;
        let captured = induced.captured.iter();
        let arguments = captured.map(|it| types[it.part][it.position].1.clone());
        let level = LevelArguments {
            name_length: induced.class.internal_name(self).len(),
            arguments: arguments.map(TypeArgument::Exact).collect(),
        };
        Ok(ClassUse {
            class: induced.class,
            arguments: self.add_arguments(vec![level]),
        })
    }

    fn induced_part(&self, part: ClassUse) -> Result<InducedPart<'_>, LibraryError> {
        Ok(InducedPart {
            class: &self.supertypes(part.class)?[0],
            view: self.own_view(part)?,
            levels: match part.arguments {
                TypeArguments::Known(id) => Some(self.arguments(id)),
                TypeArguments::None | TypeArguments::Given | TypeArguments::Perhaps => None,
            },
        })
    }

    pub(crate) fn arguments(&self, id: ArgumentsId) -> Arc<Vec<LevelArguments>> {
        self.arguments.borrow().get(id.0)
    }

    /// The type arguments `arguments`. Too many different ones count as not known.
    pub(crate) fn add_arguments(&self, arguments: Vec<LevelArguments>) -> TypeArguments {
        let id = self.arguments.borrow_mut().add(arguments);
        id.map_or(TypeArguments::Given, |id| {
            TypeArguments::Known(ArgumentsId(id))
        })
    }

    /// The identity of the capture of `ty`, a type in which an expression selects members. Without
    /// known type arguments it has no type variables, and any identity will do.
    pub(crate) fn new_capture(&self, ty: ClassUse) -> CaptureId {
        let number = self.next_capture.get();
        if let TypeArguments::Known(_) = ty.arguments {
            self.next_capture.set(number + 1);
        }
        CaptureId::Selection(number)
    }

    pub(crate) fn next_capture(&self) -> u32 {
        self.next_capture.get()
    }

    /// Make `number` that of the next capture, and return the one that it replaces.
    pub(crate) fn replace_next_capture(&self, number: u32) -> u32 {
        self.next_capture.replace(number)
    }

    /// Whether a type of `class` can be raw or have type arguments (JLS 25 §4.8). Its supertypes
    /// are not needed.
    pub(crate) fn has_raw_type(&self, class: ClassType) -> Result<bool, LibraryError> {
        Ok(self.own_view(ClassUse::named(class))? != View::NotRaw)
    }

    /// How the type `ty` sees its own class. The supertypes are not needed.
    pub(crate) fn own_view(&self, ty: ClassUse) -> Result<View, LibraryError> {
        Ok(match ty.arguments {
            TypeArguments::Given | TypeArguments::Known(_) => View::NotRaw,
            TypeArguments::Perhaps => View::Undecided,
            TypeArguments::None => {
                let library = self.library.library();
                let is_source = |name: &str| self.find(name).is_some();
                library.view_without_arguments(self.record(ty.class)?, &is_source)?
            }
        })
    }

    /// How the type `ty` sees the one at `position` of the hierarchy of its class (JLS 25 §4.8,
    /// §4.10.2), and the types that it then gives the type parameters.
    pub(crate) fn seen(
        &self,
        ty: ClassUse,
        position: usize,
    ) -> Result<(View, &SeenSupertype), LibraryError> {
        let hierarchy = self.hierarchy(ty.class)?;
        let raw = || hierarchy.seen(false, position);
        let with_arguments = || hierarchy.seen(true, position);
        Ok(match ty.arguments {
            TypeArguments::None => (raw().view, raw()),
            TypeArguments::Given | TypeArguments::Known(_) => {
                (with_arguments().view, with_arguments())
            }
            TypeArguments::Perhaps if raw().view == with_arguments().view => (raw().view, raw()),
            TypeArguments::Perhaps => (View::Undecided, raw()),
        })
    }

    /// The class itself and then each of its supertypes once, of which `Object` is the last one.
    pub(crate) fn supertypes(&self, class: ClassType) -> Result<&[Supertype], LibraryError> {
        Ok(&self.hierarchy(class)?.types)
    }

    /// What `search` gives for the source classes.
    fn with_sources<T>(&self, search: impl FnOnce(SourceClasses<'_>) -> T) -> T {
        search(SourceClasses {
            has: &|name| self.find(name).is_some(),
            record_of: &|name| {
                let class = self.find(name)?;
                Some(Arc::clone(self.source_record(class)))
            },
            is_in_local: &|name| self.find(name).is_some_and(|it| self.is_in_local(it)),
        })
    }

    /// The class with its supertypes, as `supertypes` gives them.
    pub(crate) fn hierarchy(&self, class: ClassType) -> Result<&Hierarchy, LibraryError> {
        match class {
            ClassType::Library(class) => self.with_sources(|it| self.library.hierarchy(class, it)),
            ClassType::String => {
                let class = self.library.require(JAVA_LANG_STRING)?;
                self.with_sources(|it| self.library.hierarchy(class, it))
            }
            ClassType::Source(class) => {
                let entry = &self.entries[class.index()];
                if let Some(known) = entry.hierarchy.get() {
                    return Ok(known);
                }
                let library = self.library.library();
                let record = self.source_record(class);
                let found = self.with_sources(|it| library.supertypes(record, it))?;
                Ok(entry.hierarchy.get_or_init(|| Hierarchy::new(found)))
            }
            ClassType::Object => {
                if let Some(known) = self.object.get() {
                    return Ok(known);
                }
                let library = self.library.library();
                let object = library.object()?;
                let found = self.with_sources(|it| library.supertypes(object, it))?;
                Ok(self.object.get_or_init(|| Hierarchy::new(found)))
            }
        }
    }

    /// The declarations of a class.
    pub(crate) fn record(&self, class: ClassType) -> Result<&ClassFileRecord, LibraryError> {
        let library = &self.library;
        Ok(match class {
            ClassType::Library(class) => library.record(class),
            ClassType::String => library.record(library.require(JAVA_LANG_STRING)?),
            ClassType::Source(class) => self.source_record(class),
            ClassType::Object => library.library().object()?,
        })
    }

    /// The class with a binary name that a class file or a record has.
    pub(crate) fn class_type(&self, name: &str) -> Result<ClassType, LibraryError> {
        Ok(match name {
            JAVA_LANG_OBJECT => ClassType::Object,
            JAVA_LANG_STRING => ClassType::String,
            _ => match self.find(name) {
                Some(class) => ClassType::Source(class),
                None => ClassType::Library(self.library.require(name)?),
            },
        })
    }

    /// The direct supertypes, which are those of a class without clauses until they are set.
    pub(crate) fn parents(&self, class: ClassId) -> &Parents {
        static NONE: Parents = Parents::NONE;
        let parents = self.entries[class.index()].parents.get();
        parents.unwrap_or(&NONE)
    }

    pub(crate) fn superclass(&self, class: ClassId) -> ClassType {
        self.parents(class).superclass
    }

    /// Set the direct supertypes of a class whose supertypes nobody has asked for.
    pub(crate) fn set_parents(&self, class: ClassId, parents: Parents) {
        let entry = &self.entries[class.index()];
        assert!(
            entry.record.get().is_none(),
            "the supertypes are used already"
        );
        let parents = entry.parents.set(parents);
        parents.expect("the supertypes are set once");
    }

    pub(crate) fn source_record(&self, class: ClassId) -> &Arc<ClassFileRecord> {
        let entry = &self.entries[class.index()];
        entry.record.get_or_init(|| {
            let name_of = |class: &ClassType| class.internal_name(self).to_owned();
            let parents = self.parents(class);
            Arc::new(ClassFileRecord::declared(
                entry.name.clone(),
                entry.flags,
                name_of(&parents.superclass),
                parents.interfaces.iter().map(name_of).collect(),
                self.nesting(class),
            ))
        })
    }

    /// The top-level class of `class`, and the entries for the member and local classes in it.
    pub(crate) fn nesting(&self, class: ClassId) -> Nesting {
        Nesting {
            top_level: self.internal_name(self.outermost(class)).to_owned(),
            inner_classes: self.entries[class.index()].inner_classes.clone(),
        }
    }

    /// Whether the class has a resolved supertype other than `Object`.
    pub(crate) fn has_supertypes(&self, class: ClassId) -> bool {
        *self.parents(class) != Parents::NONE
    }

    /// Record that the superclass of the anonymous class, or of one around it, is not known.
    pub(crate) fn leave_out(&self, class: ClassId) {
        self.entries[class.index()].is_left_out.set(true);
    }

    /// Whether the analysis takes place without the class, because its superclass is not known.
    pub(crate) fn is_left_out(&self, class: ClassId) -> bool {
        self.entries[class.index()].is_left_out.get()
    }

    /// Add the members to the declarations of source classes. The supertypes that were
    /// found before are forgotten, because they lack them.
    pub(crate) fn set_members(&mut self, members: Vec<SourceMembers>) {
        assert!(
            self.induced.get_mut().is_empty(),
            "the hierarchy of an induced type cannot be found again"
        );
        self.library.clear_hierarchies();
        for entry in &mut self.entries {
            entry.hierarchy.take();
        }
        for SourceMembers {
            class,
            fields,
            methods,
        } in members
        {
            self.source_record(class);
            let record = self.entries[class.index()].record.get_mut();
            let record = record.and_then(Arc::get_mut);
            let record = record.expect("the table alone has the record");
            record.fields = fields;
            record.methods = methods;
            record.method_names = MethodNames::default();
        }
    }

    /// Declare a named package, whose name has slashes. Return the class that has the
    /// name of the package or of one that contains it, if there is one (JLS 25 §7.1).
    pub fn declare_package(&mut self, package: &str) -> Result<(), ClassId> {
        for (end, _) in package.match_indices('/') {
            let enclosing = &package[..end];
            self.check_package_name(enclosing)?;
            self.packages
                .entry(enclosing.to_owned())
                .or_insert(PackageKind::Enclosing);
        }
        self.check_package_name(package)?;
        self.packages
            .insert(package.to_owned(), PackageKind::Declared);
        Ok(())
    }

    /// A class of the unnamed package can have the name of a package.
    fn check_package_name(&self, package: &str) -> Result<(), ClassId> {
        match self.find_top_level(package) {
            Some(class) if package.contains('/') => Err(class),
            _ => Ok(()),
        }
    }

    /// Whether a source unit declares `package`, whose name has slashes.
    pub fn is_source_package(&self, package: &str) -> bool {
        self.packages.get(package) == Some(&PackageKind::Declared)
    }

    /// Declare a top-level class of `package`, whose name has slashes and can be empty.
    /// `flags` are those of the declaration.
    pub fn declare(
        &mut self,
        package: &str,
        name: &str,
        flags: u16,
    ) -> Result<ClassId, ClassTableError> {
        let name = join_package(package, name);
        if !package.is_empty() && self.packages.contains_key(&name) {
            return Err(ClassTableError::Package);
        }
        let source_name = name.replace('/', ".");
        self.add(name, source_name, flags)
    }

    /// Declare a member class of `outer`. `flags` are those of the declaration.
    pub fn declare_member(
        &mut self,
        outer: ClassId,
        simple_name: &str,
        flags: u16,
    ) -> Result<ClassId, ClassTableError> {
        if self.is_enclosing_name(outer, simple_name) {
            return Err(ClassTableError::Duplicate);
        }
        let outer_entry = &self.entries[outer.index()];
        let name = format!("{}${simple_name}", outer_entry.name);
        let source_name = format!("{}.{simple_name}", outer_entry.source_name);
        let entry = InnerClassRecord {
            class: name,
            outer: Some(outer_entry.name.clone()),
            name: Some(simple_name.to_owned()),
            flags,
        };
        let class = self.add_nested(outer, source_name, entry.clone())?;
        self.entries[outer.index()].inner_classes.push(entry);
        if flags & ACC_STATIC == 0 {
            self.entries[class.index()].instance_outer = Some(outer);
        }
        Ok(class)
    }

    /// Declare a local class in a member of `outer`. `flags` are those of the declaration, and
    /// `taken` are the binary names of other classes of the source, which can be declared later.
    /// An anonymous class has no simple name.
    pub(crate) fn declare_local(
        &mut self,
        outer: ClassId,
        simple_name: Option<&str>,
        source_name: &str,
        flags: u16,
        scope: LocalScope,
        taken: &FxHashSet<String>,
    ) -> Result<ClassId, ClassTableError> {
        if simple_name.is_some_and(|name| {
            self.is_enclosing_name(outer, name) || self.find_local(scope.previous, name).is_some()
        }) {
            return Err(ClassTableError::Duplicate);
        }
        let outer_name = self.internal_name(outer);
        let suffix = simple_name.unwrap_or_default();
        // JLS 25 §13.1 leaves the number open.
        let mut names = (1..).map(|number: u32| format!("{outer_name}${number}{suffix}"));
        let name = names.find(|it| !self.by_name.contains_key(it) && !taken.contains(it));
        let entry = InnerClassRecord {
            class: name.expect("there are more numbers than classes"),
            outer: None,
            name: simple_name.map(str::to_owned),
            flags,
        };
        let class = self.add_nested(outer, source_name.to_owned(), entry)?;
        let instance_outer = match scope.context {
            _ if flags & ACC_STATIC != 0 => None,
            LocalContext::Instance => Some(outer),
            LocalContext::ConstructorCall => self.instance_outer(outer),
            LocalContext::Static => None,
        };
        let own = &mut self.entries[class.index()];
        own.local = Some(scope);
        own.instance_outer = instance_outer;
        Ok(class)
    }

    /// Whether `outer` or a class that encloses it has the name `simple_name` (JLS 25 §8.1).
    fn is_enclosing_name(&self, outer: ClassId, simple_name: &str) -> bool {
        let mut enclosing = std::iter::successors(Some(outer), |&class| self.outer(class));
        enclosing.any(|class| self.simple_name(class) == simple_name)
    }

    /// Add the class of `entry`, whose flags are those of the declaration.
    fn add_nested(
        &mut self,
        outer: ClassId,
        source_name: String,
        entry: InnerClassRecord,
    ) -> Result<ClassId, ClassTableError> {
        let flags = entry.flags;
        let outer_entry = &self.entries[outer.index()];
        let mut inner_classes = Vec::new();
        if let Some((position, _)) = outer_entry.own_inner_class() {
            inner_classes.extend_from_slice(&outer_entry.inner_classes[..=position]);
        }
        // The class file has no other access, and no flag for a static class (JVMS 25 §4.1).
        let access = if flags & (ACC_PUBLIC | ACC_PROTECTED) != 0 {
            ACC_PUBLIC
        } else {
            0
        };
        let access_flags = ACC_PUBLIC | ACC_PROTECTED | ACC_PRIVATE | ACC_STATIC;
        let class = self.add(
            entry.class.clone(),
            source_name,
            flags & !access_flags | access,
        )?;
        inner_classes.push(entry);
        let own = &mut self.entries[class.index()];
        own.outer = Some(outer);
        own.inner_classes = inner_classes;
        Ok(class)
    }

    fn add(
        &mut self,
        name: String,
        source_name: String,
        flags: u16,
    ) -> Result<ClassId, ClassTableError> {
        let index = u16::try_from(self.entries.len()).map_err(|_| ClassTableError::Full)?;
        let Entry::Vacant(entry) = self.by_name.entry(name.clone()) else {
            return Err(ClassTableError::Duplicate);
        };
        let id = *entry.insert(ClassId(index.to_ne_bytes()));
        self.entries.push(ClassEntry {
            name,
            source_name,
            flags,
            outer: None,
            instance_outer: None,
            local: None,
            inner_classes: Vec::new(),
            parents: OnceCell::new(),
            record: OnceCell::new(),
            hierarchy: OnceCell::new(),
            is_left_out: Cell::new(false),
        });
        Ok(id)
    }

    /// The source class with the binary name `name`, which has slashes.
    pub fn find(&self, name: &str) -> Option<ClassId> {
        self.by_name.get(name).copied()
    }

    /// The top-level source class with the binary name `name`, which has slashes.
    fn find_top_level(&self, name: &str) -> Option<ClassId> {
        self.find(name).filter(|&class| self.outer(class).is_none())
    }

    /// The top-level source class `name` of `package`, whose name has slashes.
    pub fn find_in(&self, package: &str, name: &str) -> Option<ClassId> {
        if package.is_empty() {
            self.find_top_level(name)
        } else {
            self.find_top_level(&join_package(package, name))
        }
    }

    /// The class at `position` of the program, whose classes are declared in its order.
    pub(crate) fn at(&self, position: usize) -> ClassId {
        assert!(position < self.entries.len(), "the class is declared");
        let index = u16::try_from(position).expect("the table has no more classes");
        ClassId(index.to_ne_bytes())
    }

    /// The class whose body declares `class`, if it is a nested class.
    pub(crate) fn outer(&self, class: ClassId) -> Option<ClassId> {
        self.entries[class.index()].outer
    }

    /// The class of the immediately enclosing instance of `class`, if `class` is an inner
    /// class (JLS 25 §8.1.3).
    pub(crate) fn instance_outer(&self, class: ClassId) -> Option<ClassId> {
        self.entries[class.index()].instance_outer
    }

    /// The class of the immediately enclosing instance of an inner class of the source or of a
    /// class file (JLS 25 §8.1.3).
    pub(crate) fn enclosing_instance(
        &self,
        class: ClassType,
    ) -> Result<Option<ClassType>, LibraryError> {
        if let ClassType::Source(class) = class {
            return Ok(self.instance_outer(class).map(ClassType::Source));
        }
        let outer = self.record(class)?.enclosing_instance();
        outer.map(|it| self.class_type(it)).transpose()
    }

    /// Whether `class` is a local or anonymous class, or in one.
    pub(crate) fn is_in_local(&self, class: ClassId) -> bool {
        self.local_scope(self.unit_of_analysis(class)).is_some()
    }

    /// The place of `class`, if it is a local or anonymous class.
    pub(crate) fn local_scope(&self, class: ClassId) -> Option<LocalScope> {
        self.entries[class.index()].local
    }

    /// Whether the objects of `class` can use what the code around the class can: no static
    /// context begins at the class (JLS 25 §8.1.3).
    pub(crate) fn continues_context(&self, class: ClassId) -> bool {
        self.instance_outer(class).is_some()
            || self
                .local_scope(class)
                .is_some_and(|it| it.context == LocalContext::ConstructorCall)
    }

    /// The class `name` among `innermost` and the local classes that are in scope before it in
    /// the same member.
    pub(crate) fn find_local(&self, innermost: Option<ClassId>, name: &str) -> Option<ClassId> {
        let previous = |&class: &ClassId| self.local_scope(class)?.previous;
        std::iter::successors(innermost, previous).find(|&it| self.simple_name(it) == name)
    }

    /// The innermost class around `class`, or `class` itself, that is no member class.
    pub(crate) fn unit_of_analysis(&self, mut class: ClassId) -> ClassId {
        while self.local_scope(class).is_none()
            && let Some(outer) = self.outer(class)
        {
            class = outer;
        }
        class
    }

    /// `class`, which is no member class, with its member classes and theirs, each after its
    /// enclosing one.
    pub(crate) fn with_member_classes(&self, class: ClassId) -> impl Iterator<Item = ClassId> {
        let inside = self.classes_inside(class);
        let members = inside.filter(move |&it| self.unit_of_analysis(it) == class);
        std::iter::once(class).chain(members)
    }

    /// The name of `class` without its package and the classes that enclose it.
    pub(crate) fn simple_name(&self, class: ClassId) -> &str {
        let name = &self.entries[class.index()].source_name;
        name.rsplit('.').next().expect("a class has a name")
    }

    /// The top-level class whose body contains `class`, or `class` itself.
    pub(crate) fn outermost(&self, class: ClassId) -> ClassId {
        let mut outermost = class;
        while let Some(outer) = self.outer(outermost) {
            outermost = outer;
        }
        outermost
    }

    /// The classes that the body of `class` contains, each after its enclosing one.
    pub(crate) fn classes_inside(&self, class: ClassId) -> impl Iterator<Item = ClassId> {
        // The program has them directly after the class.
        let following = class.index() + 1..self.entries.len();
        let following = following.map(|position| self.at(position));
        // The next class outside is declared by one before `class`, or by none.
        following
            .take_while(move |&it| self.outer(it).is_some_and(|it| it.index() >= class.index()))
    }

    /// The classes whose bodies contain the body of `class`, each inside the one before it,
    /// and `class` itself. The supertypes of all of them must be known.
    pub(crate) fn bodies(&self, class: ClassId) -> Result<Vec<Body<'_>>, LibraryError> {
        let mut bodies = Vec::with_capacity(1);
        let mut next = Some(class);
        while let Some(class) = next {
            bodies.push(Body {
                name: self.internal_name(class),
                is_interface: self.is_interface(class),
                supertypes: self.supertypes(ClassType::Source(class))?,
            });
            next = self.outer(class);
        }
        bodies.reverse();
        Ok(bodies)
    }

    /// The entry of each nested class of the source, each after the class that encloses it,
    /// and in an order that does not depend on the order of the files.
    pub(crate) fn nested_classes(&self) -> Vec<(&InnerClassRecord, ClassId)> {
        let entries = self.entries.iter().enumerate();
        let nested = entries.filter_map(|(position, entry)| {
            let (_, own) = entry.own_inner_class()?;
            Some((self.outermost(self.at(position)), (own, entry.outer?)))
        });
        let mut nested: Vec<_> = nested.collect();
        nested.sort_by_key(|(outermost, _)| self.internal_name(*outermost));
        nested.into_iter().map(|(_, own)| own).collect()
    }

    pub(crate) fn has_member_classes(&self, class: ClassId) -> bool {
        let entry = &self.entries[class.index()];
        let last = entry.inner_classes.last();
        last.is_some_and(|it| it.class != entry.name)
    }

    /// The member class `name` that `class` declares.
    pub(crate) fn declared_member(&self, class: ClassId, name: &str) -> Option<&InnerClassRecord> {
        if !self.has_member_classes(class) {
            return None;
        }
        let member = self.find(&format!("{}${name}", self.internal_name(class)))?;
        let member = &self.entries[member.index()];
        let (_, own) = member
            .own_inner_class()
            .filter(|_| member.outer == Some(class))?;
        Some(own)
    }

    /// Whether code with `access` can use the members of a value of a source class (JLS 25
    /// §6.6.1).
    pub(crate) fn is_accessible(&self, class: ClassId, access: Access<'_>) -> bool {
        let entry = &self.entries[class.index()];
        match entry.own_inner_class().zip(entry.outer) {
            Some(((_, own), outer)) => {
                let top_level = self.internal_name(self.outermost(class));
                let outer = self.internal_name(outer);
                access.permits_class(Origin::Source, Some(top_level), outer, own.flags)
            }
            None => entry.flags & ACC_PUBLIC != 0 || self.package(class) == access.package,
        }
    }

    /// The binary name with slashes.
    pub fn internal_name(&self, id: ClassId) -> &str {
        &self.entries[id.index()].name
    }

    /// The name with the package, as in source.
    pub fn source_name(&self, id: ClassId) -> String {
        self.entries[id.index()].source_name.clone()
    }

    /// The name of the package with slashes, empty for the unnamed one.
    pub fn package(&self, id: ClassId) -> &str {
        let name = self.internal_name(id);
        name.rsplit_once('/').map_or("", |(package, _)| package)
    }

    /// The flags of the class file.
    pub(crate) fn access_flags(&self, id: ClassId) -> u16 {
        self.entries[id.index()].flags
    }

    pub(crate) fn is_final(&self, id: ClassId) -> bool {
        self.entries[id.index()].flags & ACC_FINAL != 0
    }

    pub(crate) fn is_interface(&self, id: ClassId) -> bool {
        self.entries[id.index()].flags & ACC_INTERFACE != 0
    }
}

/// A reference class type of the supported subset.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ClassType {
    Object,
    String,
    /// A class declared in source.
    Source(ClassId),
    /// A class or interface of the library other than `Object` and `String`, or one that an
    /// intersection type induces.
    Library(LibraryClassId),
}

/// What is certain about the type arguments of a type (JLS 25 §4.5). A class for which
/// [`ClassTable::has_raw_type`] does not hold has none.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum TypeArguments {
    /// The type is raw (JLS 25 §4.8), or neither the class nor one of its enclosing instances
    /// has type parameters. If the class file of one is missing, it is not known which.
    None,
    /// The type has type arguments, which are not known.
    Given,
    /// The type has these type arguments, of which parts can be unknown.
    Known(ArgumentsId),
    /// The type is raw or has type arguments.
    Perhaps,
}

/// A class or interface with the type arguments of the type that names it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct ClassUse {
    pub(crate) class: ClassType,
    pub(crate) arguments: TypeArguments,
}

impl ClassUse {
    /// The class that a name without type arguments denotes, or that is around the code.
    pub(crate) fn named(class: ClassType) -> Self {
        Self {
            class,
            arguments: TypeArguments::None,
        }
    }
}

/// An intersection type (JLS 25 §4.9) of a class and interfaces, of which none is a supertype of
/// another one, except that `Object` stands for a missing class.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Intersection {
    pub(crate) class: ClassUse,
    /// In the order of the binary names.
    pub(crate) interfaces: Vec<ClassUse>,
}

impl Intersection {
    /// The class and the interfaces.
    pub(crate) fn parts(&self) -> impl Iterator<Item = ClassUse> {
        std::iter::once(self.class).chain(self.interfaces.iter().copied())
    }
}

/// Stored as bytes so that it does not raise the alignment of the types that hold it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct InternedId([u8; 2]);

/// The class or interface that an intersection type induces.
#[derive(Debug)]
pub(crate) struct InducedClass {
    pub(crate) class: ClassType,
    /// For each of its type parameters the one of a part whose type variable it stands for.
    captured: Vec<CapturedParameter>,
}

/// Identity of an intersection type in the [`ClassTable`] that issued it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct IntersectionId(InternedId);

/// Identity of a list of type arguments in the [`ClassTable`] that issued it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct ArgumentsId(InternedId);

impl ClassType {
    pub fn as_source(self) -> Option<ClassId> {
        match self {
            ClassType::Source(id) => Some(id),
            _ => None,
        }
    }

    /// The binary name with slashes.
    pub fn internal_name<'t>(self, classes: &'t ClassTable<'_>) -> &'t str {
        match self {
            ClassType::String => JAVA_LANG_STRING,
            ClassType::Source(id) => classes.internal_name(id),
            ClassType::Library(id) => &classes.library.record(id).name,
            ClassType::Object => JAVA_LANG_OBJECT,
        }
    }

    /// The class as a diagnostic writes it.
    pub(crate) fn source_name(self, classes: &ClassTable<'_>) -> String {
        match self {
            ClassType::Object => "Object".to_owned(),
            ClassType::String => "String".to_owned(),
            ClassType::Source(id) => classes.source_name(id),
            ClassType::Library(id) => {
                let name = &classes.library.record(id).name;
                let name = name.strip_prefix("java/lang/").unwrap_or(name);
                name.replace(['/', '$'], ".")
            }
        }
    }

    fn write_descriptor(self, classes: &ClassTable<'_>, out: &mut String) {
        out.push('L');
        out.push_str(self.internal_name(classes));
        out.push(';');
    }
}

/// Innermost non-array element type of an array.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ArrayElement {
    Primitive(PrimitiveType),
    Class(ClassType),
}

/// An array type with `1..=255` dimensions, the JVM descriptor limit.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ArrayType {
    element: ArrayElement,
    dims: NonZeroU8,
}

impl ArrayType {
    pub fn new(element: ArrayElement, dims: NonZeroU8) -> Self {
        Self { element, dims }
    }

    pub fn element(self) -> ArrayElement {
        self.element
    }

    pub fn dims(self) -> u8 {
        self.dims.get()
    }

    /// An array type with the same number of dimensions.
    pub fn with_element(self, element: impl Into<ArrayElement>) -> Self {
        Self::new(element.into(), self.dims)
    }

    /// The type of `a[i]` for an array `a` of this type.
    pub fn component_type(self) -> Type {
        match NonZeroU8::new(self.dims.get() - 1) {
            Some(dims) => Type::Array(ArrayType::new(self.element, dims)),
            None => self.element.into(),
        }
    }

    pub fn write_descriptor(self, classes: &ClassTable<'_>, out: &mut String) {
        for _ in 0..self.dims.get() {
            out.push('[');
        }
        match self.element {
            ArrayElement::Primitive(ty) => out.push_str(ty.descriptor_str()),
            ArrayElement::Class(class) => class.write_descriptor(classes, out),
        }
    }

    /// The array descriptor, which is also its `CONSTANT_Class` and verifier name.
    pub fn internal_name(self, classes: &ClassTable<'_>) -> String {
        let mut descriptor = String::new();
        self.write_descriptor(classes, &mut descriptor);
        descriptor
    }
}

/// An erased type, or the type of `null`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Type {
    Void,
    Null,
    Primitive(PrimitiveType),
    Class(ClassType),
    Array(ArrayType),
}

impl Type {
    pub fn object() -> Self {
        Type::Class(ClassType::Object)
    }

    pub fn string() -> Self {
        Type::Class(ClassType::String)
    }

    pub fn array(element: impl Into<ArrayElement>, dims: NonZeroU8) -> Self {
        Type::Array(ArrayType::new(element.into(), dims))
    }

    pub fn as_primitive(self) -> Option<PrimitiveType> {
        match self {
            Type::Primitive(ty) => Some(ty),
            Type::Void | Type::Class(_) | Type::Array(_) | Type::Null => None,
        }
    }

    pub fn as_array(self) -> Option<ArrayType> {
        match self {
            Type::Array(array) => Some(array),
            Type::Void | Type::Null | Type::Primitive(_) | Type::Class(_) => None,
        }
    }

    pub fn is_void(self) -> bool {
        self == Type::Void
    }

    pub fn is_string(self) -> bool {
        self == Type::string()
    }

    pub fn is_reference(self) -> bool {
        matches!(self, Type::Class(_) | Type::Array(_))
    }

    pub fn is_reference_or_null(self) -> bool {
        self.is_reference() || self == Type::Null
    }

    pub fn width(self) -> u16 {
        match self {
            Type::Void => panic!("void has no local-slot width"),
            Type::Primitive(ty) => ty.width(),
            Type::Class(_) | Type::Array(_) | Type::Null => 1,
        }
    }

    pub fn write_descriptor(self, classes: &ClassTable<'_>, out: &mut String) {
        match self {
            Type::Void => out.push('V'),
            Type::Primitive(ty) => out.push_str(ty.descriptor_str()),
            Type::Class(class) => class.write_descriptor(classes, out),
            Type::Array(array) => array.write_descriptor(classes, out),
            Type::Null => panic!("null type has no JVM field descriptor"),
        }
    }

    /// The type as a diagnostic writes it.
    pub fn source_name(self, classes: &ClassTable<'_>) -> String {
        match self {
            Type::Void => "void".to_owned(),
            Type::Null => "null".to_owned(),
            Type::Primitive(ty) => ty.source_name().to_owned(),
            Type::Class(class) => class.source_name(classes),
            Type::Array(array) => {
                let element = Type::from(array.element()).source_name(classes);
                let dims = "[]".repeat(usize::from(array.dims()));
                format!("{element}{dims}")
            }
        }
    }
}

impl From<PrimitiveType> for Type {
    fn from(value: PrimitiveType) -> Self {
        Type::Primitive(value)
    }
}

impl From<PrimitiveType> for ArrayElement {
    fn from(value: PrimitiveType) -> Self {
        ArrayElement::Primitive(value)
    }
}

impl From<ClassType> for ArrayElement {
    fn from(value: ClassType) -> Self {
        ArrayElement::Class(value)
    }
}

impl From<ArrayElement> for Type {
    fn from(value: ArrayElement) -> Self {
        match value {
            ArrayElement::Primitive(ty) => Type::Primitive(ty),
            ArrayElement::Class(class) => Type::Class(class),
        }
    }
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
    pub classes: Vec<QualifiedName>,
    pub name: Name,
    pub block: Vec<Stmt>,
    /// The expressions of the block, without those in local classes.
    pub block_exprs: Vec<ExprRange>,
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
    Break { label: Option<Name> },
    /// `continue [label];`
    Continue { label: Option<Name> },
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

/// The expressions of one part of a program.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ExprRange(std::ops::Range<usize>);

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

    /// The expressions that were added from `start` on, which is an earlier `len`.
    pub(crate) fn range_from(&self, start: usize) -> ExprRange {
        ExprRange(start..self.len())
    }

    /// The expressions that were added from `start` on, without those of `excluded`, which are
    /// in order and can contain each other.
    pub(crate) fn ranges_from<'r>(
        &self,
        start: usize,
        excluded: impl Iterator<Item = &'r ExprRange>,
    ) -> Vec<ExprRange> {
        let mut ranges = Vec::with_capacity(1);
        let mut next = start;
        for ExprRange(excluded) in excluded {
            if excluded.start >= next {
                ranges.push(ExprRange(next..excluded.start));
                next = excluded.end;
            }
        }
        ranges.push(self.range_from(next));
        ranges
    }

    /// Whether an expression of `ranges` assigns the variable that the simple name `variable`
    /// denotes.
    pub(crate) fn assigns(&self, ranges: &[ExprRange], variable: &str) -> bool {
        let mut exprs = ranges.iter().flat_map(|it| &self.nodes[it.0.clone()]);
        exprs.any(|expr| match expr {
            ExprKind::Assign { target, .. }
            | ExprKind::CompoundAssign { target, .. }
            | ExprKind::Update { target, .. } => {
                matches!(&self[self.unwrap_parens(*target)], ExprKind::Name(name) if name.text == variable)
            }
            _ => false,
        })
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
    pub class: QualifiedName,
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

#[cfg(test)]
mod tests {
    use super::Interned;

    #[test]
    fn equal_values_have_one_identifier_also_in_a_full_table() {
        let mut table = Interned::default();
        let ids: Vec<_> = (0..=65_535).map(|it| table.add(it)).collect();
        assert!(ids.iter().all(Option::is_some));
        assert_eq!(table.add(65_536), None);
        assert_eq!(table.add(7), ids[7]);
        assert_eq!(*table.get(ids[7].unwrap()), 7);
        assert_ne!(ids[7], ids[8]);
    }
}
