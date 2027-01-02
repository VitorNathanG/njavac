use super::buffer::ByteBuf;
use super::error::{AttributeKind, ClassfileError, TableKind};
use super::model::{
    Attribute, BootstrapArg, ClassFile, ConstantValueEntry, LocalsId, StackMapTable,
    VerificationType,
};
use super::pool::ConstantPool;

impl ClassFile {
    /// Serialize the class file in a single pass over the class body, interning
    /// structural names and stack-map object classes directly into `cp`, then
    /// prepending the class header and serialized constant pool.
    pub fn to_bytes(&self, mut cp: ConstantPool) -> Result<Vec<u8>, ClassfileError> {
        let mut body = ByteBuf::with_capacity(512);
        let this_idx = cp.class(&self.this_class)?;
        let super_idx = cp.class(&self.super_class)?;
        body.u16(self.access_flags);
        body.u16(this_idx);
        body.u16(super_idx);
        body.u16(checked_u16_count(
            TableKind::Interfaces,
            self.interfaces.len(),
        )?);
        for interface in &self.interfaces {
            body.u16(cp.class(interface)?);
        }

        body.u16(checked_u16_count(TableKind::Fields, self.fields.len())?);
        for field in &self.fields {
            body.u16(field.access_flags);
            body.u16(cp.utf8(&field.name)?);
            body.u16(cp.utf8(&field.descriptor)?);
            let attr_count = checked_u16_count(TableKind::FieldAttributes, field.attributes.len())?;
            field.validate_attributes();
            write_attributes_with_count(&mut body, attr_count, &field.attributes, &mut cp)?;
        }

        body.u16(checked_u16_count(TableKind::Methods, self.methods.len())?);
        for m in &self.methods {
            body.u16(m.access_flags);
            body.u16(cp.utf8(&m.name)?);
            body.u16(cp.utf8(&m.descriptor)?);
            write_attributes(
                &mut body,
                TableKind::MethodAttributes,
                &m.attributes,
                &mut cp,
            )?;
        }

        checked_u16_count(TableKind::ClassAttributes, self.attributes.len())?;
        validate_bootstrap_methods(&self.attributes, &cp);
        // The nested classes in the pool are known after everything else is written.
        let mut attributes = ByteBuf::with_capacity(64);
        let mut attribute_count = self.attributes.len();
        for attribute in &self.attributes {
            write_attribute(&mut attributes, attribute, &mut cp)?;
        }
        if !self.nested_classes.is_empty() {
            let named = cp.class_names();
            let listed = self.nested_classes.listed(&self.this_class, &named);
            if !listed.is_empty() {
                write_attribute(&mut attributes, &Attribute::InnerClasses(listed), &mut cp)?;
                attribute_count += 1;
            }
        }
        body.u16(checked_u16_count(
            TableKind::ClassAttributes,
            attribute_count,
        )?);
        body.bytes(attributes.as_slice());

        let mut buf = ByteBuf::with_capacity(body.len() + 512);
        buf.u32(0xCAFEBABE);
        buf.u16(0); // minor
        buf.u16(69); // major: Java 25
        cp.serialize(&mut buf);
        buf.bytes(body.as_slice());
        Ok(buf.into_vec())
    }
}

fn validate_bootstrap_methods(attributes: &[Attribute], cp: &ConstantPool) {
    let mut bsm_count: Option<usize> = None;
    for attr in attributes {
        if let Attribute::BootstrapMethods(methods) = attr {
            assert!(
                bsm_count.is_none(),
                "class has duplicate BootstrapMethods attributes"
            );
            bsm_count = Some(methods.len());
        }
    }
    if let Some(max_idx) = cp.max_invoke_dynamic_bsm_index() {
        let len = bsm_count.unwrap_or_else(|| {
            panic!(
                "CONSTANT_InvokeDynamic references BootstrapMethods index {max_idx} without a BootstrapMethods attribute"
            )
        });
        assert!(
            usize::from(max_idx) < len,
            "CONSTANT_InvokeDynamic references out-of-range BootstrapMethods index {max_idx} (len {len})"
        );
    }
}

fn checked_u16_count(kind: TableKind, len: usize) -> Result<u16, ClassfileError> {
    u16::try_from(len).map_err(|_| ClassfileError::TableTooLarge { kind, len })
}

fn checked_u32_len(kind: AttributeKind, len: usize) -> Result<u32, ClassfileError> {
    u32::try_from(len).map_err(|_| ClassfileError::AttributeTooLarge { kind, len })
}

/// Write an ordered attribute vector directly into the body buffer. Each body
/// reserves its length field, writes recursively while interning any referenced
/// constants on demand, then backpatches the measured byte count.
fn write_attributes(
    buf: &mut ByteBuf,
    table_kind: TableKind,
    attributes: &[Attribute],
    cp: &mut ConstantPool,
) -> Result<(), ClassfileError> {
    let count = checked_u16_count(table_kind, attributes.len())?;
    write_attributes_with_count(buf, count, attributes, cp)
}

fn write_attributes_with_count(
    buf: &mut ByteBuf,
    count: u16,
    attributes: &[Attribute],
    cp: &mut ConstantPool,
) -> Result<(), ClassfileError> {
    buf.u16(count);
    for attribute in attributes {
        write_attribute(buf, attribute, cp)?;
    }
    Ok(())
}

fn write_attribute(
    buf: &mut ByteBuf,
    attribute: &Attribute,
    cp: &mut ConstantPool,
) -> Result<(), ClassfileError> {
    let kind = attribute.kind();
    buf.u16(cp.utf8(kind.as_str())?);
    let length_at = buf.reserve_u32();
    let body_start = buf.len();
    write_attribute_body(buf, attribute, cp)?;
    let body_len = checked_u32_len(kind, buf.len() - body_start)?;
    buf.patch_u32(length_at, body_len);
    Ok(())
}

fn write_attribute_body(
    buf: &mut ByteBuf,
    attribute: &Attribute,
    cp: &mut ConstantPool,
) -> Result<(), ClassfileError> {
    match attribute {
        Attribute::ConstantValue(entry) => {
            let idx = match entry {
                ConstantValueEntry::Integer(v) => cp.integer(*v)?,
                ConstantValueEntry::Long(v) => cp.long(*v)?,
                ConstantValueEntry::Float(bits) => cp.float(f32::from_bits(*bits))?,
                ConstantValueEntry::Double(bits) => cp.double(f64::from_bits(*bits))?,
                ConstantValueEntry::String(s) => cp.string_utf16(s.units())?,
            };
            buf.u16(idx);
        }
        Attribute::Code(code) => {
            assert!(
                !code.code.is_empty(),
                "Code attribute must contain at least one instruction"
            );
            let code_len =
                u16::try_from(code.code.len()).map_err(|_| ClassfileError::CodeTooLarge {
                    len: code.code.len(),
                })?;
            buf.u16(code.max_stack);
            buf.u16(code.max_locals);
            buf.u32(u32::from(code_len));
            buf.bytes(&code.code);
            buf.u16(checked_u16_count(
                TableKind::ExceptionTable,
                code.exception_table.len(),
            )?);
            for handler in &code.exception_table {
                assert!(
                    handler.start_pc < handler.end_pc && handler.end_pc <= code_len,
                    "an exception handler covers no instruction"
                );
                buf.u16(handler.start_pc);
                buf.u16(handler.end_pc);
                buf.u16(handler.handler_pc);
                let catch_type = handler.catch_type.as_deref();
                buf.u16(catch_type.map_or(Ok(0), |it| cp.class(it))?);
            }
            write_attributes(buf, TableKind::CodeAttributes, &code.attributes, cp)?;
        }
        Attribute::LineNumberTable(line_numbers) => {
            buf.u16(checked_u16_count(
                TableKind::LineNumberTable,
                line_numbers.len(),
            )?);
            for &(pc, line) in line_numbers {
                buf.u16(pc);
                buf.u16(line);
            }
        }
        Attribute::StackMapTable(stack_map) => {
            write_stack_map_body(buf, stack_map, cp)?;
        }
        Attribute::InnerClasses(classes) => {
            buf.u16(checked_u16_count(TableKind::InnerClasses, classes.len())?);
            for nested in classes {
                buf.u16(cp.class(&nested.class)?);
                buf.u16(nested.outer.as_ref().map_or(Ok(0), |it| cp.class(it))?);
                buf.u16(nested.name.as_ref().map_or(Ok(0), |it| cp.utf8(it))?);
                buf.u16(nested.flags);
            }
        }
        Attribute::EnclosingMethod { class, method } => {
            buf.u16(cp.class(class)?);
            let method = method.as_ref();
            buf.u16(method.map_or(Ok(0), |(name, descriptor)| {
                cp.name_and_type(name, descriptor)
            })?);
        }
        Attribute::Exceptions(classes) => {
            buf.u16(checked_u16_count(TableKind::Exceptions, classes.len())?);
            for class in classes {
                buf.u16(cp.class(class)?);
            }
        }
        Attribute::MethodParameters(parameters) => {
            buf.u8(u8::try_from(parameters.len()).expect("a method has at most 255 parameters"));
            for &flags in parameters {
                // No name.
                buf.u16(0);
                buf.u16(flags);
            }
        }
        Attribute::NestHost(host) => buf.u16(cp.class(host)?),
        Attribute::NestMembers(classes) => {
            buf.u16(checked_u16_count(TableKind::NestMembers, classes.len())?);
            for class in classes {
                buf.u16(cp.class(class)?);
            }
        }
        Attribute::SourceFile(source_file) => buf.u16(cp.utf8(source_file)?),
        Attribute::Signature(signature) => buf.u16(cp.utf8(signature)?),
        Attribute::BootstrapMethods(methods) => {
            buf.u16(checked_u16_count(
                TableKind::BootstrapMethods,
                methods.len(),
            )?);
            for method in methods {
                let handle =
                    cp.method_handle(method.kind, &method.owner, &method.name, &method.descriptor)?;
                buf.u16(handle);
                buf.u16(checked_u16_count(
                    TableKind::BootstrapArguments,
                    method.arguments.len(),
                )?);
                for arg in &method.arguments {
                    let idx = match arg {
                        BootstrapArg::String(s) => cp.string_utf16(s.units())?,
                    };
                    buf.u16(idx);
                }
            }
        }
    }
    Ok(())
}

