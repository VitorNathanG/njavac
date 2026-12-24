//! The methods of each class file, with those that the source does not declare, and the
//! synthetic field for assertions.
//!
//! This stage applies the rules of the Java language about which methods a class file has
//! and what they contain: implicit constructors, instance initializers in constructors,
//! `<clinit>`, and bridge methods. A body is a list of steps over the syntax tree and its
//! analysis, so that the next stage emits all methods in one way. The next stage also asks
//! this one for the calls that compute a string concatenation when it reaches it. This stage
//! knows no instructions, local slots, or reachability of bytecode, and reports no errors.

mod concat;

pub(crate) use concat::{ConcatCall, concat_calls};

use crate::ast::{
    Class, ClassMember, ConstructorDecl, ExprId, FieldDecl, InitializerBlock, MethodBody,
    MethodDecl, Program, Stmt, StmtKind, Type, VarInit,
};
use crate::library::{ACC_BRIDGE, ACC_FINAL, ACC_PUBLIC, ACC_STATIC, ACC_SYNTHETIC};
use crate::sema::{
    Analysis, Bridge, ClassAnalysis, ConstructorCall, ConstructorInfo, FieldInfo, MethodHeader,
    MethodInfo, ResolvedCall, ResolvedInvocation,
};
use crate::span::Span;

/// A class with the methods of its class file.
pub struct LoweredClass<'a> {
    pub(crate) class: &'a Class,
    pub(crate) info: &'a ClassAnalysis,
    /// What [`Step::InstanceInitializers`] runs, in textual order.
    pub(crate) instance_initializers: Vec<Initializer<'a>>,
    /// The flags of the field that tells whether assertions are disabled, if the class has it.
    pub(crate) assertion_field: Option<u16>,
    /// In the order of the class file.
    pub(crate) methods: Vec<LoweredMethod<'a>>,
}

pub(crate) struct LoweredMethod<'a> {
    pub(crate) access: u16,
    pub(crate) name: &'a str,
    pub(crate) descriptor: &'a str,
    /// The binary names of the exceptions that the method declares.
    pub(crate) exceptions: &'a [String],
    /// None for an abstract method.
    pub(crate) body: Option<Body<'a>>,
}

pub(crate) struct Body<'a> {
    pub(crate) kind: BodyKind,
    pub(crate) parameters: &'a [Type],
    pub(crate) return_type: Type,
    /// The analysis of the body. None for a bridge, and for a `<clinit>` without initializers
    /// in the source.
    pub(crate) info: Option<&'a MethodInfo>,
    /// The position of errors about the whole method.
    pub(crate) span: Span,
    pub(crate) steps: Vec<Step<'a>>,
    pub(crate) end: End,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum BodyKind {
    Static,
    Instance,
    Constructor,
}

pub(crate) enum Step<'a> {
    /// Call the constructor that initializes `this`.
    ConstructorCall {
        call: &'a ResolvedCall,
        args: &'a [ExprId],
        line: u32,
        /// The line of the opening parenthesis, if the source has the call.
        paren_line: Option<u32>,
        /// The position of errors about the call.
        span: Span,
    },
    /// Run the instance initializers of the class.
    InstanceInitializers,
    /// Set the field that tells whether assertions are disabled (JLS 25 §14.10).
    AssertionStatus {
        /// `Class.desiredAssertionStatus`.
        query: &'a ResolvedInvocation,
        line: u32,
    },
    StaticInitializer(Initializer<'a>),
    /// Statements in the scope of the method.
    Statements(&'a [Stmt]),
    /// Call the target of a bridge with the arguments of the method, and return its result.
    Forward {
        bridge: &'a Bridge,
        line: u32,
    },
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

/// What follows the steps of a body.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum End {
    /// A return if the end can be reached, at this line or else at that of the code before it.
    Return(Option<u32>),
    /// A return if the end can be reached, at the line of the last initializer with code:
    /// that of the declarator, or of the closing brace of the block, or else that of the class
    /// if the assertion status is set. Without any code, the class file does not have the
    /// method.
    ReturnAfterInitializers,
    /// Nothing, because the steps return.
    Unreachable,
}

/// Decide the methods of each class, in the order of the program.
pub fn desugar<'a>(program: &'a Program, analysis: &'a Analysis<'_>) -> Vec<LoweredClass<'a>> {
    let analyses = analysis.class_analyses();
    assert_eq!(program.classes.len(), analyses.len());
    let classes = program.classes.iter().zip(analyses);
    classes
        .map(|(class, info)| desugar_class(class, info, analysis.class_fields(info)))
        .collect()
}

