//! The content of each class file: the supertypes, the nest, the fields and the methods, with
//! what the source does not declare.
//!
//! This stage applies the rules of the Java language about which fields and methods a class file
//! has and what the methods contain: implicit constructors, instance initializers in constructors,
//! `<clinit>`, bridge methods, and accessors. A body is a list of statements: those of the
//! source, which stay in the syntax tree, and generated ones. The next stage also asks this
//! one for the calls of library methods that a statement or expression needs, for those that
//! compute a string concatenation, and whether code finds a local variable in its own body, in
//! a constructor parameter or in a field. This stage knows no instructions, local slots, or
//! reachability of bytecode, and reports no errors in the source.

mod concat;
mod generated;
mod library_method;
mod variable_place;

pub(crate) use concat::{ConcatCall, concat_calls};
pub(crate) use generated::{Field, GeneratedField, Method, Operation, Value};
pub(crate) use library_method::LibraryMethod;
pub(crate) use variable_place::{VariablePlace, variable_place};

use crate::ast::{
    Class, ClassMember, ConstructorDecl, ExprId, FieldDecl, InitializerBlock, MethodBody,
    MethodDecl, Program, Stmt, StmtKind, VarInit, Visibility,
};
use crate::library::{ACC_BRIDGE, ACC_FINAL, ACC_MANDATED, ACC_PRIVATE, ACC_STATIC, ACC_SYNTHETIC};
use crate::sema::{
    Accessor, Analysis, Bridge, ClassAnalysis, CompileConstant, ConstructorCall, ConstructorInfo,
    EnclosingInstance, FieldInfo, InvocationMode, MethodHeader, MethodInfo, ParameterIndex,
    ParameterRole, Parameters, ResolvedCall, ResolvedInvocation,
};
use crate::source_type::{ClassId, ClassType, SourceType};
use crate::span::Span;
use crate::types::{ClassTable, Type};

/// What this stage decides about a class file.
pub struct LoweredClass<'a> {
    /// The position of the source unit that the class file names.
    pub(crate) unit: usize,
    /// The position of errors about the whole class.
    pub(crate) span: Span,
    pub(crate) ty: ClassType,
    /// Those of the class file, without `ACC_SUPER`.
    pub(crate) flags: u16,
    pub(crate) superclass: ClassType,
    pub(crate) interfaces: Vec<ClassType>,
    pub(crate) nest: Nest,
    /// For a local or anonymous class.
    pub(crate) enclosing_method: Option<EnclosingMethod<'a>>,
    /// In the order of the class file.
    pub(crate) fields: Vec<LoweredField<'a>>,
    /// What [`Statement::InstanceInitializers`] runs, in textual order.
    pub(crate) instance_initializers: Vec<Initializer<'a>>,
    /// In the order of the class file.
    pub(crate) methods: Vec<LoweredMethod<'a>>,
}

/// The part of a class in its nest (JVMS 25 §5.4.4).
pub(crate) enum Nest {
    /// It is the host of the other members, if there are any.
    Host(Vec<ClassType>),
    /// It is a member of the nest of this host.
    Member(ClassType),
}

pub(crate) struct LoweredField<'a> {
    pub(crate) flags: u16,
    pub(crate) name: &'a str,
    pub(crate) ty: Type,
    /// The type with its type arguments, if the source declares it with some.
    pub(crate) signature: Option<String>,
    /// The value of a constant variable.
    pub(crate) constant: Option<&'a CompileConstant>,
}

/// Where the declaration of a local or anonymous class is (JVMS 25 §4.7.7).
#[derive(Clone, Copy)]
pub(crate) struct EnclosingMethod<'a> {
    pub(crate) class: ClassId,
    /// None if an initializer declares it.
    pub(crate) method: Option<&'a MethodHeader>,
}

