use crate::model::{BinOp, CaseKind, FExpr, FStmt, PrintArg, Prog, Ty, Val, ident};

/// Scheduled abrupt-runtime coverage for `IntegralZeroLiteral.java` and
/// `IntegralZeroLocal.java`.
pub(super) fn scheduled(index: u64) -> Option<Prog> {
    match index {
        4 => Some(literal(index)),
        5 => Some(local(index)),
        _ => None,
    }
}

fn literal(index: u64) -> Prog {
    let quotient = FExpr::Bin(
        BinOp::Div,
        Box::new(FExpr::Lit(Val::I(1))),
        Box::new(FExpr::Lit(Val::I(0))),
    );
    Prog {
        name: ident(index),
        kind: CaseKind::IntegralZeroLiteral,
        locals: vec![Ty::Int],
        body: vec![
            FStmt::Decl {
                ty: Ty::Int,
                local: 0,
                init: Some(quotient),
            },
            FStmt::Println(PrintArg::Expr(FExpr::Local(0))),
        ],
    }
}

fn local(index: u64) -> Prog {
    let zero = FExpr::Bin(
        BinOp::Sub,
        Box::new(FExpr::Lit(Val::I(1))),
        Box::new(FExpr::Lit(Val::I(1))),
    );
    let remainder = FExpr::Bin(BinOp::Rem, Box::new(FExpr::Local(0)), Box::new(zero));
    Prog {
        name: ident(index),
        kind: CaseKind::IntegralZeroLocal,
        locals: vec![Ty::Long, Ty::Long],
        body: vec![
            FStmt::Decl {
                ty: Ty::Long,
                local: 0,
                init: Some(FExpr::Lit(Val::L(9))),
            },
            FStmt::Decl {
                ty: Ty::Long,
                local: 1,
                init: Some(remainder),
            },
            FStmt::Println(PrintArg::Expr(FExpr::Local(1))),
        ],
    }
}
