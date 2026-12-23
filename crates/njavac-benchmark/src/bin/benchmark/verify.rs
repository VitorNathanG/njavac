mod boundaries;
mod class_sets;
mod observer;

pub(super) use boundaries::verify_boundaries;
pub(super) use observer::verify_observer;

use std::path::{Path, PathBuf};

use njavac_observe::ClassSet;

use crate::correctness::LazyObserver;

/// Compile a generated program of one source file with the reference compiler.
fn compile_reference(
    observer: &mut LazyObserver<'_>,
    directory: &Path,
    name: &str,
    source: &str,
) -> Result<ClassSet, String> {
    let file = write_source(directory, name, source)?;
    observer
        .compile(name, &[&file])?
        .map_err(|diagnostics| format!("{name}: reference compilation refused: {diagnostics}"))
}

fn write_source(directory: &Path, name: &str, source: &str) -> Result<PathBuf, String> {
    let file = directory.join(format!("{name}.java"));
    std::fs::write(&file, source)
        .map_err(|error| format!("cannot write {}: {error}", file.display()))?;
    Ok(file)
}

fn read_slice<'a>(bytes: &'a [u8], pos: &mut usize, len: usize) -> Result<&'a [u8], String> {
    let end = pos
        .checked_add(len)
        .ok_or_else(|| "offset overflow in classfile".to_string())?;
    let slice = bytes
        .get(*pos..end)
        .ok_or_else(|| "unexpected EOF in classfile".to_string())?;
    *pos = end;
    Ok(slice)
}

fn read_u8(bytes: &[u8], pos: &mut usize) -> Result<u8, String> {
    Ok(read_slice(bytes, pos, 1)?[0])
}

fn read_u16(bytes: &[u8], pos: &mut usize) -> Result<u16, String> {
    let slice = read_slice(bytes, pos, 2)?;
    Ok(u16::from_be_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], pos: &mut usize) -> Result<u32, String> {
    let slice = read_slice(bytes, pos, 4)?;
    Ok(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn skip(bytes: &[u8], pos: &mut usize, len: usize) -> Result<(), String> {
    let _ = read_slice(bytes, pos, len)?;
    Ok(())
}

fn skip_attrs(bytes: &[u8], pos: &mut usize) -> Result<(), String> {
    let count = usize::from(read_u16(bytes, pos)?);
    for _ in 0..count {
        skip(bytes, pos, 2)?;
        let len = usize::try_from(read_u32(bytes, pos)?)
            .map_err(|_| "attribute length overflow".to_string())?;
        skip(bytes, pos, len)?;
    }
    Ok(())
}

struct MainCode<'a> {
    cp_end: usize,
    utf8s: Vec<Option<&'a [u8]>>,
    #[cfg(test)]
    this_class_index: u16,
    #[cfg(test)]
    class_name_indices: Vec<Option<u16>>,
    #[cfg(test)]
    name_and_types: Vec<Option<(u16, u16)>>,
    #[cfg(test)]
    invoke_dynamics: Vec<Option<(u16, u16)>>,
    code_attr_len_offset: usize,
    code_attr_end: usize,
    code_offset: usize,
    code_len: usize,
    after_code_offset: usize,
}

struct ParsedConstantPool<'a> {
    cp_end: usize,
    utf8s: Vec<Option<&'a [u8]>>,
    #[cfg(test)]
    class_name_indices: Vec<Option<u16>>,
    #[cfg(test)]
    name_and_types: Vec<Option<(u16, u16)>>,
    #[cfg(test)]
    invoke_dynamics: Vec<Option<(u16, u16)>>,
}

