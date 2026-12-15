#[cfg(test)]
use crate::model::FExprKind;
use crate::model::{
    CaseKind, FExpr, FStmt, PrintArg, Prog, RandomBoundaryFamily, SpecialLayout, Ty, Val, ident,
};

use super::{Gen, Rng};

const SELECTOR_MASK: u64 = (1 << 15) - 1;
const MUTF8_MIN: usize = 65_000;
const MUTF8_MAX: usize = 65_500;
const SOURCE_LINE_MIN: u16 = 65_000;
const SOURCE_LINE_MAX: u16 = 65_535;
const CODE_MIN: usize = 65_280;
const CODE_MAX: usize = 65_535;
const OBSERVER_OUTPUT_LIMIT: usize = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BoundaryKind {
    WideLocal,
    LdcWidth,
    ModifiedUtf8,
    SourceLine,
    CodeLength,
}

pub(super) fn select(rng: &mut Rng) -> Option<BoundaryKind> {
    match rng.next_u64() & SELECTOR_MASK {
        0..=31 => Some(BoundaryKind::WideLocal),
        32..=47 => Some(BoundaryKind::LdcWidth),
        48..=49 => Some(BoundaryKind::ModifiedUtf8),
        50..=51 => Some(BoundaryKind::SourceLine),
        52..=53 => Some(BoundaryKind::CodeLength),
        _ => None,
    }
}

pub(super) fn generate(kind: BoundaryKind, rng: &mut Rng, index: u64) -> Prog {
    match kind {
        BoundaryKind::WideLocal => {
            let target = *rng.pick(&[
                Ty::Int,
                Ty::Long,
                Ty::Float,
                Ty::Double,
                Ty::Boolean,
                Ty::Char,
                Ty::Byte,
                Ty::Short,
            ]);
            wide_local(rng, index, target)
        }
        BoundaryKind::LdcWidth => ldc_width(rng, index),
        BoundaryKind::ModifiedUtf8 => {
            let payload_len = MUTF8_MIN + rng.below(MUTF8_MAX - MUTF8_MIN + 1);
            modified_utf8(rng, index, payload_len)
        }
        BoundaryKind::SourceLine => {
            let executable_line = SOURCE_LINE_MIN
                + rng.below(usize::from(SOURCE_LINE_MAX - SOURCE_LINE_MIN + 1)) as u16;
            source_line(index, executable_line)
        }
        BoundaryKind::CodeLength => {
            let reduction = 3 * rng.below((CODE_MAX - CODE_MIN) / 3 + 1);
            code_length(rng, index, CODE_MAX - reduction)
        }
    }
}

impl Gen {
    pub(super) fn gen_random_or_boundary_local(&mut self, index: u64) -> Prog {
        match select(&mut self.rng) {
            Some(kind) => generate(kind, &mut self.rng, index),
            None => self.gen_ordinary_prog_local(index, None),
        }
    }
}

fn local_slot(locals: &[Ty], local: usize) -> u16 {
    1 + locals[..local]
        .iter()
        .map(|ty| ty.slot_width())
        .sum::<u16>()
}

fn push_decl(locals: &mut Vec<Ty>, body: &mut Vec<FStmt>, ty: Ty, init: Option<FExpr>) -> usize {
    let local = locals.len();
    locals.push(ty);
    body.push(FStmt::Decl { ty, local, init });
    local
}

fn initial_value(ty: Ty) -> FExpr {
    FExpr::Lit(match ty {
        Ty::Int => Val::I(6),
        Ty::Long => Val::L(6),
        Ty::Float => Val::F(6.25f32.to_bits()),
        Ty::Double => Val::D(6.25f64.to_bits()),
        Ty::Boolean => Val::Bool(true),
        Ty::Char => Val::C(u16::from(b'Q')),
        Ty::Byte => Val::I(7),
        Ty::Short => Val::I(8),
    })
}