fn desugar_class<'a>(
    class: &'a Class,
    info: &'a ClassAnalysis,
    fields: &'a [FieldInfo],
) -> LoweredClass<'a> {
    assert_eq!(info.method_headers.len(), info.methods.len());
    let mut constructors = info.constructors.iter();
    let mut bodies = info.method_headers.iter().zip(&info.methods);
    let mut fields = fields.iter();
    let mut methods = Vec::with_capacity(info.constructors.len() + info.methods.len() + 1);
    let mut instance_initializers = Vec::new();
    let mut static_initializers = Vec::new();
    if let Some(query) = &info.assertion_status {
        let line = class.line;
        static_initializers.push(Step::AssertionStatus { query, line });
    }

    let is_constructor = |member| matches!(member, &ClassMember::Constructor(_));
    if !class.is_interface() && !class.members.iter().any(is_constructor) {
        let info = constructors.next().expect("implicit constructor analysis");
        methods.push(implicit_constructor(class, info));
    }
    for member in &class.members {
        match member {
            ClassMember::Field(decl) => {
                for (field, initializer) in field_initializers(decl, &mut fields) {
                    if !field.is_static {
                        instance_initializers.push(initializer);
                    } else if field.constant_value().is_none() {
                        static_initializers.push(Step::StaticInitializer(initializer));
                    }
                }
            }
            ClassMember::Constructor(decl) => {
                let info = constructors.next().expect("declared constructor analysis");
                methods.push(declared_constructor(decl, info));
            }
            ClassMember::Method(decl) => {
                let (header, info) = bodies.next().expect("method analysis");
                methods.push(declared_method(decl, header, info));
            }
            ClassMember::StaticInit(block) => {
                static_initializers.push(Step::StaticInitializer(Initializer::Block(block)));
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
    if !static_initializers.is_empty() {
        methods.push(LoweredMethod {
            access: ACC_STATIC,
            name: "<clinit>",
            descriptor: "()V",
            exceptions: &[],
            body: Some(Body {
                kind: BodyKind::Static,
                parameters: &[],
                return_type: Type::Void,
                info: info.clinit.as_ref(),
                span: class.name_span,
                steps: static_initializers,
                end: End::ReturnAfterInitializers,
            }),
        });
    }
    LoweredClass {
        class,
        info,
        instance_initializers,
        // An interface has only public fields (JVMS 25 §4.5).
        assertion_field: info.assertion_status.is_some().then(|| {
            let access = ACC_STATIC | ACC_FINAL | ACC_SYNTHETIC;
            access | if class.is_interface() { ACC_PUBLIC } else { 0 }
        }),
        methods,
    }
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

/// The constructor of a class that declares none (JLS 25 §8.8.9).
fn implicit_constructor<'a>(class: &'a Class, info: &'a ConstructorInfo) -> LoweredMethod<'a> {
    let call = Step::ConstructorCall {
        call: info.call.resolved(),
        args: &[],
        line: class.line,
        paren_line: None,
        span: class.name_span,
    };
    constructor(info, class.name_span, call, &[], None)
}

fn declared_constructor<'a>(
    decl: &'a ConstructorDecl,
    info: &'a ConstructorInfo,
) -> LoweredMethod<'a> {
    let resolved = info.call.resolved();
    let (call, stmts) = match decl.body.split_first() {
        Some((
            Stmt {
                kind:
                    StmtKind::ConstructorCall {
                        args, paren_line, ..
                    },
                line,
                span,
            },
            rest,
        )) => {
            let call = Step::ConstructorCall {
                call: resolved,
                args,
                line: *line,
                paren_line: Some(*paren_line),
                span: *span,
            };
            (call, rest)
        }
        // The implicit `super()` (JLS 25 §8.8.7).
        _ => {
            let call = Step::ConstructorCall {
                call: resolved,
                args: &[],
                line: decl.open_line,
                paren_line: None,
                span: decl.name_span,
            };
            (call, &decl.body[..])
        }
    };
    constructor(info, decl.name_span, call, stmts, Some(decl.close_line))
}

/// A constructor. The instance initializers follow only the call of a superclass constructor
/// (JLS 25 §12.5).
fn constructor<'a>(
    info: &'a ConstructorInfo,
    span: Span,
    call: Step<'a>,
    stmts: &'a [Stmt],
    close_line: Option<u32>,
) -> LoweredMethod<'a> {
    let mut steps = Vec::with_capacity(3);
    steps.push(call);
    if matches!(info.call, ConstructorCall::Super(_)) {
        steps.push(Step::InstanceInitializers);
    }
    steps.push(Step::Statements(stmts));
    let body = Body {
        kind: BodyKind::Constructor,
        parameters: &info.header.params,
        return_type: Type::Void,
        info: Some(&info.body),
        span,
        steps,
        end: End::Return(close_line),
    };
    method(&info.header, Some(body))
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
            parameters: &header.params,
            return_type: header.return_type,
            info: Some(info),
            span: decl.name.span,
            steps: vec![Step::Statements(stmts)],
            end: if header.return_type.is_void() {
                End::Return(Some(*close_line))
            } else {
                End::Unreachable
            },
        }),
        MethodBody::Abstract => None,
        MethodBody::Native => unreachable!("native method passed the analysis"),
    };
    method(header, body)
}

fn method<'a>(header: &'a MethodHeader, body: Option<Body<'a>>) -> LoweredMethod<'a> {
    LoweredMethod {
        access: header.flags(),
        name: &header.name,
        descriptor: &header.descriptor,
        exceptions: &header.exceptions,
        body,
    }
}

/// A bridge method. Its only line is that of the class.
fn bridge_method<'a>(class: &'a Class, bridge: &'a Bridge) -> LoweredMethod<'a> {
    LoweredMethod {
        access: bridge.access | ACC_BRIDGE | ACC_SYNTHETIC,
        name: bridge.method.member(),
        descriptor: bridge.method.descriptor(),
        exceptions: &bridge.exceptions,
        body: Some(Body {
            kind: BodyKind::Instance,
            parameters: bridge.method.parameter_types(),
            return_type: bridge.method.return_type(),
            info: None,
            span: class.name_span,
            steps: vec![Step::Forward {
                bridge,
                line: class.line,
            }],
            end: End::Unreachable,
        }),
    }
}