pub(crate) struct LoweredMethod<'a> {
    pub(crate) access: u16,
    pub(crate) name: &'a str,
    pub(crate) descriptor: &'a str,
    /// The types with their type arguments, if the source declares the method with some.
    pub(crate) signature: Option<String>,
    /// The types of the exceptions that the method declares.
    pub(crate) exceptions: &'a [SourceType],
    /// The flags of the parameters, if one of them is synthetic or mandated (JLS 25 §13.1).
    pub(crate) parameter_flags: Vec<u16>,
    /// None for an abstract or native method.
    pub(crate) body: Option<Body<'a>>,
}

pub(crate) static NO_PARAMETERS: Parameters = Parameters::NONE;

pub(crate) struct Body<'a> {
    pub(crate) kind: BodyKind,
    pub(crate) parameters: &'a Parameters,
    pub(crate) return_type: Type,
    /// The analysis of the body. None for a bridge or an accessor, and for a `<clinit>` without
    /// initializers in the source.
    pub(crate) info: Option<&'a MethodInfo>,
    /// The position of errors about the whole method.
    pub(crate) span: Span,
    pub(crate) statements: Vec<Statement<'a>>,
    pub(crate) end: End,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum BodyKind {
    Static,
    Instance,
    Constructor,
}

pub(crate) enum Statement<'a> {
    /// Statements of the source in the scope of the method.
    Source(&'a [Stmt]),
    StaticInitializer(Initializer<'a>),
    /// Run the instance initializers of the class, which have this analysis.
    InstanceInitializers(&'a MethodInfo),
    ConstructorCall(ConstructorCallStatement<'a>),
    /// Errors about it have the position of the method.
    Generated {
        line: u32,
        operation: Operation<'a>,
    },
}

/// The call of the constructor that initializes `this`.
pub(crate) struct ConstructorCallStatement<'a> {
    pub(crate) call: &'a ResolvedCall,
    pub(crate) qualifier: Option<ConstructorQualifier>,
    pub(crate) args: ConstructorArguments<'a>,
    pub(crate) line: u32,
    /// The line of the opening parenthesis, if the source has the call.
    pub(crate) paren_line: Option<u32>,
    /// The position of errors about the call.
    pub(crate) span: Span,
}

/// What gives the enclosing instance for the superclass.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ConstructorQualifier {
    /// The expression in `qualifier.super(args)`.
    Expression(ExprId),
    /// The parameter of the constructor of an anonymous class (JLS 25 §15.9.5.1).
    Parameter(ParameterIndex),
}

pub(crate) enum ConstructorArguments<'a> {
    Expressions(&'a [ExprId]),
    /// The declared parameters of the constructor of an anonymous class, which take the arguments
    /// of the creation expression (JLS 25 §15.9.5.1).
    Parameters,
}

pub(crate) enum Initializer<'a> {
    Field {
        field: &'a FieldInfo,
        value: VarInit,
        line: u32,
        /// The position of the declarator.
        span: Span,
    },
    Block(&'a InitializerBlock),
}

/// What follows the statements of a body.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum End {
    /// A return if the end can be reached, at this line or else at that of the code before it.
    Return(Option<u32>),
    /// A return if the end can be reached, at the line of the last initializer with code:
    /// that of the declarator, or of the closing brace of the block, or else that of the class
    /// if the assertion status is set. Without any code, the class file does not have the
    /// method.
    ReturnAfterInitializers,
    /// Nothing, because the statements return.
    Unreachable,
}

/// Decide the content of each class file, in the order of the program.
pub fn desugar<'a>(program: &'a Program, analysis: &'a Analysis<'_>) -> Vec<LoweredClass<'a>> {
    let analyses = analysis.class_analyses();
    assert_eq!(program.classes.len(), analyses.len());
    let classes = program.classes.iter().zip(analyses);
    classes
        .map(|(class, info)| LoweredClass {
            enclosing_method: enclosing_method(class, &program.classes, analyses),
            ..desugar_class(class, info, analysis)
        })
        .collect()
}

