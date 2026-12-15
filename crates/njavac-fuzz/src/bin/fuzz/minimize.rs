use std::path::{Path, PathBuf};

use crate::Config;
use crate::generate::{Gen, Rng};
use crate::javac::{JavacOutcome, derive_java, reset_dir, run_javac_one};
use crate::model::{FExpr, FExprKind, FStmt, Ident, IfArm, IfStmt, PrintArg, Prog};
use crate::oracle::{njavac_compile, selftest_outcome_capture};
use crate::render::render;
use crate::validate::validate;
use njavac_observe::{ObserveWorker, observer_src_path};

pub(super) struct MinHarness {
    javac: String,
    dir: PathBuf,
    spawns: u32,
    cap: u32,
}

struct AcceptedCompilation {
    name: Ident,
    source: String,
    reference: Vec<u8>,
    candidate: Vec<u8>,
}

impl MinHarness {
    pub(super) fn new(javac: &str, seed: u64) -> Result<Self, String> {
        let dir = std::env::temp_dir().join(format!("njavac-fuzz-min-{seed}"));
        reset_dir(&dir).map_err(|error| error.to_string())?;
        Ok(MinHarness {
            javac: javac.to_string(),
            dir,
            spawns: 0,
            cap: 800,
        })
    }

    /// Compile a program with both compilers under its own fixed name.
    fn compile_accepted(&mut self, prog: &Prog) -> Result<Option<AcceptedCompilation>, String> {
        validate(prog).map_err(|error| format!("generator model validation failure: {error}"))?;
        let source = render(prog);
        let out = self.dir.join("out");
        reset_dir(&out).map_err(|error| error.to_string())?;
        let srcfile = self.dir.join(&prog.name.java_file);
        std::fs::write(&srcfile, &source).map_err(|error| {
            format!(
                "cannot write minimizer source {}: {error}",
                srcfile.display()
            )
        })?;
        self.spawns += 1;
        match run_javac_one(&self.javac, &out, &srcfile) {
            JavacOutcome::Accepted(()) => {}
            JavacOutcome::Rejected(()) => return Ok(None),
            JavacOutcome::InfrastructureFailure { error, .. } => return Err(error.to_string()),
        }
        let class_path = out.join(format!("{}.class", prog.name.class));
        let reference = std::fs::read(&class_path).map_err(|error| {
            format!(
                "accepted minimizer javac task did not yield readable {}: {error}",
                class_path.display()
            )
        })?;
        let Some(candidate) = njavac_compile(&source, &prog.name.source_arg).accepted_bytes()
        else {
            return Ok(None);
        };
        Ok(Some(AcceptedCompilation {
            name: prog.name.clone(),
            source,
            reference,
            candidate,
        }))
    }
}

fn stmt_paren_reductions(stmt: &FStmt) -> Vec<FStmt> {
    let mut out = Vec::new();
    match stmt {
        FStmt::Decl { ty, local, init } => {
            if let Some(init) = init {
                for e in expr_paren_reductions(init) {
                    out.push(FStmt::Decl {
                        ty: *ty,
                        local: *local,
                        init: Some(e),
                    });
                }
            }
        }
        FStmt::Assign { local, value } => {
            for e in expr_paren_reductions(value) {
                out.push(FStmt::Assign {
                    local: *local,
                    value: e,
                });
            }
        }
        FStmt::Compound { local, op, value } => {
            for e in expr_paren_reductions(value) {
                out.push(FStmt::Compound {
                    local: *local,
                    op: *op,
                    value: e,
                });
            }
        }
        FStmt::Println(PrintArg::Expr(expr)) => {
            for e in expr_paren_reductions(expr) {
                out.push(FStmt::Println(PrintArg::Expr(e)));
            }
        }
        FStmt::If(if_stmt) => {
            for e in expr_paren_reductions(if_stmt.cond()) {
                out.push(FStmt::If(IfStmt::new(
                    e,
                    if_stmt.then_arm().clone(),
                    if_stmt.else_arm().cloned(),
                )));
            }
            for arm in arm_paren_reductions(if_stmt.then_arm()) {
                out.push(FStmt::If(IfStmt::new(
                    if_stmt.cond().clone(),
                    arm,
                    if_stmt.else_arm().cloned(),
                )));
            }
            if let Some(else_arm) = if_stmt.else_arm() {
                for arm in arm_paren_reductions(else_arm) {
                    out.push(FStmt::If(IfStmt::new(
                        if_stmt.cond().clone(),
                        if_stmt.then_arm().clone(),
                        Some(arm),
                    )));
                }
            }
        }
        FStmt::IncDec { .. } | FStmt::Println(PrintArg::Str(_)) => {}
    }
    out
}

