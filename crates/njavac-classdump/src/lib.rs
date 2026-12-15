//! A structural reader and diagnostic differ for `.class` files.
//!
//! The flat dump recognizes the standard constant-pool tags and structurally
//! decodes `Code`, `LineNumberTable`, `StackMapTable`, and `SourceFile`. Other
//! attribute bodies and the code array are captured as bounded raw fields.
//! Diffing two dumps localizes the first structural divergence with a byte
//! offset, including differences a disassembler normalizes away.
//!
//! This crate is the independent reader counterpart to `njavac-compiler`'s
//! class-file writer. The separate [`inspect`] API provides strict typed pool,
//! instruction, line, and stack-map records for structural validation without
//! using writer types. Utf8 display in the flat dump is lossy standard UTF-8;
//! inspection retains each raw payload.

mod diff;
mod inspect;
mod reader;

pub use diff::{diff_report, render_dump};
pub use inspect::{
    ClassInspection, CodeInspection, ConstantPoolEntry, ConstantPoolSlot, InspectionError,
    InstructionOperands, InstructionRecord, LineRecord, MethodInspection, OperandWidth,
    StackMapFrameKind, StackMapFrameRecord, Utf8Entry, VerificationType, inspect,
};
pub use reader::{Field, dump};