/// Write a method's `StackMapTable` attribute body (`number_of_entries`
/// followed by frames) into the caller's measured attribute-body buffer.
///
/// The first frame uses its absolute bytecode offset as `offset_delta`; every
/// subsequent frame uses `offset - prev_offset - 1` per JVMS 4.7.4. The
/// smallest JVMS frame form that represents the transition from the previous
/// frame is chosen (`same`, `same_locals_1_stack_item`, `append`, `chop`, or
/// `full_frame`).
fn write_stack_map_body(
    buf: &mut ByteBuf,
    stack_map: &StackMapTable,
    cp: &mut ConstantPool,
) -> Result<(), ClassfileError> {
    assert!(
        !stack_map.frames.is_empty(),
        "StackMapTable must contain at least one frame"
    );
    buf.u16(checked_u16_count(
        TableKind::StackMapFrames,
        stack_map.frames.len(),
    )?);

    let mut prev_offset: Option<u16> = None;
    let mut prev_locals = stack_map.entry_locals;
    for f in &stack_map.frames {
        let delta = match prev_offset {
            None => f.offset,
            Some(p) => {
                assert!(
                    f.offset > p,
                    "StackMapTable frame offsets must be strictly increasing"
                );
                f.offset - p - 1
            }
        };
        let locals = &stack_map.locals_table[f.locals.0];
        let stack = &stack_map.stack_table[f.stack.0];
        match classify_frame(&stack_map.locals_table, f.locals, stack, prev_locals) {
            FrameShape::Same if delta <= 63 => buf.u8(delta as u8),
            FrameShape::Same => {
                buf.u8(251); // same_frame_extended
                buf.u16(delta);
            }
            FrameShape::SameLocals1(vt) if delta <= 63 => {
                buf.u8(64 + delta as u8); // same_locals_1_stack_item_frame
                write_verification_type(vt, buf, cp)?;
            }
            FrameShape::SameLocals1(vt) => {
                buf.u8(247); // same_locals_1_stack_item_frame_extended
                buf.u16(delta);
                write_verification_type(vt, buf, cp)?;
            }
            FrameShape::Append(new) => {
                buf.u8(251 + new.len() as u8); // append_frame (k = 1..=3)
                buf.u16(delta);
                for vt in new {
                    write_verification_type(vt, buf, cp)?;
                }
            }
            FrameShape::Chop(k) => {
                buf.u8(251 - k); // chop_frame
                buf.u16(delta);
            }
            FrameShape::Full => {
                buf.u8(255);
                buf.u16(delta);
                buf.u16(checked_u16_count(TableKind::StackMapLocals, locals.len())?);
                for vt in locals {
                    write_verification_type(vt, buf, cp)?;
                }
                buf.u16(checked_u16_count(TableKind::StackMapStack, stack.len())?);
                for vt in stack {
                    write_verification_type(vt, buf, cp)?;
                }
            }
        }

        prev_offset = Some(f.offset);
        prev_locals = f.locals;
    }
    Ok(())
}

fn write_verification_type(
    vt: &VerificationType,
    buf: &mut ByteBuf,
    cp: &mut ConstantPool,
) -> Result<(), ClassfileError> {
    match vt {
        VerificationType::Top => buf.u8(0),
        VerificationType::Integer => buf.u8(1),
        VerificationType::Float => buf.u8(2),
        VerificationType::Double => buf.u8(3),
        VerificationType::Long => buf.u8(4),
        VerificationType::Null => buf.u8(5),
        VerificationType::UninitializedThis => buf.u8(6),
        VerificationType::Object(name) => {
            buf.u8(7);
            buf.u16(cp.class(name)?);
        }
        VerificationType::Uninitialized(offset) => {
            buf.u8(8);
            buf.u16(*offset);
        }
    }
    Ok(())
}

/// The JVMS frame form for transitioning from `prev_idx` locals to `locals_idx`
/// and `stack`, ignoring `offset_delta` (which only selects standard versus
/// `_extended` variants).
enum FrameShape<'a> {
    Same,
    SameLocals1(&'a VerificationType),
    Append(&'a [VerificationType]),
    Chop(u8),
    Full,
}

fn classify_frame<'a>(
    locals_table: &'a [Vec<VerificationType>],
    locals_idx: LocalsId,
    stack: &'a [VerificationType],
    prev_idx: LocalsId,
) -> FrameShape<'a> {
    let locals = &locals_table[locals_idx.0];
    let prev = &locals_table[prev_idx.0];
    if locals_idx == prev_idx || locals == prev {
        match stack {
            [] => FrameShape::Same,
            [one] => FrameShape::SameLocals1(one),
            _ => FrameShape::Full,
        }
    } else if stack.is_empty() && is_prefix(prev, locals) && locals.len() - prev.len() <= 3 {
        FrameShape::Append(&locals[prev.len()..])
    } else if stack.is_empty() && is_prefix(locals, prev) && prev.len() - locals.len() <= 3 {
        FrameShape::Chop((prev.len() - locals.len()) as u8)
    } else {
        FrameShape::Full
    }
}

/// Whether `short` is a (not-necessarily-proper) prefix of `long`.
fn is_prefix(short: &[VerificationType], long: &[VerificationType]) -> bool {
    short.len() <= long.len() && long[..short.len()] == *short
}