fn arm_paren_reductions(arm: &IfArm) -> Vec<IfArm> {
    let mut out = Vec::new();
    if let Some(body) = arm.block_body() {
        for (i, child) in body.iter().enumerate() {
            for reduced in stmt_paren_reductions(child) {
                let mut reduced_body = body.to_vec();
                reduced_body[i] = reduced;
                out.push(IfArm::block(reduced_body));
            }
        }
    } else if let Some(stmt) = arm.unbraced_stmt() {
        out.extend(stmt_paren_reductions(stmt).into_iter().map(IfArm::unbraced));
    }
    out
}

fn expr_paren_reductions(expr: &FExpr) -> Vec<FExpr> {
    let mut out = Vec::new();
    match expr.kind() {
        FExprKind::Paren(inner) => {
            out.push((**inner).clone());
            for reduced in expr_paren_reductions(inner) {
                out.push(FExpr::Paren(Box::new(reduced)));
            }
        }
        FExprKind::Neg(inner) => {
            for e in expr_paren_reductions(inner) {
                out.push(FExpr::Neg(Box::new(e)));
            }
        }
        FExprKind::BitNot(inner) => {
            for e in expr_paren_reductions(inner) {
                out.push(FExpr::BitNot(Box::new(e)));
            }
        }
        FExprKind::Not(inner) => {
            for e in expr_paren_reductions(inner) {
                out.push(FExpr::Not(Box::new(e)));
            }
        }
        FExprKind::Cast(ty, inner) => {
            for e in expr_paren_reductions(inner) {
                out.push(FExpr::Cast(*ty, Box::new(e)));
            }
        }
        FExprKind::Bin(op, left, right) => {
            for e in expr_paren_reductions(left) {
                out.push(FExpr::Bin(*op, Box::new(e), right.clone()));
            }
            for e in expr_paren_reductions(right) {
                out.push(FExpr::Bin(*op, left.clone(), Box::new(e)));
            }
        }
        FExprKind::Cmp(op, left, right) => {
            for e in expr_paren_reductions(left) {
                out.push(FExpr::Cmp(*op, Box::new(e), right.clone()));
            }
            for e in expr_paren_reductions(right) {
                out.push(FExpr::Cmp(*op, left.clone(), Box::new(e)));
            }
        }
        FExprKind::Logic(op, left, right) => {
            for e in expr_paren_reductions(left) {
                out.push(FExpr::Logic(*op, Box::new(e), right.clone()));
            }
            for e in expr_paren_reductions(right) {
                out.push(FExpr::Logic(*op, left.clone(), Box::new(e)));
            }
        }
        FExprKind::Lit(_) | FExprKind::Local(..) => {}
    }
    out
}