fn enclosing_method<'a>(
    class: &Class,
    classes: &[Class],
    analyses: &'a [ClassAnalysis],
) -> Option<EnclosingMethod<'a>> {
    let (outer, place) = (class.outer?, class.local?);
    let (before, member) = classes[outer].members.split_at(place.member);
    let analysis = &analyses[outer];
    let is_constructor = |it: &&ClassMember| matches!(it, ClassMember::Constructor(_));
    let is_method = |it: &&ClassMember| matches!(it, ClassMember::Method(_));
    let method = match member[0] {
        ClassMember::Constructor(_) => {
            let position = before.iter().filter(is_constructor).count();
            Some(&analysis.constructors[position].header)
        }
        ClassMember::Method(_) => {
            let position = before.iter().filter(is_method).count();
            Some(&analysis.method_headers[position])
        }
        ClassMember::Field(_) | ClassMember::StaticInit(_) | ClassMember::InstanceInit(_) => None,
    };
    let class = analysis.id;
    Some(EnclosingMethod { class, method })
}

fn desugar_class<'a>(
    class: &'a Class,
    info: &'a ClassAnalysis,
    analysis: &'a Analysis<'_>,
) -> LoweredClass<'a> {
    assert_eq!(info.method_headers.len(), info.methods.len());
    let mut constructors = info.constructors.iter();
    let mut bodies = info.method_headers.iter().zip(&info.methods);
    let classes = analysis.classes();
    let outer_length = &|name: &str| classes.outer_length(name);
    let record = classes.source_record(info.id);
    let (method_records, constructor_records) = record.methods().split_at(info.methods.len());
    let mut constructor_signatures = constructor_records
        .iter()
        .map(|it| it.signature.attribute(outer_length));
    let mut method_signatures = method_records
        .iter()
        .map(|it| it.signature.attribute(outer_length));
    let mut fields = analysis.class_fields(info);
    let mut methods = Vec::with_capacity(info.constructors.len() + info.methods.len() + 1);
    let mut instance_initializers = Vec::new();
    let mut static_initializers = Vec::new();
    if let Some(field) = &info.assertion_field {
        let line = class.line;
        let outermost = analysis.classes().outermost(info.id);
        let operation = generated::determine_assertion_status(class, outermost, field);
        static_initializers.push(Statement::Generated { line, operation });
    }

    let is_constructor = |member| matches!(member, &ClassMember::Constructor(_));
    if !class.is_interface() && !class.members.iter().any(is_constructor) {
        let constructor = constructors.next();
        let constructor = constructor.expect("implicit constructor analysis");
        methods.push(implicit_constructor(class, info, constructor));
    }
    for member in &class.members {
        match member {
            ClassMember::Field(decl) => {
                for (field, initializer) in field_initializers(decl, &mut fields) {
                    if !field.is_static {
                        instance_initializers.push(initializer);
                    } else if field.constant_value().is_none() {
                        static_initializers.push(Statement::StaticInitializer(initializer));
                    }
                }
            }
            ClassMember::Constructor(decl) => {
                let constructor = constructors.next();
                let constructor = constructor.expect("declared constructor analysis");
                methods.push(LoweredMethod {
                    signature: constructor_signatures.next().expect("constructor record"),
                    ..declared_constructor(class, info, decl, constructor)
                });
            }
            ClassMember::Method(decl) => {
                let (header, info) = bodies.next().expect("method analysis");
                methods.push(LoweredMethod {
                    signature: method_signatures.next().expect("method record"),
                    ..declared_method(decl, header, info)
                });
            }
            ClassMember::StaticInit(block) => {
                static_initializers.push(Statement::StaticInitializer(Initializer::Block(block)));
            }
            ClassMember::InstanceInit(block) => {
                instance_initializers.push(Initializer::Block(block));
            }
        }
    }
    assert!(
        constructors.next().is_none() && bodies.next().is_none() && fields.next().is_none(),
        "the analysis has members that the class does not have"
    );

    methods.extend(info.bridges.iter().map(|it| bridge_method(class, it)));
    let accessors = info.accessors.iter().map(|&it| analysis.accessor(it));
    methods.extend(accessors.map(|it| accessor_method(class, it)));
    if !static_initializers.is_empty() {
        methods.push(LoweredMethod {
            access: ACC_STATIC,
            name: "<clinit>",
            descriptor: "()V",
            signature: None,
            exceptions: &[],
            parameter_flags: Vec::new(),
            body: Some(Body {
                kind: BodyKind::Static,
                parameters: &NO_PARAMETERS,
                return_type: Type::Void,
                info: info.clinit.as_ref(),
                span: class.name_span,
                statements: static_initializers,
                end: End::ReturnAfterInitializers,
            }),
        });
    }
    let classes = analysis.classes();
    let parents = classes.parents(info.id);
    LoweredClass {
        unit: class.unit,
        span: class.name_span,
        ty: ClassType::Source(info.id),
        flags: classes.access_flags(info.id),
        superclass: parents.superclass,
        interfaces: parents.interfaces.clone(),
        nest: nest(classes, info.id),
        enclosing_method: None,
        fields: fields_of(class, info, analysis),
        instance_initializers,
        methods,
    }
}

