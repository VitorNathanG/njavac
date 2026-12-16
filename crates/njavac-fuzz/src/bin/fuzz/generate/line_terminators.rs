use crate::model::{BinOp, CaseKind, FExpr, FStmt, PrintArg, Prog, Ty, Val, ident};

/// Scheduled source-layout coverage for mixed `LF`, bare `CR`, and `CRLF` line
/// terminators across statements and single-line comments.
pub(super) fn scheduled(index: u64) -> Option<Prog> {
    if index != 3 {
        return None;
    }

    let sum = FExpr::Bin(
        BinOp::Add,
        Box::new(FExpr::Bin(
            BinOp::Add,
            Box::new(FExpr::Local(0, Ty::Int)),
            Box::new(FExpr::Local(1, Ty::Int)),
        )),
        Box::new(FExpr::Local(2, Ty::Int)),
    );
    Some(Prog::new(
        ident(index),
        CaseKind::MixedLineTerminators,
        vec![Ty::Int; 3],
        vec![
            FStmt::Decl {
                ty: Ty::Int,
                local: 0,
                init: Some(FExpr::Lit(Val::I(1))),
            },
            FStmt::Decl {
                ty: Ty::Int,
                local: 1,
                init: Some(FExpr::Lit(Val::I(2))),
            },
            FStmt::Decl {
                ty: Ty::Int,
                local: 2,
                init: Some(FExpr::Lit(Val::I(3))),
            },
            FStmt::Println(PrintArg::Expr(sum)),
        ],
    ))
}
