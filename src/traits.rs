// oxidized/src/traits.rs — default trait methods, as an AST-to-AST pass.
//
// A trait method written with a body (`FunctionDef::is_default`) is a
// default implementation. Rather than teach the checker and transpiler a
// second kind of method, each `impl Trait for Struct` that doesn't define
// the method receives a copy of the default, so downstream passes only ever
// see ordinary methods. The copy is type-checked per struct, which is what
// lets a default call `self.other()` on a method the trait only declares.

use crate::ast::{FunctionDef, Stmt, StmtKind};
use std::collections::HashMap;

type Defaults = HashMap<String, Vec<FunctionDef>>;

/// Copies each trait's default methods into every impl of that trait that
/// doesn't override them. Idempotent: a method already present is skipped.
pub fn expand_defaults(stmts: &mut [Stmt]) {
    expand(stmts, &Defaults::new());
}

fn expand(stmts: &mut [Stmt], inherited: &Defaults) {
    // Traits declared in this block extend (and may shadow) the enclosing ones.
    let mut defaults = inherited.clone();
    for stmt in stmts.iter() {
        if let StmtKind::TraitDef { name, methods } = &stmt.kind {
            let with_body: Vec<FunctionDef> = methods.iter().filter(|m| m.is_default).cloned().collect();
            defaults.insert(name.clone(), with_body);
        }
    }
    for stmt in stmts.iter_mut() {
        match &mut stmt.kind {
            StmtKind::ImplTraitFor { trait_name, methods, .. } => {
                for default in defaults.get(trait_name).into_iter().flatten() {
                    if !methods.iter().any(|m| m.name == default.name) {
                        let inherited_method = default.clone();
                        // Stays `is_default`: the checker has already checked this
                        // body once, against the trait alone (`check_default_method`),
                        // and skips the per-impl copies so an error isn't repeated.
                        methods.push(inherited_method);
                    }
                }
            }
            StmtKind::Fn(fd) => expand(&mut fd.body, &defaults),
            _ => {}
        }
    }
}