fn nest(classes: &ClassTable<'_>, class: ClassId) -> Nest {
    let host = classes.outermost(class);
    if host == class {
        let members = classes.classes_inside(class);
        Nest::Host(members.map(ClassType::Source).collect())
    } else {
        Nest::Member(ClassType::Source(host))
    }
}

/// The fields of the source, and then those that the compiler adds.
fn fields_of<'a>(
    class: &Class,
    info: &'a ClassAnalysis,
    analysis: &'a Analysis<'_>,
) -> Vec<LoweredField<'a>> {
    let records = analysis.classes().source_record(info.id).fields().iter();
    let classes = analysis.classes();
    let outer_length = &|name: &str| classes.outer_length(name);
    let declared = analysis.class_fields(info).zip(records);
    let declared = declared.map(|(it, record)| LoweredField {
        flags: it.flags(),
        name: &it.name,
        ty: it.ty,
        signature: record.ty.attribute(outer_length),
        constant: it.constant_value(),
    });
    let generated = generated::generated_fields(class, info, analysis);
    let generated = generated.into_iter().map(|it| LoweredField {
        flags: it.flags,
        name: it.name,
        ty: it.ty,
        signature: None,
        constant: None,
    });
    declared.chain(generated).collect()
}

/// The initializers of a field declaration, whose fields are the next ones of `fields`. Each
/// starts on its own line in `<clinit>`, and on that of the declaration in a constructor.
fn field_initializers<'a>(
    decl: &'a FieldDecl,
    fields: &mut impl Iterator<Item = &'a FieldInfo>,
) -> impl Iterator<Item = (&'a FieldInfo, Initializer<'a>)> {
    let declarators = decl.declarators.iter().zip(fields);
    declarators.filter_map(|(declarator, field)| {
        let initializer = Initializer::Field {
            field,
            value: declarator.init?,
            line: if field.is_static {
                declarator.line
            } else {
                decl.line
            },
            span: declarator.span,
        };
        Some((field, initializer))
    })
}

/// The constructor of a class that declares none (JLS 25 §8.8.9, §15.9.5.1).
fn implicit_constructor<'a>(
    class: &'a Class,
    class_info: &'a ClassAnalysis,
    info: &'a ConstructorInfo,
) -> LoweredMethod<'a> {
    let qualifier = info
        .header
        .parameters
        .first(ParameterRole::SuperclassQualifier);
    let call = ConstructorCallStatement {
        call: info.call.resolved(),
        qualifier: qualifier.map(ConstructorQualifier::Parameter),
        args: if class.is_anonymous() {
            ConstructorArguments::Parameters
        } else {
            ConstructorArguments::Expressions(&[])
        },
        line: class.line,
        paren_line: None,
        span: class.name_span,
    };
    constructor(class, class_info, None, info, call, &[])
}