fn wide_local(rng: &mut Rng, index: u64, target_ty: Ty) -> Prog {
    let mut locals = Vec::new();
    let mut body = Vec::new();
    let mut remaining = 254u16;
    while remaining > 0 {
        let candidates: Vec<Ty> = [
            Ty::Int,
            Ty::Long,
            Ty::Float,
            Ty::Double,
            Ty::Boolean,
            Ty::Char,
            Ty::Byte,
            Ty::Short,
        ]
        .into_iter()
        .filter(|ty| ty.slot_width() <= remaining)
        .collect();
        let ty = *rng.pick(&candidates);
        remaining -= ty.slot_width();
        push_decl(&mut locals, &mut body, ty, None);
    }

    let control = push_decl(&mut locals, &mut body, Ty::Int, Some(FExpr::Lit(Val::I(1))));
    let target = push_decl(
        &mut locals,
        &mut body,
        target_ty,
        Some(initial_value(target_ty)),
    );
    assert_eq!(local_slot(&locals, control), 255);
    assert_eq!(local_slot(&locals, target), 256);
    body.push(FStmt::Println(PrintArg::Expr(FExpr::Local(
        control,
        Ty::Int,
    ))));
    body.push(FStmt::Println(PrintArg::Expr(FExpr::Local(
        target, target_ty,
    ))));

    let mut prog = Prog::new(ident(index), CaseKind::Random, locals, body);
    prog.random_boundary = Some(RandomBoundaryFamily::WideLocal { target: target_ty });
    prog
}

fn pool_constant(ty: Ty, serial: usize) -> FExpr {
    FExpr::Lit(match ty {
        Ty::Int => Val::I(100_000 + serial as i32),
        Ty::Float => Val::F((20_000.25f32 + serial as f32).to_bits()),
        Ty::Long => Val::L(10_000_000_000 + serial as i64),
        Ty::Double => Val::D((20_000.25f64 + serial as f64).to_bits()),
        _ => panic!("non-pool primitive in ldc-width family"),
    })
}

fn ldc_width(rng: &mut Rng, index: u64) -> Prog {
    // The implicit constructor occupies indices 1..=6. Fill 7..=254, then
    // place single-word probes at 255 and 256.
    let mut next_pool_index = 7u16;
    let mut serial = 0usize;
    let mut locals = Vec::new();
    let mut body = Vec::new();
    while next_pool_index < 255 {
        let remaining = 255 - next_pool_index;
        let candidates: Vec<Ty> = [Ty::Int, Ty::Float, Ty::Long, Ty::Double]
            .into_iter()
            .filter(|ty| ty.slot_width() <= remaining)
            .collect();
        let ty = *rng.pick(&candidates);
        push_decl(&mut locals, &mut body, ty, Some(pool_constant(ty, serial)));
        next_pool_index += ty.slot_width();
        serial += 1;
    }
    assert_eq!(next_pool_index, 255);

    let narrow_probe = push_decl(
        &mut locals,
        &mut body,
        Ty::Int,
        Some(FExpr::Lit(Val::I(1_000_000))),
    );
    next_pool_index += 1;
    assert_eq!(next_pool_index, 256);
    let wide_probe = push_decl(
        &mut locals,
        &mut body,
        Ty::Float,
        Some(FExpr::Lit(Val::F(123_456.25f32.to_bits()))),
    );
    next_pool_index += 1;
    assert_eq!(next_pool_index, 257);
    body.push(FStmt::Println(PrintArg::Expr(FExpr::Local(
        narrow_probe,
        Ty::Int,
    ))));
    body.push(FStmt::Println(PrintArg::Expr(FExpr::Local(
        wide_probe,
        Ty::Float,
    ))));

    assert_eq!(locals.iter().map(|ty| ty.slot_width()).sum::<u16>(), 250);
    let mut prog = Prog::new(ident(index), CaseKind::Random, locals, body);
    prog.random_boundary = Some(RandomBoundaryFamily::LdcWidth);
    prog
}

pub(super) fn modified_utf8_len(value: &str) -> usize {
    value
        .encode_utf16()
        .map(|unit| match unit {
            0 => 2,
            1..=0x7f => 1,
            0x80..=0x7ff => 2,
            _ => 3,
        })
        .sum()
}

