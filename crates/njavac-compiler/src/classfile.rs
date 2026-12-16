//! Class file model + serializer.
//!
//! Constant-pool entries are interned breadth-first through a FIFO queue per
//! top-level intern call: a composite entry takes its own slot, then its child
//! entries take slots, then their children, and so on. This makes pool layout
//! deterministic independent of caller traversal details.

mod buffer;
mod model;
mod modified_utf8;
mod pool;
mod writer;

pub use model::{
    Attribute, ClassFile, CodeAttribute, LocalsId, Method, StackFrame, StackMapTable,
    VerificationType,
};
pub use pool::ConstantPool;