fn declared_constructor<'a>(
    class: &'a Class,
    class_info: &'a ClassAnalysis,
    decl: &'a ConstructorDecl,
    info: &'a ConstructorInfo,
) -> LoweredMethod<'a> {
    let resolved = info.call.resolved();
    let (call, statements) = match &decl.body[..] {
        [
            Stmt {
                kind:
                    StmtKind::ConstructorCall {
                        qualifier,
                        args,
                        paren_line,
                        ..
                    },
                line,
                span,
            },
            statements @ ..,
        ] => {
            let call = ConstructorCallStatement {
                call: resolved,
                qualifier: qualifier.map(ConstructorQualifier::Expression),
                args: ConstructorArguments::Expressions(args),
                line: *line,
                paren_line: Some(*paren_line),
                span: *span,
            };
            (call, statements)
        }
        // The implicit `super()` (JLS 25 §8.8.7).
        statements => {
            let call = ConstructorCallStatement {
                call: resolved,
                qualifier: None,
                args: ConstructorArguments::Expressions(&[]),
                line: decl.open_line,
                paren_line: None,
                span: decl.name_span,
            };
            (call, statements)
        }
    };
    constructor(class, class_info, Some(decl), info, call, statements)
}

/// The constructor `decl`, or the implicit one, which consists of `call` and `source`. The
/// instance initializers follow only the call of a superclass constructor (JLS 25 §12.5).
fn constructor<'a>(
    class: &'a Class,
    class_info: &'a ClassAnalysis,
    decl: Option<&'a ConstructorDecl>,
    info: &'a ConstructorInfo,
    call: ConstructorCallStatement<'a>,
    source: &'a [Stmt],
) -> LoweredMethod<'a> {
    let parameters = &info.header.parameters;
    let outer = parameters.first(ParameterRole::EnclosingInstance);
    let calls_superclass = matches!(info.call, ConstructorCall::Super(_));
    let mut statements = Vec::new();
    if calls_superclass {
        let line = call.line;
        let generated = |operation| Statement::Generated { line, operation };
        if let Some(outer) = outer {
            let operations = generated::keep_outer_instance(class_info, parameters, outer);
            statements.extend(operations.map(generated));
        }
        // A method that overrides one which the superclass constructor calls can read them.
        let operations = generated::keep_captured_variables(class_info, parameters);
        statements.extend(operations.map(generated));
    }
    statements.push(Statement::ConstructorCall(call));
    if calls_superclass {
        statements.push(Statement::InstanceInitializers(&class_info.instance_init));
    }
    statements.push(Statement::Source(source));
    let parameter_flags = constructor_parameter_flags(class, decl, info);
    let body = Body {
        kind: BodyKind::Constructor,
        parameters,
        return_type: Type::Void,
        info: Some(&info.body),
        span: decl.map_or(class.name_span, |decl| decl.name_span),
        statements,
        end: End::Return(decl.map(|decl| decl.close_line)),
    };
    LoweredMethod {
        parameter_flags,
        ..method(&info.header, Some(body))
    }
}

/// The flags of each parameter, or none if no parameter is synthetic or mandated. `final` is only
/// for a parameter that is declared so (JLS 25 §4.12.4, JVMS 25 §4.7.24).
fn constructor_parameter_flags(
    class: &Class,
    decl: Option<&ConstructorDecl>,
    info: &ConstructorInfo,
) -> Vec<u16> {
    let parameters = &info.header.parameters;
    if parameters.roles().all(|it| it == ParameterRole::Declared) {
        return Vec::new();
    }
    let mut declared = decl.map_or(&[][..], |decl| &decl.params).iter();
    let flags = parameters.roles().map(|role| match role {
        ParameterRole::EnclosingInstance if declares_enclosing_instance(class, info) => {
            ACC_MANDATED
        }
        ParameterRole::EnclosingInstance | ParameterRole::Captured => ACC_SYNTHETIC,
        ParameterRole::SuperclassQualifier => ACC_MANDATED,
        // An anonymous class has no declaration, and its parameters for arguments have no mark.
        ParameterRole::Declared => match declared.next() {
            Some(declaration) if declaration.is_final => ACC_FINAL,
            _ => 0,
        },
    });
    flags.collect()
}

