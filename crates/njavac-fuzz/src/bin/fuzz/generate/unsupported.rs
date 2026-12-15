use crate::model::{CaseKind, CmpOp, FExpr, FStmt, PrintArg, Prog, Ty, Val, ident};

pub(super) fn scheduled(index: u64) -> Option<Prog> {
    match index {
        7 => Some(Prog::new(
            ident(index),
            CaseKind::UnsupportedWhile,
            Vec::new(),
            Vec::new(),
        )),
        8 => Some(Prog::new(
            ident(index),
            CaseKind::UnsupportedBranchLocalDeclaration,
            vec![Ty::Int],
            vec![FStmt::braced_if(
                FExpr::Lit(Val::Bool(true)),
                vec![FStmt::Decl {
                    ty: Ty::Int,
                    local: 0,
                    init: Some(FExpr::Lit(Val::I(1))),
                }],
                None,
            )],
        )),
        9 => Some(Prog::new(
            ident(index),
            CaseKind::UnsupportedLiveStackBoolean,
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
        )),
        _ => None,
    }
}