fn modified_utf8(rng: &mut Rng, index: u64, payload_len: usize) -> Prog {
    assert!((MUTF8_MIN..=MUTF8_MAX).contains(&payload_len));
    let alphabet = [('A', 1usize), ('\0', 2), ('\u{0080}', 2), ('\u{0800}', 3)];
    let mut decoded = String::with_capacity(payload_len / 2);
    for (ch, _) in alphabet {
        decoded.push(ch);
    }
    let mut remaining = payload_len - 8;
    while remaining > 0 {
        let candidates: Vec<(char, usize)> = alphabet
            .into_iter()
            .filter(|(_, width)| *width <= remaining)
            .collect();
        let &(ch, width) = rng.pick(&candidates);
        decoded.push(ch);
        remaining -= width;
    }
    assert_eq!(modified_utf8_len(&decoded), payload_len);
    assert!(decoded.len() + 1 < OBSERVER_OUTPUT_LIMIT);

    let mut prog = Prog::new(
        ident(index),
        CaseKind::Random,
        Vec::new(),
        vec![FStmt::Println(PrintArg::string(decoded))],
    );
    prog.random_boundary = Some(RandomBoundaryFamily::ModifiedUtf8 {
        payload_len: payload_len as u16,
    });
    prog
}

fn source_line(index: u64, executable_line: u16) -> Prog {
    assert!((SOURCE_LINE_MIN..=SOURCE_LINE_MAX).contains(&executable_line));
    let mut prog = Prog::new(
        ident(index),
        CaseKind::Random,
        Vec::new(),
        vec![FStmt::Println(PrintArg::Expr(FExpr::Lit(Val::I(1))))],
    );
    prog.layout.special = SpecialLayout::NearLineLimit { executable_line };
    prog.random_boundary = Some(RandomBoundaryFamily::SourceLine { executable_line });
    prog
}

