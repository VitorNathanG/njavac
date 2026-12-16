use crate::model::{CaseKind, FExpr, FStmt, Prog, Ty, Val, ident};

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
        _ => None,
    }
}