#[cfg(test)]
pub(crate) use tests::{DecodedFrame, decode_stack_map};

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;
    use crate::classfile::buffer::Cursor;
    use crate::classfile::pool::{DecodedEntry, DecodedPool};
    use crate::classfile::{CodeAttribute, ConstantValueEntry, Field, Method, StackFrame, StackId};

    #[derive(Debug, PartialEq, Eq)]
    pub(crate) enum DecodedFrame {
        Same(u16),
        SameExtended(u16),
        SameLocals1(u16, VerificationType),
        SameLocals1Extended(u16, VerificationType),
        Append(u16, Vec<VerificationType>),
        Chop(u16, u8),
        Full(u16, Vec<VerificationType>, Vec<VerificationType>),
    }

    fn method_with_code(
        access_flags: u16,
        name: &str,
        descriptor: &str,
        code: CodeAttribute,
    ) -> Method {
        let mut method = Method::new(access_flags, name, descriptor);
        method.attributes.push(Attribute::Code(code));
        method
    }

    fn decode_vt(c: &mut Cursor<'_>, pool: &DecodedPool) -> VerificationType {
        match c.u8() {
            0 => VerificationType::Top,
            1 => VerificationType::Integer,
            2 => VerificationType::Float,
            3 => VerificationType::Double,
            4 => VerificationType::Long,
            5 => VerificationType::Null,
            6 => VerificationType::UninitializedThis,
            7 => VerificationType::Object(pool.class_name(c.u16()).to_string()),
            8 => VerificationType::Uninitialized(c.u16()),
            other => panic!("unexpected verification type tag {other}"),
        }
    }

    pub(crate) fn decode_stack_map(bytes: &[u8], pool: &DecodedPool) -> Vec<DecodedFrame> {
        let mut c = Cursor::new(bytes);
        let count = usize::from(c.u16());
        let mut frames = Vec::with_capacity(count);
        for _ in 0..count {
            let tag = c.u8();
            let frame = match tag {
                0..=63 => DecodedFrame::Same(u16::from(tag)),
                64..=127 => DecodedFrame::SameLocals1(u16::from(tag - 64), decode_vt(&mut c, pool)),
                247 => {
                    let delta = c.u16();
                    DecodedFrame::SameLocals1Extended(delta, decode_vt(&mut c, pool))
                }
                248..=250 => DecodedFrame::Chop(c.u16(), 251 - tag),
                251 => DecodedFrame::SameExtended(c.u16()),
                252..=254 => {
                    let delta = c.u16();
                    let k = usize::from(tag - 251);
                    let added = (0..k).map(|_| decode_vt(&mut c, pool)).collect();
                    DecodedFrame::Append(delta, added)
                }
                255 => {
                    let delta = c.u16();
                    let n_locals = usize::from(c.u16());
                    let locals = (0..n_locals).map(|_| decode_vt(&mut c, pool)).collect();
                    let n_stack = usize::from(c.u16());
                    let stack = (0..n_stack).map(|_| decode_vt(&mut c, pool)).collect();
                    DecodedFrame::Full(delta, locals, stack)
                }
                other => panic!("unexpected stack-map frame tag {other}"),
            };
            frames.push(frame);
        }
        assert_eq!(c.pos, bytes.len());
        frames
    }

    #[test]
    fn stack_map_table_encodes_all_five_forms_and_interns_frame_only_classes() {
        let entry = vec![VerificationType::Object("[Ljava/lang/String;".to_string())];
        let appended_three = vec![
            VerificationType::Object("[Ljava/lang/String;".to_string()),
            VerificationType::Integer,
            VerificationType::Float,
            VerificationType::Object("FrameOnlyLocal".to_string()),
        ];
        let with_long = vec![
            VerificationType::Object("[Ljava/lang/String;".to_string()),
            VerificationType::Long,
        ];
        let mismatched_prefix = vec![
            VerificationType::Object("[Ljava/lang/String;".to_string()),
            VerificationType::Integer,
            VerificationType::Float,
        ];
        let appended_four = vec![
            VerificationType::Object("[Ljava/lang/String;".to_string()),
            VerificationType::Integer,
            VerificationType::Float,
            VerificationType::Double,
            VerificationType::Top,
            VerificationType::Long,
            VerificationType::Integer,
        ];

        let stack_map = StackMapTable {
            locals_table: vec![
                entry,
                appended_three,
                with_long.clone(),
                mismatched_prefix.clone(),
                appended_four.clone(),
            ],
            entry_locals: LocalsId(0),
            stack_table: vec![
                vec![],
                vec![VerificationType::Object("FrameOnlyStack".to_string())],
                vec![VerificationType::Integer],
                vec![
                    VerificationType::Object("java/io/PrintStream".to_string()),
                    VerificationType::Integer,
                ],
            ],
            frames: vec![
                // Same at delta == 63 and SameExtended at delta == 64.
                StackFrame {
                    offset: 63,
                    locals: LocalsId(0),
                    stack: StackId::EMPTY,
                },
                StackFrame {
                    offset: 128,
                    locals: LocalsId(0),
                    stack: StackId::EMPTY,
                },
                // SameLocals1 at delta == 63 (frame-only Object) and Extended at delta == 64.
                StackFrame {
                    offset: 192,
                    locals: LocalsId(0),
                    stack: StackId(1),
                },
                StackFrame {
                    offset: 257,
                    locals: LocalsId(0),
                    stack: StackId(2),
                },
                // Append k == 3 (tag 254) and Chop k == 3 (tag 248).
                StackFrame {
                    offset: 260,
                    locals: LocalsId(1),
                    stack: StackId::EMPTY,
                },
                StackFrame {
                    offset: 265,
                    locals: LocalsId(0),
                    stack: StackId::EMPTY,
                },
                // Full due to live 2-item stack (reusing caller-interned PrintStream class).
                StackFrame {
                    offset: 270,
                    locals: LocalsId(2),
                    stack: StackId(3),
                },
                // Full despite length delta +1 and empty stack because prefix slot 1 differs.
                StackFrame {
                    offset: 275,
                    locals: LocalsId(3),
                    stack: StackId::EMPTY,
                },
                // Full due to append overflow (k == 4 > 3).
                StackFrame {
                    offset: 280,
                    locals: LocalsId(4),
                    stack: StackId::EMPTY,
                },
                // Full due to chop overflow (k == 4 > 3).
                StackFrame {
                    offset: 285,
                    locals: LocalsId(3),
                    stack: StackId::EMPTY,
                },
            ],
        };

        let code = CodeAttribute::new(2, 9, vec![0xb1], vec![(0, 1)], Some(stack_map));
        let main = method_with_code(0x0009, "main", "([Ljava/lang/String;)V", code);
        let cf = ClassFile::new(
            0x0021,
            "Sample",
            "java/lang/Object",
            Vec::new(),
            vec![main],
            "Sample.java",
        );

        // Pre-populate cp with a wide entry and a shared class/methodref to prove
        // single-pass serialization preserves caller slots and deduplicates against them.
        let mut cp = ConstantPool::new();
        let long_slot = cp.long(0x0102_0304_0506_0708).unwrap();
        let println_slot = cp
            .methodref("java/io/PrintStream", "println", "(I)V")
            .unwrap();
        let print_stream_class = cp.class("java/io/PrintStream").unwrap();
        let object_class = cp.class("java/lang/Object").unwrap();

        let bytes = cf.to_bytes(cp).unwrap();
        let mut c = Cursor::new(&bytes);
        assert_eq!(c.u32(), 0xCAFEBABE);
        assert_eq!(c.u16(), 0);
        assert_eq!(c.u16(), 69);
        let pool = DecodedPool::parse(&mut c);

        assert_eq!(
            *pool.get(long_slot),
            DecodedEntry::Long(0x0102_0304_0506_0708)
        );
        let DecodedEntry::Methodref(ps_owner, _) = *pool.get(println_slot) else {
            panic!("expected caller Methodref to survive serialization");
        };
        assert_eq!(ps_owner, print_stream_class);
        assert_eq!(
            pool.class_slots("java/io/PrintStream"),
            vec![print_stream_class]
        );
        assert_eq!(pool.class_slots("java/lang/Object"), vec![object_class]);

        assert_eq!(c.u16(), 0x0021);
        assert_eq!(pool.class_name(c.u16()), "Sample");
        let super_idx = c.u16();
        assert_eq!(super_idx, object_class);
        assert_eq!(pool.class_name(super_idx), "java/lang/Object");
        assert_eq!(c.u16(), 0); // interfaces
        assert_eq!(c.u16(), 0); // fields
        assert_eq!(c.u16(), 1); // methods

        assert_eq!(c.u16(), 0x0009);
        assert_eq!(pool.utf8(c.u16()), "main");
        assert_eq!(pool.utf8(c.u16()), "([Ljava/lang/String;)V");
        assert_eq!(c.u16(), 1); // method attributes
        assert_eq!(pool.utf8(c.u16()), "Code");
        let code_attr_len = c.u32() as usize;
        let code_attr_bytes = c.take(code_attr_len);
        let mut cc = Cursor::new(code_attr_bytes);
        assert_eq!(cc.u16(), 2); // max_stack
        assert_eq!(cc.u16(), 9); // max_locals
        let code_len = cc.u32() as usize;
        assert_eq!(cc.take(code_len), &[0xb1]);
        assert_eq!(cc.u16(), 0); // exception_table
        assert_eq!(cc.u16(), 2); // Code attributes: LineNumberTable, StackMapTable

        assert_eq!(pool.utf8(cc.u16()), "LineNumberTable");
        let lnt_len = cc.u32() as usize;
        assert_eq!(cc.take(lnt_len), &[0, 1, 0, 0, 0, 1]);

        assert_eq!(pool.utf8(cc.u16()), "StackMapTable");
        let smt_len = cc.u32() as usize;
        let decoded = decode_stack_map(cc.take(smt_len), &pool);
        assert_eq!(cc.pos, code_attr_bytes.len());

        assert_eq!(
            decoded,
            vec![
                DecodedFrame::Same(63),
                DecodedFrame::SameExtended(64),
                DecodedFrame::SameLocals1(
                    63,
                    VerificationType::Object("FrameOnlyStack".to_string())
                ),
                DecodedFrame::SameLocals1Extended(64, VerificationType::Integer),
                DecodedFrame::Append(
                    2,
                    vec![
                        VerificationType::Integer,
                        VerificationType::Float,
                        VerificationType::Object("FrameOnlyLocal".to_string()),
                    ]
                ),
                DecodedFrame::Chop(4, 3),
                DecodedFrame::Full(
                    4,
                    with_long,
                    vec![
                        VerificationType::Object("java/io/PrintStream".to_string()),
                        VerificationType::Integer,
                    ]
                ),
                DecodedFrame::Full(4, mismatched_prefix.clone(), vec![]),
                DecodedFrame::Full(4, appended_four, vec![]),
                DecodedFrame::Full(4, mismatched_prefix, vec![]),
            ]
        );

        assert_eq!(c.u16(), 1); // class attributes
        assert_eq!(pool.utf8(c.u16()), "SourceFile");
        assert_eq!(c.u32(), 2);
        assert_eq!(pool.utf8(c.u16()), "Sample.java");
        assert_eq!(c.pos, bytes.len());
    }

    fn minimal_method(name: &str) -> Method {
        method_with_code(
            0x0009,
            name,
            "()V",
            CodeAttribute::new(0, 0, vec![0xb1], Vec::new(), None),
        )
    }

    fn minimal_class(methods: Vec<Method>, source_file: &str) -> ClassFile {
        ClassFile::new(
            0x0021,
            "Sample",
            "java/lang/Object",
            Vec::new(),
            methods,
            source_file,
        )
    }

    fn decode_single_method_code_sub_attrs(bytes: &[u8]) -> (DecodedPool, Vec<(String, Vec<u8>)>) {
        let mut c = Cursor::new(bytes);
        assert_eq!(c.u32(), 0xCAFEBABE);
        let _minor = c.u16();
        let _major = c.u16();
        let pool = DecodedPool::parse(&mut c);
        let _ = c.take(10); // access, this, super, interfaces, fields
        assert_eq!(c.u16(), 1); // methods
        let _ = c.take(6); // flags, name, desc
        assert_eq!(c.u16(), 1); // method attrs
        assert_eq!(pool.utf8(c.u16()), "Code");
        let code_attr_len = c.u32() as usize;
        let mut cc = Cursor::new(c.take(code_attr_len));
        let _ = cc.take(4); // max_stack, max_locals
        let code_len = cc.u32() as usize;
        let _ = cc.take(code_len);
        assert_eq!(cc.u16(), 0); // exception_table
        let sub_attr_count = usize::from(cc.u16());
        let mut sub_attrs = Vec::with_capacity(sub_attr_count);
        for _ in 0..sub_attr_count {
            let name = pool.utf8(cc.u16()).to_string();
            let len = cc.u32() as usize;
            let payload = cc.take(len).to_vec();
            sub_attrs.push((name, payload));
        }
        assert_eq!(cc.pos, code_attr_len);
        (pool, sub_attrs)
    }

    #[test]
    fn stack_map_table_encodes_pc_zero_with_zero_delta_and_subsequent_frame_delta() {
        let entry = vec![VerificationType::Object("[Ljava/lang/String;".to_string())];
        let stack_map = StackMapTable {
            locals_table: vec![entry],
            entry_locals: LocalsId(0),
            stack_table: vec![vec![]],
            frames: vec![
                StackFrame {
                    offset: 0,
                    locals: LocalsId(0),
                    stack: StackId::EMPTY,
                },
                StackFrame {
                    offset: 5,
                    locals: LocalsId(0),
                    stack: StackId::EMPTY,
                },
            ],
        };
        let code = CodeAttribute::new(
            0,
            1,
            vec![0xa7, 0x00, 0x00, 0x00, 0x00, 0xb1],
            Vec::new(),
            Some(stack_map),
        );
        let main = method_with_code(0x0009, "main", "([Ljava/lang/String;)V", code);
        let cf = ClassFile::new(
            0x0021,
            "Sample",
            "java/lang/Object",
            Vec::new(),
            vec![main],
            "Sample.java",
        );
        let bytes = cf.to_bytes(ConstantPool::new()).unwrap();
        let (pool, sub_attrs) = decode_single_method_code_sub_attrs(&bytes);
        assert_eq!(sub_attrs.len(), 1);
        assert_eq!(sub_attrs[0].0, "StackMapTable");
        // Raw bytes: u16 count = 2, tag 0x00 (Same(0) at pc 0), tag 0x04 (Same(4) -> pc 0 + 1 + 4 = 5).
        assert_eq!(sub_attrs[0].1, vec![0x00, 0x02, 0x00, 0x04]);
        let decoded = decode_stack_map(&sub_attrs[0].1, &pool);
        assert_eq!(decoded, vec![DecodedFrame::Same(0), DecodedFrame::Same(4)]);
    }

    #[test]
    fn empty_line_number_table_is_omitted_from_code_and_pool() {
        let code = CodeAttribute::new(0, 0, vec![0xb1], Vec::new(), None);
        assert!(code.attributes.is_empty());
        let cf = ClassFile::new(
            0x0021,
            "Sample",
            "java/lang/Object",
            Vec::new(),
            vec![method_with_code(0x0009, "m", "()V", code)],
            "Sample.java",
        );
        let bytes = cf.to_bytes(ConstantPool::new()).unwrap();
        let (pool, sub_attrs) = decode_single_method_code_sub_attrs(&bytes);
        assert!(!pool.contains_utf8(b"LineNumberTable"));
        assert!(sub_attrs.is_empty());
    }

    #[test]
    fn to_bytes_rejects_structural_constant_pool_and_utf8_overflows() {
        // Shallow structural overflow during ClassFile::to_bytes.
        let mut shallow_cp = ConstantPool::new();
        for i in 0..65_534i32 {
            shallow_cp.integer(i).unwrap();
        }
        assert_eq!(shallow_cp.count(), 65_535);
        let cf = minimal_class(vec![minimal_method("m")], "Sample.java");
        assert_eq!(
            cf.to_bytes(shallow_cp),
            Err(ClassfileError::ConstantPoolOverflow)
        );

        // Deepest nested overflow inside write_stack_map_body -> write_verification_type,
        // paired with an Ok control on an identically full pool.
        let build_full_structural_pool = || {
            let mut cp = ConstantPool::new();
            cp.class("Sample").unwrap();
            cp.class("java/lang/Object").unwrap();
            cp.utf8("m").unwrap();
            cp.utf8("()V").unwrap();
            cp.utf8("Code").unwrap();
            cp.utf8("StackMapTable").unwrap();
            cp.utf8("SourceFile").unwrap();
            cp.utf8("Sample.java").unwrap();
            let mut n = 0i32;
            while cp.count() < u16::MAX {
                cp.integer(n).unwrap();
                n += 1;
            }
            assert_eq!(cp.count(), 65_535);
            cp
        };
        let build_frame_class = |frame_class: &str| {
            let smt = StackMapTable {
                locals_table: vec![vec![]],
                entry_locals: LocalsId(0),
                stack_table: vec![
                    vec![],
                    vec![VerificationType::Object(frame_class.to_string())],
                ],
                frames: vec![StackFrame {
                    offset: 0,
                    locals: LocalsId(0),
                    stack: StackId(1),
                }],
            };
            let code = CodeAttribute::new(1, 0, vec![0xb1], Vec::new(), Some(smt));
            minimal_class(
                vec![method_with_code(0x0009, "m", "()V", code)],
                "Sample.java",
            )
        };
        assert!(
            build_frame_class("Sample")
                .to_bytes(build_full_structural_pool())
                .is_ok()
        );
        assert_eq!(
            build_frame_class("FrameOnly").to_bytes(build_full_structural_pool()),
            Err(ClassfileError::ConstantPoolOverflow)
        );

        // Modified UTF-8 overflow on this_class and SourceFile.
        let oversized = "A".repeat(65_536);
        let bad_this = ClassFile::new(
            0x0021,
            oversized.clone(),
            "java/lang/Object",
            Vec::new(),
            vec![minimal_method("m")],
            "Sample.java",
        );
        assert_eq!(
            bad_this.to_bytes(ConstantPool::new()),
            Err(ClassfileError::ModifiedUtf8TooLong { len: 65_536 })
        );
        let bad_source = minimal_class(vec![minimal_method("m")], &oversized);
        assert_eq!(
            bad_source.to_bytes(ConstantPool::new()),
            Err(ClassfileError::ModifiedUtf8TooLong { len: 65_536 })
        );
    }

    #[test]
    fn to_bytes_enforces_code_length_table_counts_and_attribute_lengths() {
        // Exact 65_535 code length passes; 65_536 fails.
        let mut max_code = vec![0x00u8; 65_534];
        max_code.push(0xb1);
        let ok_cf = minimal_class(
            vec![method_with_code(
                0x0009,
                "m",
                "()V",
                CodeAttribute::new(0, 0, max_code, Vec::new(), None),
            )],
            "Sample.java",
        );
        assert!(ok_cf.to_bytes(ConstantPool::new()).is_ok());

        let too_big_code = vec![0xb1u8; 65_536];
        let err_cf = minimal_class(
            vec![method_with_code(
                0x0009,
                "m",
                "()V",
                CodeAttribute::new(0, 0, too_big_code, Vec::new(), None),
            )],
            "Sample.java",
        );
        assert_eq!(
            err_cf.to_bytes(ConstantPool::new()),
            Err(ClassfileError::CodeTooLarge { len: 65_536 })
        );

        // Exact 65_535 count passes in checked_u16_count and serialized LineNumberTable.
        for kind in [
            TableKind::Interfaces,
            TableKind::Fields,
            TableKind::Methods,
            TableKind::ClassAttributes,
            TableKind::FieldAttributes,
            TableKind::MethodAttributes,
            TableKind::CodeAttributes,
            TableKind::ExceptionTable,
            TableKind::LineNumberTable,
            TableKind::StackMapFrames,
            TableKind::StackMapLocals,
            TableKind::StackMapStack,
            TableKind::BootstrapMethods,
            TableKind::BootstrapArguments,
            TableKind::InnerClasses,
            TableKind::Exceptions,
        ] {
            assert_eq!(checked_u16_count(kind, 65_535), Ok(65_535));
            assert_eq!(
                checked_u16_count(kind, 65_536),
                Err(ClassfileError::TableTooLarge { kind, len: 65_536 })
            );
        }
        let max_lines: Vec<(u16, u16)> = (0..65_535u16).map(|i| (0, i.saturating_add(1))).collect();
        let lnt_ok_cf = minimal_class(
            vec![method_with_code(
                0x0009,
                "m",
                "()V",
                CodeAttribute::new(0, 0, vec![0xb1], max_lines, None),
            )],
            "Sample.java",
        );
        let lnt_bytes = lnt_ok_cf.to_bytes(ConstantPool::new()).unwrap();
        let (_, sub_attrs) = decode_single_method_code_sub_attrs(&lnt_bytes);
        assert_eq!(sub_attrs.len(), 1);
        assert_eq!(sub_attrs[0].0, "LineNumberTable");
        let mut lnt = Cursor::new(&sub_attrs[0].1);
        assert_eq!(lnt.u16(), 65_535);

        let many_fields = ClassFile {
            access_flags: 0x0021,
            this_class: "Sample".into(),
            super_class: "java/lang/Object".into(),
            interfaces: Vec::new(),
            nested_classes: Rc::default(),
            fields: (0..65_536).map(|_| Field::new(0x0008, "", "I")).collect(),
            methods: Vec::new(),
            attributes: Vec::new(),
        };
        assert_eq!(
            many_fields.to_bytes(ConstantPool::new()),
            Err(ClassfileError::TableTooLarge {
                kind: TableKind::Fields,
                len: 65_536,
            })
        );

        let many_field_attrs = ClassFile {
            access_flags: 0x0021,
            this_class: "Sample".into(),
            super_class: "java/lang/Object".into(),
            interfaces: Vec::new(),
            nested_classes: Rc::default(),
            fields: vec![Field {
                access_flags: 0x0018,
                name: "x".into(),
                descriptor: "I".into(),
                attributes: (0..65_536)
                    .map(|_| Attribute::ConstantValue(ConstantValueEntry::Integer(0)))
                    .collect(),
            }],
            methods: Vec::new(),
            attributes: Vec::new(),
        };
        assert_eq!(
            many_field_attrs.to_bytes(ConstantPool::new()),
            Err(ClassfileError::TableTooLarge {
                kind: TableKind::FieldAttributes,
                len: 65_536,
            })
        );

        // Exact 65_535 fields pass checked_u16_count and serialize cleanly.
        let max_fields = ClassFile {
            access_flags: 0x0021,
            this_class: "Sample".into(),
            super_class: "java/lang/Object".into(),
            interfaces: Vec::new(),
            nested_classes: Rc::default(),
            fields: (0..65_535).map(|_| Field::new(0x0008, "f", "I")).collect(),
            methods: Vec::new(),
            attributes: Vec::new(),
        };
        assert!(max_fields.to_bytes(ConstantPool::new()).is_ok());

        let many_methods = ClassFile {
            access_flags: 0x0021,
            this_class: "Sample".into(),
            super_class: "java/lang/Object".into(),
            interfaces: Vec::new(),
            nested_classes: Rc::default(),
            fields: Vec::new(),
            methods: (0..65_536)
                .map(|_| Method {
                    access_flags: 0x0009,
                    name: String::new(),
                    descriptor: String::new(),
                    attributes: Vec::new(),
                })
                .collect(),
            attributes: Vec::new(),
        };
        assert_eq!(
            many_methods.to_bytes(ConstantPool::new()),
            Err(ClassfileError::TableTooLarge {
                kind: TableKind::Methods,
                len: 65_536,
            })
        );

        let many_class_attrs = ClassFile {
            access_flags: 0x0021,
            this_class: "Sample".into(),
            super_class: "java/lang/Object".into(),
            interfaces: Vec::new(),
            nested_classes: Rc::default(),
            fields: Vec::new(),
            methods: Vec::new(),
            attributes: (0..65_536)
                .map(|_| Attribute::LineNumberTable(Vec::new()))
                .collect(),
        };
        assert_eq!(
            many_class_attrs.to_bytes(ConstantPool::new()),
            Err(ClassfileError::TableTooLarge {
                kind: TableKind::ClassAttributes,
                len: 65_536,
            })
        );

        let many_method_attrs = minimal_class(
            vec![Method {
                access_flags: 0x0009,
                name: "m".into(),
                descriptor: "()V".into(),
                attributes: (0..65_536)
                    .map(|_| Attribute::LineNumberTable(Vec::new()))
                    .collect(),
            }],
            "Sample.java",
        );
        assert_eq!(
            many_method_attrs.to_bytes(ConstantPool::new()),
            Err(ClassfileError::TableTooLarge {
                kind: TableKind::MethodAttributes,
                len: 65_536,
            })
        );

        let many_code_attrs = minimal_class(
            vec![method_with_code(
                0x0009,
                "m",
                "()V",
                CodeAttribute {
                    max_stack: 0,
                    max_locals: 0,
                    code: vec![0xb1],
                    exception_table: Vec::new(),
                    attributes: (0..65_536)
                        .map(|_| Attribute::LineNumberTable(Vec::new()))
                        .collect(),
                },
            )],
            "Sample.java",
        );
        assert_eq!(
            many_code_attrs.to_bytes(ConstantPool::new()),
            Err(ClassfileError::TableTooLarge {
                kind: TableKind::CodeAttributes,
                len: 65_536,
            })
        );

        let many_lines = minimal_class(
            vec![method_with_code(
                0x0009,
                "m",
                "()V",
                CodeAttribute::new(0, 0, vec![0xb1], vec![(0, 1); 65_536], None),
            )],
            "Sample.java",
        );
        assert_eq!(
            many_lines.to_bytes(ConstantPool::new()),
            Err(ClassfileError::TableTooLarge {
                kind: TableKind::LineNumberTable,
                len: 65_536,
            })
        );

        let many_frames = minimal_class(
            vec![method_with_code(
                0x0009,
                "m",
                "()V",
                CodeAttribute::new(
                    0,
                    0,
                    vec![0xb1],
                    Vec::new(),
                    Some(StackMapTable {
                        locals_table: vec![vec![]],
                        entry_locals: LocalsId(0),
                        stack_table: vec![vec![]],
                        frames: (0..=u16::MAX)
                            .map(|offset| StackFrame {
                                offset,
                                locals: LocalsId(0),
                                stack: StackId::EMPTY,
                            })
                            .collect(),
                    }),
                ),
            )],
            "Sample.java",
        );
        assert_eq!(
            many_frames.to_bytes(ConstantPool::new()),
            Err(ClassfileError::TableTooLarge {
                kind: TableKind::StackMapFrames,
                len: 65_536,
            })
        );

        // Distinct empty entry_locals (LocalsId(0)) vs 65_536-entry frame locals (LocalsId(1))
        // forces FrameShape::Full.
        let many_locals = minimal_class(
            vec![method_with_code(
                0x0009,
                "m",
                "()V",
                CodeAttribute::new(
                    0,
                    0,
                    vec![0xb1],
                    Vec::new(),
                    Some(StackMapTable {
                        locals_table: vec![vec![], vec![VerificationType::Integer; 65_536]],
                        entry_locals: LocalsId(0),
                        stack_table: vec![vec![]],
                        frames: vec![StackFrame {
                            offset: 0,
                            locals: LocalsId(1),
                            stack: StackId::EMPTY,
                        }],
                    }),
                ),
            )],
            "Sample.java",
        );
        assert_eq!(
            many_locals.to_bytes(ConstantPool::new()),
            Err(ClassfileError::TableTooLarge {
                kind: TableKind::StackMapLocals,
                len: 65_536,
            })
        );

        let many_stack = minimal_class(
            vec![method_with_code(
                0x0009,
                "m",
                "()V",
                CodeAttribute::new(
                    0,
                    0,
                    vec![0xb1],
                    Vec::new(),
                    Some(StackMapTable {
                        locals_table: vec![vec![]],
                        entry_locals: LocalsId(0),
                        stack_table: vec![vec![], vec![VerificationType::Integer; 65_536]],
                        frames: vec![StackFrame {
                            offset: 0,
                            locals: LocalsId(0),
                            stack: StackId(1),
                        }],
                    }),
                ),
            )],
            "Sample.java",
        );
        assert_eq!(
            many_stack.to_bytes(ConstantPool::new()),
            Err(ClassfileError::TableTooLarge {
                kind: TableKind::StackMapStack,
                len: 65_536,
            })
        );

        // Portable attribute-length boundary checks across all AttributeKind variants.
        for kind in [
            AttributeKind::ConstantValue,
            AttributeKind::Code,
            AttributeKind::LineNumberTable,
            AttributeKind::StackMapTable,
            AttributeKind::SourceFile,
            AttributeKind::BootstrapMethods,
            AttributeKind::InnerClasses,
            AttributeKind::Exceptions,
        ] {
            assert_eq!(checked_u32_len(kind, u32::MAX as usize), Ok(u32::MAX));
            if let Ok(over) = usize::try_from(u64::from(u32::MAX) + 1) {
                assert_eq!(
                    checked_u32_len(kind, over),
                    Err(ClassfileError::AttributeTooLarge { kind, len: over })
                );
            }
        }
    }

    #[test]
    #[should_panic(expected = "Code attribute must contain at least one instruction")]
    fn code_attribute_new_panics_on_empty_code() {
        let _ = CodeAttribute::new(0, 0, Vec::new(), Vec::new(), None);
    }

    #[test]
    #[should_panic(expected = "Code attribute must contain at least one instruction")]
    fn to_bytes_panics_on_directly_constructed_empty_code() {
        let cf = minimal_class(
            vec![method_with_code(
                0x0009,
                "m",
                "()V",
                CodeAttribute {
                    max_stack: 0,
                    max_locals: 0,
                    code: Vec::new(),
                    exception_table: Vec::new(),
                    attributes: Vec::new(),
                },
            )],
            "Sample.java",
        );
        let _ = cf.to_bytes(ConstantPool::new());
    }

    #[test]
    #[should_panic(expected = "StackMapTable must contain at least one frame")]
    fn to_bytes_panics_on_directly_constructed_empty_stack_map() {
        let cf = minimal_class(
            vec![method_with_code(
                0x0009,
                "m",
                "()V",
                CodeAttribute {
                    max_stack: 0,
                    max_locals: 0,
                    code: vec![0xb1],
                    exception_table: Vec::new(),
                    attributes: vec![Attribute::StackMapTable(StackMapTable {
                        locals_table: vec![vec![]],
                        entry_locals: LocalsId(0),
                        stack_table: vec![vec![]],
                        frames: Vec::new(),
                    })],
                },
            )],
            "Sample.java",
        );
        let _ = cf.to_bytes(ConstantPool::new());
    }

    #[test]
    #[should_panic(expected = "StackMapTable frame offsets must be strictly increasing")]
    fn to_bytes_panics_on_duplicate_stack_map_offset() {
        let cf = minimal_class(
            vec![method_with_code(
                0x0009,
                "m",
                "()V",
                CodeAttribute::new(
                    0,
                    0,
                    vec![0xb1],
                    Vec::new(),
                    Some(StackMapTable {
                        locals_table: vec![vec![]],
                        entry_locals: LocalsId(0),
                        stack_table: vec![vec![]],
                        frames: vec![
                            StackFrame {
                                offset: 5,
                                locals: LocalsId(0),
                                stack: StackId::EMPTY,
                            },
                            StackFrame {
                                offset: 5,
                                locals: LocalsId(0),
                                stack: StackId::EMPTY,
                            },
                        ],
                    }),
                ),
            )],
            "Sample.java",
        );
        let _ = cf.to_bytes(ConstantPool::new());
    }

    #[test]
    #[should_panic(expected = "StackMapTable frame offsets must be strictly increasing")]
    fn to_bytes_panics_on_decreasing_stack_map_offset() {
        let cf = minimal_class(
            vec![method_with_code(
                0x0009,
                "m",
                "()V",
                CodeAttribute::new(
                    0,
                    0,
                    vec![0xb1],
                    Vec::new(),
                    Some(StackMapTable {
                        locals_table: vec![vec![]],
                        entry_locals: LocalsId(0),
                        stack_table: vec![vec![]],
                        frames: vec![
                            StackFrame {
                                offset: 10,
                                locals: LocalsId(0),
                                stack: StackId::EMPTY,
                            },
                            StackFrame {
                                offset: 4,
                                locals: LocalsId(0),
                                stack: StackId::EMPTY,
                            },
                        ],
                    }),
                ),
            )],
            "Sample.java",
        );
        let _ = cf.to_bytes(ConstantPool::new());
    }

    #[test]
    fn fields_and_constant_value_serialize_preserving_signed_zero_and_canonical_nan() {
        let fields = vec![
            Field::new(0x0008, "mutInt", "I"),
            Field::with_constant_value(0x0019, "B_FALSE", "Z", ConstantValueEntry::Integer(0)),
            Field::with_constant_value(0x0019, "B_TRUE", "Z", ConstantValueEntry::Integer(1)),
            Field::with_constant_value(0x001a, "BYTE_MIN", "B", ConstantValueEntry::Integer(-128)),
            Field::with_constant_value(0x001a, "BYTE_MAX", "B", ConstantValueEntry::Integer(127)),
            Field::with_constant_value(
                0x001c,
                "SHORT_MIN",
                "S",
                ConstantValueEntry::Integer(-32_768),
            ),
            Field::with_constant_value(
                0x001c,
                "SHORT_MAX",
                "S",
                ConstantValueEntry::Integer(32_767),
            ),
            Field::with_constant_value(0x0018, "CHAR_MIN", "C", ConstantValueEntry::Integer(0)),
            Field::with_constant_value(
                0x0018,
                "CHAR_MAX",
                "C",
                ConstantValueEntry::Integer(65_535),
            ),
            Field::with_constant_value(0x0018, "LONG_V", "J", ConstantValueEntry::Long(99)),
            Field::with_constant_value(
                0x0018,
                "NEG_ZERO_F",
                "F",
                ConstantValueEntry::Float((-0.0f32).to_bits()),
            ),
            Field::with_constant_value(
                0x0018,
                "NAN_F",
                "F",
                ConstantValueEntry::Float(0x7fc0_0001),
            ),
            Field::with_constant_value(
                0x0018,
                "NEG_ZERO_D",
                "D",
                ConstantValueEntry::Double((-0.0f64).to_bits()),
            ),
            Field::with_constant_value(
                0x0018,
                "NAN_D",
                "D",
                ConstantValueEntry::Double(0x7ff8_0000_0000_0001),
            ),
        ];
        let cf = ClassFile::new(
            0x0021,
            "Sample",
            "java/lang/Object",
            fields,
            Vec::new(),
            "Sample.java",
        );
        let bytes = cf.to_bytes(ConstantPool::new()).unwrap();
        let mut c = Cursor::new(&bytes);
        assert_eq!(c.u32(), 0xCAFEBABE);
        let _ = c.take(4); // minor, major
        let pool = DecodedPool::parse(&mut c);
        let _ = c.take(8); // access, this, super, interfaces
        assert_eq!(c.u16(), 14); // fields_count

        // First field has no attributes.
        assert_eq!(c.u16(), 0x0008);
        assert_eq!(pool.utf8(c.u16()), "mutInt");
        assert_eq!(pool.utf8(c.u16()), "I");
        assert_eq!(c.u16(), 0);

        let expected = [
            (0x0019, "B_FALSE", "Z", DecodedEntry::Integer(0)),
            (0x0019, "B_TRUE", "Z", DecodedEntry::Integer(1)),
            (
                0x001a,
                "BYTE_MIN",
                "B",
                DecodedEntry::Integer((-128i32) as u32),
            ),
            (0x001a, "BYTE_MAX", "B", DecodedEntry::Integer(127)),
            (
                0x001c,
                "SHORT_MIN",
                "S",
                DecodedEntry::Integer((-32_768i32) as u32),
            ),
            (0x001c, "SHORT_MAX", "S", DecodedEntry::Integer(32_767)),
            (0x0018, "CHAR_MIN", "C", DecodedEntry::Integer(0)),
            (0x0018, "CHAR_MAX", "C", DecodedEntry::Integer(65_535)),
            (0x0018, "LONG_V", "J", DecodedEntry::Long(99)),
            (
                0x0018,
                "NEG_ZERO_F",
                "F",
                DecodedEntry::Float((-0.0f32).to_bits()),
            ),
            (0x0018, "NAN_F", "F", DecodedEntry::Float(0x7fc0_0000)),
            (
                0x0018,
                "NEG_ZERO_D",
                "D",
                DecodedEntry::Double((-0.0f64).to_bits()),
            ),
            (
                0x0018,
                "NAN_D",
                "D",
                DecodedEntry::Double(0x7ff8_0000_0000_0000),
            ),
        ];
        for (flags, name, desc, entry) in expected {
            assert_eq!(c.u16(), flags);
            assert_eq!(pool.utf8(c.u16()), name);
            assert_eq!(pool.utf8(c.u16()), desc);
            assert_eq!(c.u16(), 1);
            assert_eq!(pool.utf8(c.u16()), "ConstantValue");
            assert_eq!(c.u32(), 2);
            let idx = c.u16();
            assert_eq!(*pool.get(idx), entry);
        }
    }

    #[test]
    fn constant_value_constant_pool_overflow_handles_one_and_two_slot_entries() {
        let build_pool_at = |target_count: u16, desc: &str| {
            let mut cp = ConstantPool::new();
            cp.class("Sample").unwrap();
            cp.class("java/lang/Object").unwrap();
            cp.utf8("K").unwrap();
            cp.utf8(desc).unwrap();
            cp.utf8("ConstantValue").unwrap();
            cp.utf8("SourceFile").unwrap();
            cp.utf8("Sample.java").unwrap();
            let mut n = 0i32;
            while cp.count() < target_count {
                cp.integer(n).unwrap();
                n += 1;
            }
            assert_eq!(cp.count(), target_count);
            cp
        };

        // At 65_534, a 1-slot Integer fits at slot 65_534 while 2-slot Long/Double overflow.
        let int_cf = ClassFile::new(
            0x0021,
            "Sample",
            "java/lang/Object",
            vec![Field::with_constant_value(
                0x0018,
                "K",
                "I",
                ConstantValueEntry::Integer(999_999),
            )],
            Vec::new(),
            "Sample.java",
        );
        assert!(int_cf.to_bytes(build_pool_at(65_534, "I")).is_ok());
        assert_eq!(
            int_cf.to_bytes(build_pool_at(65_535, "I")),
            Err(ClassfileError::ConstantPoolOverflow)
        );

        let long_cf = ClassFile::new(
            0x0021,
            "Sample",
            "java/lang/Object",
            vec![Field::with_constant_value(
                0x0018,
                "K",
                "J",
                ConstantValueEntry::Long(999_999),
            )],
            Vec::new(),
            "Sample.java",
        );
        assert!(long_cf.to_bytes(build_pool_at(65_533, "J")).is_ok());
        assert_eq!(
            long_cf.to_bytes(build_pool_at(65_534, "J")),
            Err(ClassfileError::ConstantPoolOverflow)
        );

        let double_cf = ClassFile::new(
            0x0021,
            "Sample",
            "java/lang/Object",
            vec![Field::with_constant_value(
                0x0018,
                "K",
                "D",
                ConstantValueEntry::Double(1.5f64.to_bits()),
            )],
            Vec::new(),
            "Sample.java",
        );
        assert!(double_cf.to_bytes(build_pool_at(65_533, "D")).is_ok());
        assert_eq!(
            double_cf.to_bytes(build_pool_at(65_534, "D")),
            Err(ClassfileError::ConstantPoolOverflow)
        );
    }

    #[test]
    #[should_panic(expected = "incompatible with field descriptor")]
    fn field_with_constant_value_panics_on_mismatched_descriptor() {
        let _ = Field::with_constant_value(0x0018, "x", "I", ConstantValueEntry::Long(1));
    }

    #[test]
    #[should_panic(expected = "boolean ConstantValue 2 out of range 0..=1")]
    fn field_with_constant_value_panics_on_boolean_above_range() {
        let _ = Field::with_constant_value(0x0018, "b", "Z", ConstantValueEntry::Integer(2));
    }

    #[test]
    #[should_panic(expected = "boolean ConstantValue -1 out of range 0..=1")]
    fn field_with_constant_value_panics_on_boolean_below_range() {
        let _ = Field::with_constant_value(0x0018, "b", "Z", ConstantValueEntry::Integer(-1));
    }

    #[test]
    #[should_panic(expected = "byte ConstantValue 128 out of range")]
    fn field_with_constant_value_panics_on_byte_above_range() {
        let _ = Field::with_constant_value(0x0018, "b", "B", ConstantValueEntry::Integer(128));
    }

    #[test]
    #[should_panic(expected = "byte ConstantValue -129 out of range")]
    fn field_with_constant_value_panics_on_byte_below_range() {
        let _ = Field::with_constant_value(0x0018, "b", "B", ConstantValueEntry::Integer(-129));
    }

    #[test]
    #[should_panic(expected = "short ConstantValue -32769 out of range")]
    fn field_with_constant_value_panics_on_short_below_range() {
        let _ = Field::with_constant_value(0x0018, "s", "S", ConstantValueEntry::Integer(-32_769));
    }

    #[test]
    #[should_panic(expected = "short ConstantValue 32768 out of range")]
    fn field_with_constant_value_panics_on_short_above_range() {
        let _ = Field::with_constant_value(0x0018, "s", "S", ConstantValueEntry::Integer(32_768));
    }

    #[test]
    #[should_panic(expected = "char ConstantValue -1 out of range")]
    fn field_with_constant_value_panics_on_char_below_range() {
        let _ = Field::with_constant_value(0x0018, "c", "C", ConstantValueEntry::Integer(-1));
    }

    #[test]
    #[should_panic(expected = "char ConstantValue 65536 out of range")]
    fn field_with_constant_value_panics_on_char_above_range() {
        let _ = Field::with_constant_value(0x0018, "c", "C", ConstantValueEntry::Integer(65_536));
    }

    #[test]
    #[should_panic(expected = "duplicate ConstantValue attributes")]
    fn to_bytes_panics_on_duplicate_constant_value_attributes() {
        let cf = ClassFile {
            access_flags: 0x0021,
            this_class: "Sample".into(),
            super_class: "java/lang/Object".into(),
            interfaces: Vec::new(),
            nested_classes: Rc::default(),
            fields: vec![Field {
                access_flags: 0x0018,
                name: "x".into(),
                descriptor: "I".into(),
                attributes: vec![
                    Attribute::ConstantValue(ConstantValueEntry::Integer(1)),
                    Attribute::ConstantValue(ConstantValueEntry::Integer(2)),
                ],
            }],
            methods: Vec::new(),
            attributes: Vec::new(),
        };
        let _ = cf.to_bytes(ConstantPool::new());
    }

    #[test]
    #[should_panic(expected = "incompatible with field descriptor")]
    fn to_bytes_panics_on_directly_constructed_invalid_constant_value() {
        let cf = ClassFile {
            access_flags: 0x0021,
            this_class: "Sample".into(),
            super_class: "java/lang/Object".into(),
            interfaces: Vec::new(),
            nested_classes: Rc::default(),
            fields: vec![Field {
                access_flags: 0x0018,
                name: "x".into(),
                descriptor: "J".into(),
                attributes: vec![Attribute::ConstantValue(ConstantValueEntry::Integer(1))],
            }],
            methods: Vec::new(),
            attributes: Vec::new(),
        };
        let _ = cf.to_bytes(ConstantPool::new());
    }

    #[test]
    fn string_constant_value_and_null_verification_type_round_trip() {
        use crate::java_string::JavaString;

        let payload = JavaString::from_units(vec![0x0041, 0x0000, 0xD83D, 0xDE00, 0xD800]);
        let field = Field::with_constant_value(
            0x0018,
            "S",
            "Ljava/lang/String;",
            ConstantValueEntry::String(payload),
        );
        let stack_map = StackMapTable {
            locals_table: vec![
                vec![VerificationType::Object("[Ljava/lang/String;".into())],
                vec![
                    VerificationType::Object("[Ljava/lang/String;".into()),
                    VerificationType::Null,
                ],
            ],
            entry_locals: LocalsId(0),
            stack_table: vec![
                vec![],
                vec![VerificationType::Null],
                vec![VerificationType::Null, VerificationType::Integer],
            ],
            frames: vec![
                StackFrame {
                    offset: 1,
                    locals: LocalsId(0),
                    stack: StackId(1),
                },
                StackFrame {
                    offset: 2,
                    locals: LocalsId(1),
                    stack: StackId::EMPTY,
                },
                StackFrame {
                    offset: 3,
                    locals: LocalsId(1),
                    stack: StackId(2),
                },
            ],
        };
        let main = method_with_code(
            0x0009,
            "main",
            "([Ljava/lang/String;)V",
            CodeAttribute::new(2, 2, vec![0xb1], Vec::new(), Some(stack_map)),
        );
        let cf = ClassFile::new(
            0x0021,
            "Sample",
            "java/lang/Object",
            vec![field],
            vec![main],
            "Sample.java",
        );

        let bytes = cf.to_bytes(ConstantPool::new()).unwrap();
        let mut c = Cursor::new(&bytes);
        assert_eq!(c.u32(), 0xCAFEBABE);
        let _ = c.take(4);
        let pool = DecodedPool::parse(&mut c);
        let _ = c.take(8); // access, this, super, interfaces
        assert_eq!(c.u16(), 1); // fields
        assert_eq!(c.u16(), 0x0018);
        assert_eq!(pool.utf8(c.u16()), "S");
        assert_eq!(pool.utf8(c.u16()), "Ljava/lang/String;");
        assert_eq!(c.u16(), 1); // field attrs
        assert_eq!(pool.utf8(c.u16()), "ConstantValue");
        assert_eq!(c.u32(), 2);
        let str_slot = c.u16();
        let DecodedEntry::StringConst(utf8_slot) = *pool.get(str_slot) else {
            panic!("expected StringConst at slot {str_slot}");
        };
        assert_eq!(
            *pool.get(utf8_slot),
            DecodedEntry::Utf8(vec![
                0x41, 0xC0, 0x80, 0xED, 0xA0, 0xBD, 0xED, 0xB8, 0x80, 0xED, 0xA0, 0x80,
            ])
        );

        assert_eq!(c.u16(), 1); // methods
        let _ = c.take(6);
        assert_eq!(c.u16(), 1);
        assert_eq!(pool.utf8(c.u16()), "Code");
        let code_attr_len = c.u32() as usize;
        let mut cc = Cursor::new(c.take(code_attr_len));
        let _ = cc.take(4);
        let code_len = cc.u32() as usize;
        let _ = cc.take(code_len);
        assert_eq!(cc.u16(), 0);
        assert_eq!(cc.u16(), 1);
        assert_eq!(pool.utf8(cc.u16()), "StackMapTable");
        let smt_len = cc.u32() as usize;
        let smt_bytes = cc.take(smt_len);
        // Pin raw JVMS tag 5 (ITEM_Null) directly in SameLocals1 (65, 5), Append (252, 0, 0, 5),
        // and Full frame locals/stack entries so a symmetric tag bug cannot evade round-trip decode.
        assert_eq!(&smt_bytes[0..8], &[0, 3, 65, 5, 252, 0, 0, 5]);
        assert_eq!(&smt_bytes[smt_bytes.len() - 5..], &[5, 0, 2, 5, 1]);
        let decoded = decode_stack_map(smt_bytes, &pool);
        assert_eq!(
            decoded,
            vec![
                DecodedFrame::SameLocals1(1, VerificationType::Null),
                DecodedFrame::Append(0, vec![VerificationType::Null]),
                DecodedFrame::Full(
                    0,
                    vec![
                        VerificationType::Object("[Ljava/lang/String;".into()),
                        VerificationType::Null,
                    ],
                    vec![VerificationType::Null, VerificationType::Integer],
                ),
            ]
        );

        // Oversized ConstantValueEntry::String returns ModifiedUtf8TooLong cleanly.
        let over_cf = ClassFile::new(
            0x0021,
            "Sample",
            "java/lang/Object",
            vec![Field::with_constant_value(
                0x0018,
                "OVER",
                "Ljava/lang/String;",
                ConstantValueEntry::String(JavaString::from_units(vec![u16::from(b'a'); 65_536])),
            )],
            Vec::new(),
            "Sample.java",
        );
        assert_eq!(
            over_cf.to_bytes(ConstantPool::new()),
            Err(ClassfileError::ModifiedUtf8TooLong { len: 65_536 })
        );
    }

    #[test]
    #[should_panic(expected = "incompatible with field descriptor")]
    fn field_with_constant_value_panics_on_string_for_object_descriptor() {
        use crate::java_string::JavaString;
        let _ = Field::with_constant_value(
            0x0018,
            "O",
            "Ljava/lang/Object;",
            ConstantValueEntry::String(JavaString::from("a")),
        );
    }

    #[test]
    fn bootstrap_methods_wire_bytes_dedup_and_limits() {
        use crate::classfile::{BootstrapArg, BootstrapMethod, ReferenceKind};
        use crate::java_string::JavaString;

        let bsm_desc = "(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;Ljava/lang/String;[Ljava/lang/Object;)Ljava/lang/invoke/CallSite;";
        let recipe = JavaString::from_units(vec![0x0001, 0x0002]);
        let literal = JavaString::from_units(vec![0x0001, 0xD800]);
        let bsm0 = BootstrapMethod {
            kind: ReferenceKind::InvokeStatic,
            owner: "java/lang/invoke/StringConcatFactory".into(),
            name: "makeConcatWithConstants".into(),
            descriptor: bsm_desc.into(),
            arguments: vec![
                BootstrapArg::String(recipe.clone()),
                BootstrapArg::String(literal.clone()),
            ],
        };
        let bsm1 = BootstrapMethod {
            kind: ReferenceKind::InvokeStatic,
            owner: "java/lang/invoke/StringConcatFactory".into(),
            name: "makeConcatWithConstants".into(),
            descriptor: bsm_desc.into(),
            arguments: vec![BootstrapArg::String(recipe.clone())],
        };

        let mut cp = ConstantPool::new();
        let indy0 = cp
            .invoke_dynamic(0, "makeConcatWithConstants", "(I)Ljava/lang/String;")
            .unwrap();
        let indy1 = cp
            .invoke_dynamic(1, "makeConcatWithConstants", "()Ljava/lang/String;")
            .unwrap();
        let mut cf = ClassFile::new(
            0x0021,
            "Sample",
            "java/lang/Object",
            Vec::new(),
            vec![minimal_method("m")],
            "Sample.java",
        );
        cf.attributes
            .push(Attribute::BootstrapMethods(vec![bsm0.clone(), bsm1]));

        let bytes = cf.to_bytes(cp).unwrap();
        let mut c = Cursor::new(&bytes);
        assert_eq!(c.u32(), 0xCAFEBABE);
        let _ = c.take(4);
        let pool = DecodedPool::parse(&mut c);
        let _ = c.take(10); // access, this, super, interfaces, fields
        assert_eq!(c.u16(), 1); // methods
        let _ = c.take(6);
        assert_eq!(c.u16(), 1);
        assert_eq!(pool.utf8(c.u16()), "Code");
        let code_len = c.u32() as usize;
        let _ = c.take(code_len);

        assert_eq!(c.u16(), 2); // SourceFile, BootstrapMethods
        assert_eq!(pool.utf8(c.u16()), "SourceFile");
        assert_eq!(c.u32(), 2);
        assert_eq!(pool.utf8(c.u16()), "Sample.java");

        assert_eq!(pool.utf8(c.u16()), "BootstrapMethods");
        let attr_len = c.u32() as usize;
        assert_eq!(attr_len, 2 + (4 + 4) + (4 + 2));
        let mut bc = Cursor::new(c.take(attr_len));
        assert_eq!(bc.u16(), 2); // num_bootstrap_methods
        let mh0 = bc.u16();
        assert_eq!(bc.u16(), 2); // num_bootstrap_arguments
        let arg0_0 = bc.u16();
        let arg0_1 = bc.u16();
        let mh1 = bc.u16();
        assert_eq!(bc.u16(), 1);
        let arg1_0 = bc.u16();
        assert_eq!(bc.pos, attr_len);
        assert_eq!(c.pos, bytes.len());

        // Identical MethodHandle and repeated recipe String deduplicate across entries.
        assert_eq!(mh0, mh1);
        assert_eq!(arg0_0, arg1_0);
        assert!(matches!(pool.get(mh0), DecodedEntry::MethodHandle(6, _)));
        assert!(matches!(pool.get(indy0), DecodedEntry::InvokeDynamic(0, _)));
        assert!(matches!(pool.get(indy1), DecodedEntry::InvokeDynamic(1, _)));
        let DecodedEntry::StringConst(lit_utf8) = *pool.get(arg0_1) else {
            panic!("expected StringConst for bootstrap argument");
        };
        assert_eq!(
            *pool.get(lit_utf8),
            DecodedEntry::Utf8(vec![0x01, 0xED, 0xA0, 0x80])
        );

        // TableTooLarge on BootstrapMethods count 65_536.
        let mut too_many_bsm = minimal_class(Vec::new(), "Sample.java");
        too_many_bsm
            .attributes
            .push(Attribute::BootstrapMethods(vec![bsm0.clone(); 65_536]));
        assert_eq!(
            too_many_bsm.to_bytes(ConstantPool::new()),
            Err(ClassfileError::TableTooLarge {
                kind: TableKind::BootstrapMethods,
                len: 65_536,
            })
        );

        // TableTooLarge on BootstrapArguments count 65_536.
        let mut too_many_args = minimal_class(Vec::new(), "Sample.java");
        too_many_args
            .attributes
            .push(Attribute::BootstrapMethods(vec![BootstrapMethod {
                arguments: vec![BootstrapArg::String(recipe); 65_536],
                ..bsm0.clone()
            }]));
        assert_eq!(
            too_many_args.to_bytes(ConstantPool::new()),
            Err(ClassfileError::TableTooLarge {
                kind: TableKind::BootstrapArguments,
                len: 65_536,
            })
        );

        // Oversized 65_536-byte BootstrapArg::String fails with ModifiedUtf8TooLong.
        let mut oversized_arg = minimal_class(Vec::new(), "Sample.java");
        oversized_arg
            .attributes
            .push(Attribute::BootstrapMethods(vec![BootstrapMethod {
                arguments: vec![BootstrapArg::String(JavaString::from_units(vec![
                    u16::from(
                        b'a'
                    );
                    65_536
                ]))],
                ..bsm0
            }]));
        assert_eq!(
            oversized_arg.to_bytes(ConstantPool::new()),
            Err(ClassfileError::ModifiedUtf8TooLong { len: 65_536 })
        );

        // ClassAttributes count overflow takes precedence over duplicate BootstrapMethods panic.
        let many_dup_bsm = ClassFile {
            access_flags: 0x0021,
            this_class: "Sample".into(),
            super_class: "java/lang/Object".into(),
            interfaces: Vec::new(),
            nested_classes: Rc::default(),
            fields: Vec::new(),
            methods: Vec::new(),
            attributes: (0..65_536)
                .map(|_| Attribute::BootstrapMethods(Vec::new()))
                .collect(),
        };
        assert_eq!(
            many_dup_bsm.to_bytes(ConstantPool::new()),
            Err(ClassfileError::TableTooLarge {
                kind: TableKind::ClassAttributes,
                len: 65_536,
            })
        );
    }

    #[test]
    #[should_panic(expected = "duplicate BootstrapMethods attributes")]
    fn to_bytes_panics_on_duplicate_bootstrap_methods_attributes() {
        let mut cf = minimal_class(Vec::new(), "Sample.java");
        cf.attributes.push(Attribute::BootstrapMethods(Vec::new()));
        cf.attributes.push(Attribute::BootstrapMethods(Vec::new()));
        let _ = cf.to_bytes(ConstantPool::new());
    }

    #[test]
    #[should_panic(expected = "without a BootstrapMethods attribute")]
    fn to_bytes_panics_on_invoke_dynamic_without_bootstrap_methods() {
        let mut cp = ConstantPool::new();
        cp.invoke_dynamic(0, "makeConcatWithConstants", "()Ljava/lang/String;")
            .unwrap();
        let cf = minimal_class(Vec::new(), "Sample.java");
        let _ = cf.to_bytes(cp);
    }

    #[test]
    #[should_panic(expected = "out-of-range BootstrapMethods index")]
    fn to_bytes_panics_on_invoke_dynamic_out_of_range_bsm_index() {
        use crate::classfile::{BootstrapMethod, ReferenceKind};

        let mut cp = ConstantPool::new();
        cp.invoke_dynamic(1, "makeConcatWithConstants", "()Ljava/lang/String;")
            .unwrap();
        let mut cf = minimal_class(Vec::new(), "Sample.java");
        cf.attributes
            .push(Attribute::BootstrapMethods(vec![BootstrapMethod {
                kind: ReferenceKind::InvokeStatic,
                owner: "A".into(),
                name: "b".into(),
                descriptor: "()V".into(),
                arguments: Vec::new(),
            }]));
        let _ = cf.to_bytes(cp);
    }
}