fn parse_constant_pool(bytes: &[u8]) -> Result<ParsedConstantPool<'_>, String> {
    if bytes.len() < 8 {
        return Err("truncated classfile header".to_string());
    }
    let mut pos = 8usize;
    let cp_count = usize::from(read_u16(bytes, &mut pos)?);
    if cp_count == 0 {
        return Err("constant_pool_count must be nonzero".to_string());
    }
    let mut utf8s: Vec<Option<&[u8]>> = vec![None; cp_count];
    #[cfg(test)]
    let mut class_name_indices: Vec<Option<u16>> = vec![None; cp_count];
    #[cfg(test)]
    let mut name_and_types: Vec<Option<(u16, u16)>> = vec![None; cp_count];
    #[cfg(test)]
    let mut invoke_dynamics: Vec<Option<(u16, u16)>> = vec![None; cp_count];
    let mut index = 1usize;
    while index < cp_count {
        let tag = read_u8(bytes, &mut pos)?;
        match tag {
            1 => {
                let len = usize::from(read_u16(bytes, &mut pos)?);
                let payload = read_slice(bytes, &mut pos, len)?;
                utf8s[index] = Some(payload);
            }
            3 | 4 | 9 | 10 | 11 | 17 => skip(bytes, &mut pos, 4)?,
            12 => {
                let name_idx = read_u16(bytes, &mut pos)?;
                let desc_idx = read_u16(bytes, &mut pos)?;
                #[cfg(test)]
                {
                    name_and_types[index] = Some((name_idx, desc_idx));
                }
                let _ = (name_idx, desc_idx);
            }
            18 => {
                let bsm_idx = read_u16(bytes, &mut pos)?;
                let nat_idx = read_u16(bytes, &mut pos)?;
                #[cfg(test)]
                {
                    invoke_dynamics[index] = Some((bsm_idx, nat_idx));
                }
                let _ = (bsm_idx, nat_idx);
            }
            5 | 6 => {
                skip(bytes, &mut pos, 8)?;
                index += 1;
            }
            7 => {
                let name_index = read_u16(bytes, &mut pos)?;
                #[cfg(test)]
                {
                    class_name_indices[index] = Some(name_index);
                }
                let _ = name_index;
            }
            8 | 16 | 19 | 20 => skip(bytes, &mut pos, 2)?,
            15 => skip(bytes, &mut pos, 3)?,
            _ => return Err(format!("unknown constant pool tag {tag} in classfile")),
        }
        index += 1;
    }
    if index != cp_count {
        return Err("constant pool wide entry overflowed constant_pool_count".to_string());
    }
    Ok(ParsedConstantPool {
        cp_end: pos,
        utf8s,
        #[cfg(test)]
        class_name_indices,
        #[cfg(test)]
        name_and_types,
        #[cfg(test)]
        invoke_dynamics,
    })
}

fn skip_to_methods(bytes: &[u8], cp_end: usize) -> Result<(usize, u16, usize), String> {
    let mut pos = cp_end;
    skip(bytes, &mut pos, 2)?; // access_flags
    let this_class_index = read_u16(bytes, &mut pos)?;
    skip(bytes, &mut pos, 2)?; // super_class
    let interfaces = usize::from(read_u16(bytes, &mut pos)?);
    let interfaces_bytes = interfaces
        .checked_mul(2)
        .ok_or_else(|| "interfaces count overflow".to_string())?;
    skip(bytes, &mut pos, interfaces_bytes)?;
    let fields = usize::from(read_u16(bytes, &mut pos)?);
    for _ in 0..fields {
        skip(bytes, &mut pos, 6)?;
        skip_attrs(bytes, &mut pos)?;
    }
    let methods = usize::from(read_u16(bytes, &mut pos)?);
    Ok((pos, this_class_index, methods))
}

fn find_main_code(bytes: &[u8]) -> Result<MainCode<'_>, String> {
    let ParsedConstantPool {
        cp_end,
        utf8s,
        #[cfg(test)]
        class_name_indices,
        #[cfg(test)]
        name_and_types,
        #[cfg(test)]
        invoke_dynamics,
    } = parse_constant_pool(bytes)?;
    let (mut pos, this_class_index, methods) = skip_to_methods(bytes, cp_end)?;
    let _ = this_class_index;
    for _ in 0..methods {
        skip(bytes, &mut pos, 2)?; // access_flags
        let name_index = usize::from(read_u16(bytes, &mut pos)?);
        let desc_index = usize::from(read_u16(bytes, &mut pos)?);
        let is_main = utf8s.get(name_index).copied().flatten() == Some(b"main")
            && utf8s.get(desc_index).copied().flatten() == Some(b"([Ljava/lang/String;)V");
        let attrs = usize::from(read_u16(bytes, &mut pos)?);
        for _ in 0..attrs {
            let attr_name = usize::from(read_u16(bytes, &mut pos)?);
            let attr_len_offset = pos;
            let attr_len = usize::try_from(read_u32(bytes, &mut pos)?)
                .map_err(|_| "attribute length overflow".to_string())?;
            let attr_end = pos
                .checked_add(attr_len)
                .filter(|&end| end <= bytes.len())
                .ok_or_else(|| "truncated method attribute in classfile".to_string())?;
            if is_main && utf8s.get(attr_name).copied().flatten() == Some(b"Code") {
                let attr_slice = &bytes[..attr_end];
                skip(attr_slice, &mut pos, 4)?; // max_stack, max_locals
                let code_len = usize::try_from(read_u32(attr_slice, &mut pos)?)
                    .map_err(|_| "code length overflow".to_string())?;
                let code_offset = pos;
                let after_code_offset = pos
                    .checked_add(code_len)
                    .filter(|&end| end <= attr_end)
                    .ok_or_else(|| "truncated Code attribute in classfile".to_string())?;
                return Ok(MainCode {
                    cp_end,
                    utf8s,
                    #[cfg(test)]
                    this_class_index,
                    #[cfg(test)]
                    class_name_indices,
                    #[cfg(test)]
                    name_and_types,
                    #[cfg(test)]
                    invoke_dynamics,
                    code_attr_len_offset: attr_len_offset,
                    code_attr_end: attr_end,
                    code_offset,
                    code_len,
                    after_code_offset,
                });
            }
            skip(bytes, &mut pos, attr_len)?;
        }
    }
    Err("classfile missing main Code attribute".to_string())
}

