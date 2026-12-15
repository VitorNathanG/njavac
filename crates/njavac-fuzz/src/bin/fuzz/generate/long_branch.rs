#[cfg(test)]
use crate::model::FExprKind;
use crate::model::{BinOp, CaseKind, CmpOp, FExpr, FStmt, LogOp, PrintArg, Prog, Ty, Val, ident};

const CATEGORY_2_PADS: usize = 127;
const SELF_ADDS: usize = 2519;
#[cfg(test)]
const WIDE_SELF_ADD_BYTES: usize = 13;
#[cfg(test)]
const NARROW_BOUNDARY_TAIL_BYTES: usize = 20;
#[cfg(test)]
const FAT_TRIGGER_TAIL_BYTES: usize = 21;

pub(super) fn scheduled(index: u64) -> Option<Prog> {
    match index {
        0 => Some(conditional_boundary(index)),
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

fn wide_local_prefix() -> (Vec<Ty>, Vec<FStmt>, usize) {
    let mut locals = Vec::with_capacity(CATEGORY_2_PADS + 4);
    let mut body = Vec::with_capacity(CATEGORY_2_PADS + 8);
    for _ in 0..CATEGORY_2_PADS {
        push_decl(&mut locals, &mut body, Ty::Long, None);
    }
    push_decl(&mut locals, &mut body, Ty::Int, None);
    let x = push_decl(&mut locals, &mut body, Ty::Int, Some(FExpr::Lit(Val::I(1))));
    (locals, body, x)
}

/// `x` begins at JVM slot 256. Each self-add is two wide loads, `iadd`, and a
/// wide store: 13 code bytes. The count contributes 32,747 bytes, while the
/// scenario tails select compacted branch offsets +32,767 and +32,768. The
/// matching exact fixtures are `LongBranchBoundary`, `LongBranchFat`, and
/// `LongGotoFat`.
fn self_adds(x: usize) -> Vec<FStmt> {
    (0..SELF_ADDS)
        .map(|_| FStmt::Compound {
            local: x,
            op: BinOp::Add,
            value: FExpr::Local(x, Ty::Int),
        })
        .collect()
}

fn x_positive(x: usize) -> FExpr {
    FExpr::Cmp(
        CmpOp::Gt,
        Box::new(FExpr::Local(x, Ty::Int)),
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

fn conditional_boundary(index: u64) -> Prog {
    let (locals, mut body, x) = wide_local_prefix();
    let mut then_b = self_adds(x);
    then_b.push(FStmt::Assign {
        local: x,
        value: FExpr::Local(x, Ty::Int),
    });
    then_b.push(negate_x(x));
    body.push(FStmt::braced_if(x_positive(x), then_b, None));
    body.push(FStmt::Println(PrintArg::Expr(FExpr::Local(x, Ty::Int))));
    finish(index, CaseKind::LongConditionalBoundary, locals, body)
}

fn conditional_fat(index: u64) -> Prog {
    let (mut locals, mut body, x) = wide_local_prefix();
    let v1 = push_decl(&mut locals, &mut body, Ty::Int, Some(FExpr::Lit(Val::I(5))));
    let vb = push_decl(
        &mut locals,
        &mut body,
        Ty::Int,
        Some(FExpr::Cast(Ty::Byte, Box::new(FExpr::Local(v1, Ty::Int)))),
    );

    let mut then_b = self_adds(x);
    then_b.push(negate_x(x));
    then_b.push(negate_x(x));
    body.push(FStmt::braced_if(x_positive(x), then_b, None));

    let comparison = FExpr::Paren(Box::new(FExpr::Cmp(
        CmpOp::Gt,
        Box::new(FExpr::Local(vb, Ty::Int)),
        Box::new(FExpr::Lit(Val::I(32766))),
    )));
    let inner = FExpr::Paren(Box::new(FExpr::Logic(
        LogOp::Or,
        Box::new(comparison),
        Box::new(FExpr::Lit(Val::Bool(false))),
    )));
    let cond = FExpr::Logic(
        LogOp::Or,
        Box::new(FExpr::Not(Box::new(inner))),
        Box::new(FExpr::Lit(Val::Bool(false))),
    );
    body.push(FStmt::braced_if(
        cond,
        vec![FStmt::IncDec {
            local: v1,
            prefix: false,
            inc: true,
        }],
        None,
    ));
    body.push(FStmt::IncDec {
        local: v1,
        prefix: false,
        inc: true,
    });
    body.push(FStmt::Println(PrintArg::Expr(FExpr::Local(x, Ty::Int))));
    body.push(FStmt::Println(PrintArg::Expr(FExpr::Local(v1, Ty::Int))));
    finish(index, CaseKind::LongConditionalFat, locals, body)
}

fn goto_fat(index: u64) -> Prog {
    let (locals, mut body, x) = wide_local_prefix();
    let then_b = vec![FStmt::IncDec {
        local: x,
        prefix: false,
        inc: true,
    }];
    let mut else_b = self_adds(x);
    else_b.push(negate_x(x));
    else_b.push(negate_x(x));
    body.push(FStmt::braced_if(x_positive(x), then_b, Some(else_b)));
    body.push(FStmt::Println(PrintArg::Expr(FExpr::Local(x, Ty::Int))));
    finish(index, CaseKind::LongGotoFat, locals, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local_slot(locals: &[Ty], local: usize) -> usize {
        1 + locals[..local]
            .iter()
            .map(|ty| usize::from(matches!(ty, Ty::Long | Ty::Double)) + 1)
            .sum::<usize>()
    }

    fn assert_self_adds(stmts: &[FStmt], x: usize) {
        assert_eq!(stmts.len(), SELF_ADDS);
        assert!(stmts.iter().all(|stmt| {
            let FStmt::Compound {
                local,
                op: BinOp::Add,
                value,
            } = stmt
            else {
                return false;
            };
            *local == x && matches!(value.kind(), FExprKind::Local(value, Ty::Int) if *value == x)
        }));
    }

    fn assert_negate(stmt: &FStmt, x: usize) {
        let FStmt::Assign { local, value } = stmt else {
            panic!("expected assignment");
        };
        let FExprKind::Neg(value) = value.kind() else {
            panic!("expected negation");
        };
        assert_eq!(*local, x);
        assert!(matches!(value.kind(), FExprKind::Local(value, Ty::Int) if *value == x));
    }

    #[test]
    fn pins_branch_distance_arithmetic() {
        let repeated = SELF_ADDS * WIDE_SELF_ADD_BYTES;
        assert_eq!(repeated + NARROW_BOUNDARY_TAIL_BYTES, i16::MAX as usize);
        assert_eq!(repeated + FAT_TRIGGER_TAIL_BYTES, i16::MAX as usize + 1);

        let boundary = scheduled(0).unwrap();
        let x = CATEGORY_2_PADS + 1;
        assert_eq!(
            boundary.locals[..CATEGORY_2_PADS],
            [Ty::Long; CATEGORY_2_PADS]
        );
        assert_eq!(boundary.locals[CATEGORY_2_PADS..], [Ty::Int, Ty::Int]);
        assert_eq!(local_slot(&boundary.locals, x), 256);
        let FStmt::If(if_stmt) = &boundary.body[CATEGORY_2_PADS + 2] else {
            panic!("long conditional boundary lost its padding branch");
        };
        let then_b = if_stmt.then_arm().statements();
        assert_eq!(then_b.len(), SELF_ADDS + 2);
        assert_self_adds(&then_b[..SELF_ADDS], x);
        let FStmt::Assign { local, value } = &then_b[SELF_ADDS] else {
            panic!("long conditional boundary lost its self assignment");
        };
        assert_eq!(*local, x);
        assert!(matches!(value.kind(), FExprKind::Local(value, Ty::Int) if *value == x));
        assert_negate(&then_b[SELF_ADDS + 1], x);

        let conditional_fat = scheduled(1).unwrap();
        let FStmt::If(if_stmt) = &conditional_fat.body[CATEGORY_2_PADS + 4] else {
            panic!("long conditional fat case lost its padding branch");
        };
        let then_b = if_stmt.then_arm().statements();
        assert_eq!(then_b.len(), SELF_ADDS + 2);
        assert_self_adds(&then_b[..SELF_ADDS], x);
        assert_negate(&then_b[SELF_ADDS], x);
        assert_negate(&then_b[SELF_ADDS + 1], x);

        let goto_fat = scheduled(2).unwrap();
        let FStmt::If(if_stmt) = &goto_fat.body[CATEGORY_2_PADS + 2] else {
            panic!("long goto fat case lost its padding branch");
        };
        let Some(else_arm) = if_stmt.else_arm() else {
            panic!("long goto fat case lost its else arm");
        };
        let else_b = else_arm.statements();
        assert_eq!(else_b.len(), SELF_ADDS + 2);
        assert_self_adds(&else_b[..SELF_ADDS], x);
        assert_negate(&else_b[SELF_ADDS], x);
        assert_negate(&else_b[SELF_ADDS + 1], x);
    }
}