/// Exercise the finding -> minimize -> observe -> emit machinery without a real
/// bug. The emitted artifacts describe the same minimized compilation.
pub(super) fn selftest(cfg: &Config) -> i32 {
    println!("fuzz --selftest: exercising the finding/minimize/report pipeline");
    if let Err(detail) = selftest_outcome_capture() {
        eprintln!("SELFTEST FAILED: candidate outcome capture: {detail}");
        return 1;
    }
    println!("  candidate outcome capture/classification passes");
    let mut g = Gen {
        rng: Rng::new(cfg.seed),
    };
    let inner = match MinHarness::new(&cfg.javac, cfg.seed) {
        Ok(inner) => inner,
        Err(detail) => {
            eprintln!("SELFTEST FAILED: minimizer infrastructure: {detail}");
            return 2;
        }
    };
    let mut observer = match ObserveWorker::spawn(&derive_java(&cfg.javac), &observer_src_path()) {
        Ok(observer) => observer,
        Err(detail) => {
            eprintln!("SELFTEST FAILED: observer infrastructure: {detail}");
            return 2;
        }
    };
    let mut h = SelftestHarness { inner };
    for k in 0..200 {
        let prog = g.gen_ordinary_prog(k);
        match h.inner.compile_accepted(&prog) {
            Ok(Some(_)) => {
                let minimized = match minimize_selftest(&prog, &mut h) {
                    Ok(minimized) => minimized,
                    Err(detail) => {
                        eprintln!("SELFTEST FAILED: minimizer infrastructure: {detail}");
                        return 2;
                    }
                };
                let compiled = match h.inner.compile_accepted(&minimized) {
                    Ok(Some(compiled)) => compiled,
                    Ok(None) => continue,
                    Err(detail) => {
                        eprintln!("SELFTEST FAILED: minimizer infrastructure: {detail}");
                        return 2;
                    }
                };
                if let Err(detail) = emit_selftest_artifacts(&cfg.out_dir, compiled, &mut observer)
                {
                    eprintln!("SELFTEST FAILED: incoherent minimized artifacts: {detail}");
                    return 1;
                }
                println!(
                    "SELFTEST OK: minimized case + observations written to {}",
                    cfg.out_dir.display()
                );
                return 0;
            }
            Ok(None) => {}
            Err(detail) => {
                eprintln!("SELFTEST FAILED: minimizer infrastructure: {detail}");
                return 2;
            }
        }
    }
    eprintln!("SELFTEST FAILED: no compilable accepted program in 200 tries");
    1
}

fn emit_selftest_artifacts(
    out_dir: &Path,
    compiled: AcceptedCompilation,
    observer: &mut ObserveWorker,
) -> Result<(), String> {
    std::fs::create_dir_all(out_dir)
        .map_err(|error| format!("create {}: {error}", out_dir.display()))?;
    let java_path = out_dir.join(&compiled.name.java_file);
    let observation_path = out_dir.join(format!("{}.observe.txt", compiled.name.class));
    std::fs::write(&java_path, &compiled.source)
        .map_err(|error| format!("write {}: {error}", java_path.display()))?;
    let source = std::fs::read_to_string(&java_path)
        .map_err(|error| format!("read {}: {error}", java_path.display()))?;
    if source != compiled.source {
        return Err(format!(
            "{} does not contain compiled source",
            java_path.display()
        ));
    }
    let candidate = njavac_compile(&source, &compiled.name.source_arg)
        .accepted_bytes()
        .ok_or_else(|| format!("candidate rejected {}", java_path.display()))?;
    if candidate != compiled.candidate {
        // This checks njavac determinism, not byte parity with the reference.
        return Err(format!(
            "recompiling {} did not reproduce candidate bytes",
            java_path.display()
        ));
    }
    let observations = observer
        .observe_pair(&compiled.name.class, &compiled.reference, &candidate)
        .map_err(|error| format!("observe {}: {error}", java_path.display()))?;
    if !observations.is_conclusive_match() {
        return Err(format!(
            "recompiling {} changed observed behavior",
            java_path.display()
        ));
    }
    std::fs::write(&observation_path, format!("{observations:#?}\n").as_bytes())
        .map_err(|error| format!("write {}: {error}", observation_path.display()))
}

struct SelftestHarness {
    inner: MinHarness,
}

fn minimize_selftest(prog: &Prog, h: &mut SelftestHarness) -> Result<Prog, String> {
    let mut cur = prog.clone();
    let mut improved = true;
    while improved {
        improved = false;
        for i in (0..cur.body.len()).rev() {
            if matches!(cur.body[i], FStmt::Decl { .. }) {
                continue;
            }
            let mut cand = cur.clone();
            cand.body.remove(i);
            if h.inner.compile_accepted(&cand)?.is_some() && h.inner.spawns < h.inner.cap {
                cur = cand;
                improved = true;
                break;
            }
        }
        if improved {
            continue;
        }
        'expressions: for i in 0..cur.body.len() {
            for reduced in stmt_paren_reductions(&cur.body[i]) {
                let mut cand = cur.clone();
                cand.body[i] = reduced;
                if h.inner.compile_accepted(&cand)?.is_some() && h.inner.spawns < h.inner.cap {
                    cur = cand;
                    improved = true;
                    break 'expressions;
                }
            }
        }
    }
    Ok(cur)
}