/// Whether the source implicitly declares the parameter of a constructor for the enclosing instance
/// (JLS 25 §13.1). It does for a member class that is not private (§8.8.1). An anonymous class
/// declares one for the enclosing instance of its superclass (§15.9.5.1), which can be its own one.
fn declares_enclosing_instance(class: &Class, info: &ConstructorInfo) -> bool {
    if class.local.is_none() {
        return class.visibility != Visibility::Private;
    }
    let parameters = &info.header.parameters;
    let own = parameters.first(ParameterRole::EnclosingInstance);
    let own = own.map(|it| parameters.ty(it));
    match info.call.resolved().enclosing() {
        Some(EnclosingInstance::Current(id)) => {
            class.is_anonymous() && own == Some(Type::Class(ClassType::Source(id)))
        }
        Some(EnclosingInstance::Qualifier) | None => false,
    }
}

fn declared_method<'a>(
    decl: &'a MethodDecl,
    header: &'a MethodHeader,
    info: &'a MethodInfo,
) -> LoweredMethod<'a> {
    let body = match &decl.body {
        MethodBody::Block {
            stmts, close_line, ..
        } => Some(Body {
            kind: if header.is_static {
                BodyKind::Static
            } else {
                BodyKind::Instance
            },
            parameters: &header.parameters,
            return_type: header.return_type,
            info: Some(info),
            span: decl.name.span,
            statements: vec![Statement::Source(stmts)],
            end: if header.return_type.is_void() {
                End::Return(Some(*close_line))
            } else {
                End::Unreachable
            },
        }),
        MethodBody::Native | MethodBody::Abstract => None,
    };
    method(header, body)
}

fn method<'a>(header: &'a MethodHeader, body: Option<Body<'a>>) -> LoweredMethod<'a> {
    LoweredMethod {
        access: header.flags(),
        name: &header.name,
        descriptor: &header.descriptor,
        signature: None,
        exceptions: &header.exceptions,
        parameter_flags: Vec::new(),
        body,
    }
}

fn bridge_method<'a>(class: &'a Class, bridge: &'a Bridge) -> LoweredMethod<'a> {
    let access = bridge.access | ACC_BRIDGE;
    let operation = generated::forward(bridge);
    LoweredMethod {
        exceptions: &bridge.exceptions,
        ..synthetic_method(class, access, &bridge.method, operation)
    }
}

fn accessor_method<'a>(class: &'a Class, accessor: &'a Accessor) -> LoweredMethod<'a> {
    let access = if accessor.method.mode() == InvocationMode::Static {
        ACC_STATIC
    } else {
        ACC_PRIVATE
    };
    synthetic_method(class, access, &accessor.method, generated::access(accessor))
}

/// A method that consists of `operation`. Its only line is that of the class.
fn synthetic_method<'a>(
    class: &'a Class,
    access: u16,
    method: &'a ResolvedInvocation,
    operation: Operation<'a>,
) -> LoweredMethod<'a> {
    let end = match operation {
        Operation::Return(_) => End::Unreachable,
        Operation::Assign { .. } | Operation::CheckNotNull(_) => End::Return(None),
    };
    LoweredMethod {
        access: access | ACC_SYNTHETIC,
        name: method.member(),
        descriptor: method.method_descriptor(),
        signature: None,
        exceptions: &[],
        parameter_flags: vec![ACC_SYNTHETIC; method.parameter_types().len()],
        body: Some(Body {
            kind: if access & ACC_STATIC != 0 {
                BodyKind::Static
            } else {
                BodyKind::Instance
            },
            parameters: method.method_parameters(),
            return_type: method.return_type(),
            info: None,
            span: class.name_span,
            statements: vec![Statement::Generated {
                line: class.line,
                operation,
            }],
            end,
        }),
    }
}
