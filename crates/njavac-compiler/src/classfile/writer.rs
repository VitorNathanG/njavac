use super::buffer::ByteBuf;
use super::model::{Attribute, ClassFile, LocalsId, StackMapTable, VerificationType};
use super::pool::ConstantPool;

impl ClassFile {
    /// Serialize the class file in a single pass over the class body, interning
    /// structural names and stack-map object classes directly into `cp`, then
    /// prepending the class header and serialized constant pool.
    pub fn to_bytes(&self, mut cp: ConstantPool) -> Vec<u8> {
        let mut body = ByteBuf::with_capacity(512);
        let this_idx = cp.class(&self.this_class);
        let super_idx = cp.class(&self.super_class);
        body.u16(self.access_flags);
        body.u16(this_idx);
        body.u16(super_idx);
        body.u16(0); // interfaces_count
        body.u16(0); // fields_count

        body.u16(self.methods.len() as u16);
        for m in &self.methods {
            body.u16(m.access_flags);
            body.u16(cp.utf8(&m.name));
            body.u16(cp.utf8(&m.descriptor));
            write_attributes(&mut body, &m.attributes, &mut cp);
        }

        write_attributes(&mut body, &self.attributes, &mut cp);

        let mut buf = ByteBuf::with_capacity(body.len() + 512);
        buf.u32(0xCAFEBABE);
        buf.u16(0); // minor
        buf.u16(69); // major: Java 25
        cp.serialize(&mut buf);
        buf.bytes(body.as_slice());
        buf.into_vec()
    }
}

fn attribute_name(attribute: &Attribute) -> &'static str {
    match attribute {
        Attribute::Code(_) => "Code",
        Attribute::LineNumberTable(_) => "LineNumberTable",
        Attribute::StackMapTable(_) => "StackMapTable",
        Attribute::SourceFile(_) => "SourceFile",
    }
}

/// Write an ordered attribute vector directly into the body buffer. Each body
/// reserves its length field, writes recursively while interning any referenced
/// constants on demand, then backpatches the measured byte count.
fn write_attributes(buf: &mut ByteBuf, attributes: &[Attribute], cp: &mut ConstantPool) {
    buf.u16(attributes.len() as u16);
    for attribute in attributes {
        buf.u16(cp.utf8(attribute_name(attribute)));
        let length_at = buf.reserve_u32();
        let body_start = buf.len();
        write_attribute_body(buf, attribute, cp);
        buf.patch_u32(length_at, (buf.len() - body_start) as u32);
    }
}

fn write_attribute_body(buf: &mut ByteBuf, attribute: &Attribute, cp: &mut ConstantPool) {
    match attribute {
        Attribute::Code(code) => {
            buf.u16(code.max_stack);
            buf.u16(code.max_locals);
            buf.u32(code.code.len() as u32);
            buf.bytes(&code.code);
            buf.u16(0); // exception_table_length
            write_attributes(buf, &code.attributes, cp);
        }
        Attribute::LineNumberTable(line_numbers) => {
            buf.u16(line_numbers.len() as u16);
            for &(pc, line) in line_numbers {
                buf.u16(pc);
                buf.u16(line);
            }
        }
        Attribute::StackMapTable(stack_map) => {
            write_stack_map_body(buf, stack_map, cp);
        }
        Attribute::SourceFile(source_file) => buf.u16(cp.utf8(source_file)),
    }
}

/// Write a method's `StackMapTable` attribute body (`number_of_entries`
/// followed by frames) into the caller's measured attribute-body buffer.
///
/// The first frame uses its absolute bytecode offset as `offset_delta`; every
/// subsequent frame uses `offset - prev_offset - 1` per JVMS 4.7.4. The
/// smallest JVMS frame form that represents the transition from the previous
/// frame is chosen (`same`, `same_locals_1_stack_item`, `append`, `chop`, or
/// `full_frame`).
fn write_stack_map_body(buf: &mut ByteBuf, stack_map: &StackMapTable, cp: &mut ConstantPool) {
    buf.u16(stack_map.frames.len() as u16);

    let mut prev_offset: Option<u16> = None;
    let mut prev_locals = stack_map.entry_locals;
    for f in &stack_map.frames {
        let delta = match prev_offset {
            None => f.offset,
            Some(p) => f.offset - p - 1,
        };
        let locals = &stack_map.locals_table[f.locals.0];
        match classify_frame(&stack_map.locals_table, f.locals, &f.stack, prev_locals) {
            FrameShape::Same if delta <= 63 => buf.u8(delta as u8),
            FrameShape::Same => {
                buf.u8(251); // same_frame_extended
                buf.u16(delta);
            }
            FrameShape::SameLocals1(vt) if delta <= 63 => {
                buf.u8(64 + delta as u8); // same_locals_1_stack_item_frame
                write_verification_type(vt, buf, cp);
            }
            FrameShape::SameLocals1(vt) => {
                buf.u8(247); // same_locals_1_stack_item_frame_extended
                buf.u16(delta);
                write_verification_type(vt, buf, cp);
            }
            FrameShape::Append(new) => {
                buf.u8(251 + new.len() as u8); // append_frame (k = 1..=3)
                buf.u16(delta);
                for vt in new {
                    write_verification_type(vt, buf, cp);
                }
            }
            FrameShape::Chop(k) => {
                buf.u8(251 - k); // chop_frame
                buf.u16(delta);
            }
            FrameShape::Full => {
                buf.u8(255);
                buf.u16(delta);
                buf.u16(locals.len() as u16);
                for vt in locals {
                    write_verification_type(vt, buf, cp);
                }
                buf.u16(f.stack.len() as u16);
                for vt in &f.stack {
                    write_verification_type(vt, buf, cp);
                }
            }
        }

        prev_offset = Some(f.offset);
        prev_locals = f.locals;
    }
}