fn main_code_len(bytes: &[u8]) -> Result<usize, String> {
    Ok(find_main_code(bytes)?.code_len)
}

#[cfg(test)]
fn parse_bootstrap_arg_counts(
    bytes: &[u8],
    cp_end: usize,
    utf8s: &[Option<&[u8]>],
) -> Result<Option<Vec<usize>>, String> {
    let (mut pos, _, methods) = skip_to_methods(bytes, cp_end)?;
    for _ in 0..methods {
        skip(bytes, &mut pos, 6)?;
        skip_attrs(bytes, &mut pos)?;
    }
    let class_attrs = usize::from(read_u16(bytes, &mut pos)?);
    let mut bsm_counts: Option<Vec<usize>> = None;
    for _ in 0..class_attrs {
        let name_idx = usize::from(read_u16(bytes, &mut pos)?);
        let len = usize::try_from(read_u32(bytes, &mut pos)?)
            .map_err(|_| "class attribute length overflow".to_string())?;
        let payload = read_slice(bytes, &mut pos, len)?;
        if utf8s.get(name_idx).copied().flatten() == Some(b"BootstrapMethods") {
            if bsm_counts.is_some() {
                return Err("duplicate BootstrapMethods attribute".to_string());
            }
            let mut bpos = 0usize;
            let count = usize::from(read_u16(payload, &mut bpos)?);
            let mut args = Vec::with_capacity(count);
            for _ in 0..count {
                skip(payload, &mut bpos, 2)?; // bootstrap_method_ref
                let num_args = usize::from(read_u16(payload, &mut bpos)?);
                skip(payload, &mut bpos, num_args * 2)?;
                args.push(num_args);
            }
            if bpos != payload.len() {
                return Err("trailing bytes in BootstrapMethods attribute".to_string());
            }
            bsm_counts = Some(args);
        }
    }
    Ok(bsm_counts)
}

struct CodeSubAttr<'a> {
    name: Option<&'a [u8]>,
    len_offset: usize,
    payload_start: usize,
    payload_end: usize,
}

struct MainCodeAttrs<'a> {
    attrs_count_offset: usize,
    sub_attrs: Vec<CodeSubAttr<'a>>,
}

fn parse_main_code_attrs<'a>(
    bytes: &'a [u8],
    main: &MainCode<'a>,
) -> Result<MainCodeAttrs<'a>, String> {
    let code_attr = &bytes[..main.code_attr_end];
    let mut pos = main.after_code_offset;
    let ex_len = usize::from(read_u16(code_attr, &mut pos)?);
    let ex_bytes = ex_len
        .checked_mul(8)
        .ok_or_else(|| "exception table length overflow".to_string())?;
    skip(code_attr, &mut pos, ex_bytes)?;

    let attrs_count_offset = pos;
    let count = usize::from(read_u16(code_attr, &mut pos)?);
    let mut sub_attrs = Vec::with_capacity(count);
    for _ in 0..count {
        let name_idx = usize::from(read_u16(code_attr, &mut pos)?);
        let len_offset = pos;
        let len = usize::try_from(read_u32(code_attr, &mut pos)?)
            .map_err(|_| "Code sub-attribute length overflow".to_string())?;
        let payload_start = pos;
        skip(code_attr, &mut pos, len)?;
        let payload_end = pos;
        sub_attrs.push(CodeSubAttr {
            name: main.utf8s.get(name_idx).copied().flatten(),
            len_offset,
            payload_start,
            payload_end,
        });
    }
    if pos != main.code_attr_end {
        return Err("trailing bytes in main Code attribute".to_string());
    }
    Ok(MainCodeAttrs {
        attrs_count_offset,
        sub_attrs,
    })
}
