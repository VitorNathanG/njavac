use crate::model::{BinOp, CaseKind, CmpOp, FExpr, FStmt, PrintArg, Prog, Ty, Val, ident};

const CATEGORY_2_PADS: usize = 127;
const NARROW_SELF_ADDS: usize = 2500;
const FAT_SELF_ADDS: usize = 2600;

pub(super) fn scheduled(index: u64) -> Option<Prog> {
    match index {
        0 => Some(conditional_narrow(index)),
        1 => Some(conditional_fat(index)),
        2 => Some(goto_fat(index)),
        _ => None,
    }
}

fn push_decl(locals: &mut Vec<Ty>, body: &mut Vec<FStmt>, ty: Ty, init: Option<FExpr>) -> usize {
    let local = locals.len();
    locals.push(ty);
    body.push(FStmt::Decl { ty, local, init });
    local
}

fn wide_local_prefix(initial_x: i32) -> (Vec<Ty>, Vec<FStmt>, usize) {
    let mut locals = Vec::with_capacity(CATEGORY_2_PADS + 4);
    let mut body = Vec::with_capacity(CATEGORY_2_PADS + 8);
    for _ in 0..CATEGORY_2_PADS {
        push_decl(&mut locals, &mut body, Ty::Long, None);
    }
    push_decl(&mut locals, &mut body, Ty::Int, None);
    let x = push_decl(
        &mut locals,
        &mut body,
        Ty::Int,
        Some(FExpr::Lit(Val::I(initial_x))),
    );
    (locals, body, x)
}

/// `x` starts at JVM slot 256 so repeated self-adds quickly span below or
/// safely above the 32,767-byte narrow branch range without coupling to exact
/// single-byte instruction offsets.
fn self_adds(x: usize, count: usize) -> Vec<FStmt> {
    (0..count)
        .map(|_| FStmt::Compound {
            local: x,
            op: BinOp::Add,
            value: FExpr::Local(x, Ty::Int),
        })
        .collect()
}

fn int_positive(local: usize) -> FExpr {
    FExpr::Cmp(
        CmpOp::Gt,
        Box::new(FExpr::Local(local, Ty::Int)),
        Box::new(FExpr::Lit(Val::I(0))),
    )
}

fn negate_x(x: usize) -> FStmt {
    FStmt::Assign {
        local: x,
        value: FExpr::Neg(Box::new(FExpr::Local(x, Ty::Int))),
    }
}

fn finish(index: u64, kind: CaseKind, locals: Vec<Ty>, body: Vec<FStmt>) -> Prog {
    Prog::new(ident(index), kind, locals, body)
}

fn conditional_narrow(index: u64) -> Prog {
    // `x = -1` ensures the narrow conditional jump over the padded arm is taken at runtime.
    let (locals, mut body, x) = wide_local_prefix(-1);
    let mut then_b = self_adds(x, NARROW_SELF_ADDS);
    then_b.push(negate_x(x));
    body.push(FStmt::braced_if(int_positive(x), then_b, None));
    body.push(FStmt::Println(PrintArg::Expr(FExpr::Local(x, Ty::Int))));
    finish(index, CaseKind::LongConditionalNarrow, locals, body)
}

fn conditional_fat(index: u64) -> Prog {
    // `x = -1` takes the fat conditional jump (>32,767 bytes) while `v1 = 5`
    // exercises a fallthrough conditional and live-stack boolean print in fat mode.
    let (mut locals, mut body, x) = wide_local_prefix(-1);
    let v1 = push_decl(&mut locals, &mut body, Ty::Int, Some(FExpr::Lit(Val::I(5))));

    let mut then_b = self_adds(x, FAT_SELF_ADDS);
    then_b.push(negate_x(x));
    body.push(FStmt::braced_if(int_positive(x), then_b, None));

    body.push(FStmt::braced_if(
        int_positive(v1),
        vec![FStmt::IncDec {
            local: v1,
            prefix: false,
            inc: true,
        }],
        None,
    ));
    body.push(FStmt::Println(PrintArg::Expr(FExpr::Local(x, Ty::Int))));
    body.push(FStmt::Println(PrintArg::Expr(FExpr::Local(v1, Ty::Int))));
    body.push(FStmt::Println(PrintArg::Expr(int_positive(v1))));
    finish(index, CaseKind::LongConditionalFat, locals, body)
}

fn goto_fat(index: u64) -> Prog {
    // `x = 1` enters `then` and takes the fat skip-else `goto_w` over the padded else arm.
    let (locals, mut body, x) = wide_local_prefix(1);
    let then_b = vec![FStmt::IncDec {
        local: x,
        prefix: false,
        inc: true,
    }];
    let mut else_b = self_adds(x, FAT_SELF_ADDS);
    else_b.push(negate_x(x));
    body.push(FStmt::braced_if(int_positive(x), then_b, Some(else_b)));
    body.push(FStmt::Println(PrintArg::Expr(FExpr::Local(x, Ty::Int))));
    finish(index, CaseKind::LongGotoFat, locals, body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::render;
    use crate::verify::main_code_len;

    fn local_slot(locals: &[Ty], local: usize) -> usize {
        1 + locals[..local]
            .iter()
            .map(|ty| usize::from(matches!(ty, Ty::Long | Ty::Double)) + 1)
            .sum::<usize>()
    }

    #[test]
    fn long_branch_scenarios_compile_across_narrow_and_fat_ranges() {
        let narrow = scheduled(0).unwrap();
        let conditional_fat = scheduled(1).unwrap();
        let goto_fat = scheduled(2).unwrap();
        let x = CATEGORY_2_PADS + 1;
        for prog in [&narrow, &conditional_fat, &goto_fat] {
            assert_eq!(local_slot(&prog.locals, x), 256);
        }

        let narrow_code_len =
            main_code_len(&njavac::compile(&render(&narrow), &narrow.name.source_arg).unwrap())
                .unwrap();
        let cond_fat_code_len = main_code_len(
            &njavac::compile(&render(&conditional_fat), &conditional_fat.name.source_arg).unwrap(),
        )
        .unwrap();
        let goto_fat_code_len =
            main_code_len(&njavac::compile(&render(&goto_fat), &goto_fat.name.source_arg).unwrap())
                .unwrap();
        assert!((32_000..=i16::MAX as usize).contains(&narrow_code_len));
        assert!((33_000..=usize::from(u16::MAX)).contains(&cond_fat_code_len));
        assert!((33_000..=usize::from(u16::MAX)).contains(&goto_fat_code_len));
    }
}
