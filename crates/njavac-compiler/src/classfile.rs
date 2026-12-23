//! Class file model and serializer.
//!
//! Constant-pool entries are interned directly in first-occurrence order:
//! composite entries intern their child entries first and store resolved
//! 1-based pool indices, keeping serialization deterministic and single-pass.

mod buffer;
mod error;
mod model;
mod modified_utf8;
mod pool;
mod writer;

pub use error::{AttributeKind, ClassfileError, TableKind};
pub use model::{
    Attribute, BootstrapArg, BootstrapMethod, ClassFile, CodeAttribute, ConstantValueEntry, Field,
    InnerClass, LocalsId, Method, StackFrame, StackId, StackMapTable, VerificationType,
};
pub use modified_utf8::modified_utf8_len;
pub use pool::{ConstantPool, ReferenceKind};

#[cfg(test)]
pub(crate) use buffer::Cursor;
#[cfg(test)]
pub(crate) use pool::{DecodedEntry, DecodedPool};
#[cfg(test)]
pub(crate) use writer::{DecodedFrame, decode_stack_map};
