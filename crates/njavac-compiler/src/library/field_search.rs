//! The field that the JVM finds for a name and a descriptor (JVMS 25 §5.4.3.2).

use super::{FieldRecord, Supertype};

/// Whether one of `fields` has the name and the descriptor of `field`.
fn has(fields: &[FieldRecord], field: &FieldRecord) -> bool {
    let mut fields = fields.iter();
    fields.any(|it| it.name == field.name && it.descriptor == field.descriptor)
}

/// Whether the JVM finds a synthetic field of a class file instead of the declared field `field`,
/// for a reference that names the class at the start of `types`.
pub(crate) fn is_behind_synthetic(types: &[Supertype], field: &FieldRecord) -> bool {
    let mut searched = vec![false; types.len()];
    // The next type is the last one.
    let mut open = vec![0];
    while let Some(position) = open.pop() {
        if std::mem::replace(&mut searched[position], true) {
            continue;
        }
        let Supertype {
            record, parents, ..
        } = &types[position];
        if has(&record.synthetic_fields, field) {
            return true;
        }
        if has(record.fields(), field) {
            return false;
        }
        // The superinterfaces come first, in the order of the declaration.
        let is_interface = |it: &&usize| types[**it].record.is_interface();
        open.extend(parents.iter().filter(|it| !is_interface(it)));
        open.extend(parents.iter().rev().filter(is_interface));
    }
    false
}
