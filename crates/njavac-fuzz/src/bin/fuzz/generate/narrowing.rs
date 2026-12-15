use crate::model::{BinOp, CaseKind, FExpr, FStmt, Prog, Ty, Val, ident};

/// Scheduled exact-diagnostic coverage for folded implicit narrowing beyond the
/// `byte` range. Compiler tests pin the sibling `byte`, `short`, and `char` edges.
pub(super) fn scheduled(index: u64) -> Option<Prog> {
    (index == 6).then(|| {
        Prog::new(
            ident(index),
            CaseKind::ImplicitNarrowingRange,
            vec![Ty::Byte],
            vec![FStmt::Decl {
                ty: Ty::Byte,
                local: 0,
                init: Some(FExpr::Bin(
                    BinOp::Add,
                    Box::new(FExpr::Lit(Val::I(64))),
                    Box::new(FExpr::Lit(Val::I(64))),
                )),
            }],
        )
    })
}
