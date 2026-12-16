use crate::model::{CaseKind, CmpOp, FExpr, FStmt, PrintArg, Prog, Ty, Val, ident};

pub(super) fn scheduled(index: u64) -> Option<Prog> {
    if index != 9 {
        return None;
    }
    Some(Prog::new(
        ident(index),
        CaseKind::LiveStackBoolean,
        vec![Ty::Int, Ty::Int],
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
            FStmt::Println(PrintArg::Expr(FExpr::Cmp(
                CmpOp::Lt,
                Box::new(FExpr::Local(0, Ty::Int)),
                Box::new(FExpr::Local(1, Ty::Int)),
            ))),
        ],
    ))
}