fn write_verification_type(vt: &VerificationType, buf: &mut ByteBuf, cp: &mut ConstantPool) {
    match vt {
        VerificationType::Top => buf.u8(0),
        VerificationType::Integer => buf.u8(1),
        VerificationType::Float => buf.u8(2),
        VerificationType::Double => buf.u8(3),
        VerificationType::Long => buf.u8(4),
        VerificationType::Object(name) => {
            buf.u8(7);
            buf.u16(cp.class(name));
        }
    }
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
mod tests {
    use super::*;
    use crate::classfile::buffer::Cursor;
    use crate::classfile::pool::{DecodedEntry, DecodedPool};
    use crate::classfile::{CodeAttribute, Method, StackFrame};

    #[derive(Debug, PartialEq, Eq)]
    enum DecodedFrame {
        Same(u16),
        SameExtended(u16),
        SameLocals1(u16, VerificationType),
        SameLocals1Extended(u16, VerificationType),
        Append(u16, Vec<VerificationType>),
        Chop(u16, u8),
        Full(u16, Vec<VerificationType>, Vec<VerificationType>),
    }

    fn decode_vt(c: &mut Cursor<'_>, pool: &DecodedPool) -> VerificationType {
        match c.u8() {
            0 => VerificationType::Top,
            1 => VerificationType::Integer,
            2 => VerificationType::Float,
            3 => VerificationType::Double,
            4 => VerificationType::Long,
            7 => VerificationType::Object(pool.class_name(c.u16()).to_string()),
            other => panic!("unexpected verification type tag {other}"),
        }
    }

    fn decode_stack_map(bytes: &[u8], pool: &DecodedPool) -> Vec<DecodedFrame> {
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
            frames: vec![
                // Same at delta == 63 and SameExtended at delta == 64.
                StackFrame {
                    offset: 63,
                    locals: LocalsId(0),
                    stack: vec![],
                },
                StackFrame {
                    offset: 128,
                    locals: LocalsId(0),
                    stack: vec![],
                },
                // SameLocals1 at delta == 63 (frame-only Object) and Extended at delta == 64.
                StackFrame {
                    offset: 192,
                    locals: LocalsId(0),
                    stack: vec![VerificationType::Object("FrameOnlyStack".to_string())],
                },
                StackFrame {
                    offset: 257,
                    locals: LocalsId(0),
                    stack: vec![VerificationType::Integer],
                },
                // Append k == 3 (tag 254) and Chop k == 3 (tag 248).
                StackFrame {
                    offset: 260,
                    locals: LocalsId(1),
                    stack: vec![],
                },
                StackFrame {
                    offset: 265,
                    locals: LocalsId(0),
                    stack: vec![],
                },
                // Full due to live 2-item stack (reusing caller-interned PrintStream class).
                StackFrame {
                    offset: 270,
                    locals: LocalsId(2),
                    stack: vec![
                        VerificationType::Object("java/io/PrintStream".to_string()),
                        VerificationType::Integer,
                    ],
                },
                // Full despite length delta +1 and empty stack because prefix slot 1 differs.
                StackFrame {
                    offset: 275,
                    locals: LocalsId(3),
                    stack: vec![],
                },
                // Full due to append overflow (k == 4 > 3).
                StackFrame {
                    offset: 280,
                    locals: LocalsId(4),
                    stack: vec![],
                },
                // Full due to chop overflow (k == 4 > 3).
                StackFrame {
                    offset: 285,
                    locals: LocalsId(3),
                    stack: vec![],
                },
            ],
        };

        let code = CodeAttribute::new(2, 9, vec![0xb1], vec![(0, 1)], Some(stack_map));
        let main = Method::with_code(0x0009, "main", "([Ljava/lang/String;)V", code);
        let cf = ClassFile::new(
            0x0021,
            "Sample",
            "java/lang/Object",
            vec![main],
            "Sample.java",
        );

        // Pre-populate cp with a wide entry and a shared class/methodref to prove
        // single-pass serialization preserves caller slots and deduplicates against them.
        let mut cp = ConstantPool::new();
        let long_slot = cp.long(0x0102_0304_0506_0708);
        let println_slot = cp.methodref("java/io/PrintStream", "println", "(I)V");
        let print_stream_class = cp.class("java/io/PrintStream");
        let object_class = cp.class("java/lang/Object");

        let bytes = cf.to_bytes(cp);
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
}
