use crate::model::{BinOp, CaseKind, FExpr, FStmt, PrintArg, Prog, Ty, Val, ident};

/// Scheduled abrupt-runtime coverage for literal and local zero-divisor
/// division and remainder throwing `ArithmeticException`.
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
    Prog::new(
        ident(index),
        CaseKind::IntegralZeroLiteral,
        vec![Ty::Int],
        vec![
            FStmt::Decl {
                ty: Ty::Int,
                local: 0,
                init: Some(quotient),
            },
            FStmt::Println(PrintArg::Expr(FExpr::Local(0, Ty::Int))),
        ],
    )
}

fn local(index: u64) -> Prog {
    let zero = FExpr::Bin(
        BinOp::Sub,
        Box::new(FExpr::Lit(Val::I(1))),
        Box::new(FExpr::Lit(Val::I(1))),
    );
    let remainder = FExpr::Bin(
        BinOp::Rem,
        Box::new(FExpr::Local(0, Ty::Long)),
        Box::new(zero),
    );
    Prog::new(
        ident(index),
        CaseKind::IntegralZeroLocal,
        vec![Ty::Long, Ty::Long],
        vec![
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
            FStmt::Println(PrintArg::Expr(FExpr::Local(1, Ty::Long))),
        ],
    )
}