fn code_length(rng: &mut Rng, index: u64, predicted_len: usize) -> Prog {
    assert!((CODE_MIN..=CODE_MAX).contains(&predicted_len));
    assert_eq!((predicted_len - 12) % 3, 0);
    let increments = (predicted_len - 12) / 3;
    let prefix = rng.boolean();
    let inc = rng.boolean();
    let mut body = Vec::with_capacity(increments + 4);
    body.push(FStmt::Decl {
        ty: Ty::Int,
        local: 0,
        init: Some(FExpr::Lit(Val::I(0))),
    });
    body.extend((0..increments).map(|_| FStmt::IncDec {
        local: 0,
        prefix,
        inc,
    }));
    body.push(FStmt::Assign {
        local: 0,
        value: FExpr::Local(0, Ty::Int),
    });
    body.push(FStmt::Println(PrintArg::Expr(FExpr::Local(0, Ty::Int))));
    assert_eq!(12 + 3 * increments, predicted_len);

    let mut prog = Prog::new(ident(index), CaseKind::Random, vec![Ty::Int], body);
    prog.layout.special = SpecialLayout::PackedCode;
    prog.random_boundary = Some(RandomBoundaryFamily::CodeLength {
        predicted_len: predicted_len as u16,
    });
    prog
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::render::{java_line_count, java_line_terminator_count, render};

    const CENSUS_SEED: u64 = 12_826_305_803_857_784_721;

    #[test]
    fn fixed_census_selector_distribution_is_stable() {
        let mut master = Rng::new(CENSUS_SEED);
        let mut counts = [0usize; 6];
        for _ in 0..100_000 {
            let mut case = Rng::new(master.next_u64());
            let slot = match select(&mut case) {
                None => 0,
                Some(BoundaryKind::WideLocal) => 1,
                Some(BoundaryKind::LdcWidth) => 2,
                Some(BoundaryKind::ModifiedUtf8) => 3,
                Some(BoundaryKind::SourceLine) => 4,
                Some(BoundaryKind::CodeLength) => 5,
            };
            counts[slot] += 1;
        }
        assert_eq!(counts, [99_826, 102, 54, 5, 6, 7]);
    }

    #[test]
    fn every_primitive_target_starts_at_wide_slot_256() {
        for (seed, target) in [
            Ty::Int,
            Ty::Long,
            Ty::Float,
            Ty::Double,
            Ty::Boolean,
            Ty::Char,
            Ty::Byte,
            Ty::Short,
        ]
        .into_iter()
        .enumerate()
        {
            let prog = wide_local(&mut Rng::new(seed as u64), seed as u64, target);
            let control = prog.locals.len() - 2;
            let wide = prog.locals.len() - 1;
            assert_eq!(local_slot(&prog.locals, control), 255);
            assert_eq!(local_slot(&prog.locals, wide), 256);
            assert_eq!(prog.locals[wide], target);
            assert!(matches!(
                prog.body[control],
                FStmt::Decl { init: Some(_), .. }
            ));
            assert!(matches!(prog.body[wide], FStmt::Decl { init: Some(_), .. }));
        }
    }

    #[test]
    fn ldc_family_has_unique_pool_values_and_crosses_256() {
        let prog = ldc_width(&mut Rng::new(0x243F_6A88_85A3_08D3), 0);
        let declarations = &prog.body[..prog.locals.len()];
        let mut keys = HashSet::new();
        let mut cursor = 7u16;
        for (position, stmt) in declarations.iter().enumerate() {
            let FStmt::Decl {
                ty,
                init: Some(init),
                ..
            } = stmt
            else {
                panic!("ldc family declaration lost its literal initializer");
            };
            let FExprKind::Lit(value) = init.kind() else {
                panic!("ldc family declaration lost its literal initializer");
            };
            let key = match value {
                Val::I(value) => format!("I:{value}"),
                Val::L(value) => format!("J:{value}"),
                Val::F(bits) => format!("F:{bits}"),
                Val::D(bits) => format!("D:{bits}"),
                _ => panic!("ldc family gained a non-pool literal"),
            };
            assert!(keys.insert(key));
            if position == declarations.len() - 2 {
                assert_eq!(cursor, 255);
            }
            if position == declarations.len() - 1 {
                assert_eq!(cursor, 256);
            }
            cursor += ty.slot_width();
        }
        assert_eq!(cursor, 257);
        assert!((126..=250).contains(&declarations.len()));
        assert_eq!(
            prog.locals.iter().map(|ty| ty.slot_width()).sum::<u16>(),
            250
        );
    }

    #[test]
    fn modified_utf8_family_hits_conservative_endpoints() {
        for payload_len in [MUTF8_MIN, MUTF8_MAX] {
            let prog = modified_utf8(&mut Rng::new(payload_len as u64), 0, payload_len);
            let FStmt::Println(PrintArg::Str(string)) = &prog.body[0] else {
                panic!("modified UTF-8 family lost its string print");
            };
            let decoded = string.literal.decoded();
            assert_eq!(modified_utf8_len(decoded), payload_len);
            for ch in ['A', '\0', '\u{0080}', '\u{0800}'] {
                assert!(decoded.contains(ch));
            }
            assert!(decoded.as_bytes().len() + 1 < OBSERVER_OUTPUT_LIMIT);
            assert!(render(&prog).is_ascii());
        }
    }

    #[test]
    fn source_line_family_hits_both_actual_limits_without_trailing_terminator() {
        for executable_line in [SOURCE_LINE_MIN, SOURCE_LINE_MAX] {
            let source = render(&source_line(0, executable_line));
            assert_eq!(java_line_count(&source), usize::from(executable_line));
            assert_eq!(
                java_line_terminator_count(&source),
                usize::from(executable_line - 1)
            );
            assert!(!matches!(source.as_bytes().last(), Some(b'\r' | b'\n')));
        }
    }

    #[test]
    fn code_family_arithmetic_hits_both_endpoints() {
        for predicted_len in [CODE_MIN, CODE_MAX] {
            let prog = code_length(&mut Rng::new(predicted_len as u64), 0, predicted_len);
            let increments = (predicted_len - 12) / 3;
            assert_eq!(prog.body.len(), increments + 3);
            assert!(
                prog.body[1..=increments]
                    .iter()
                    .all(|stmt| matches!(stmt, FStmt::IncDec { local: 0, .. }))
            );
            assert_eq!(12 + 3 * increments, predicted_len);
            assert!(matches!(prog.layout.special, SpecialLayout::PackedCode));
            assert!(render(&prog).len() < 200_000);
        }
    }
}
