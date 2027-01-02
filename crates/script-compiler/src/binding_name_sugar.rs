// Insert direct binding identities after TypeScript is stripped and before
// bundling (`lib.rs`, where this visitor runs): the bundler's inliner can
// rename a top-level binding, and the binding is the authored name.
// See: context/lib/scripting.md §2 (Damage type and defense layer declarations).
use swc_ecma_ast::{BindingIdent, Expr, Pat};

pub(super) fn apply_binding_name_sugar(var: &mut swc_ecma_ast::VarDecl) {
    for declarator in &mut var.decls {
        let Pat::Ident(BindingIdent { id, .. }) = &declarator.name else {
            continue;
        };
        let Some(init) = &mut declarator.init else {
            continue;
        };
        let Expr::Call(call) = &mut **init else {
            continue;
        };
        let swc_ecma_ast::Callee::Expr(callee) = &call.callee else {
            continue;
        };
        let Expr::Ident(callee) = &**callee else {
            continue;
        };

        // The arity-keyed definers take one argument fewer than their named
        // form. The defense, attack-token, attack, stance, attack-mode, strike
        // and equipment definers end in an object, so arity cannot tell
        // `(matrix, options)` from `(name, matrix)`; they key on an
        // object-literal first argument instead, and any other first argument
        // is the explicit form. `defineGear` and `definePlayerRequest` take only a name, so they are
        // sugared only when called with no arguments.
        let qualifies = match callee.sym.as_ref() {
            "defineStore" | "definePresentationTemplate" => call.args.len() == 1,
            "defineImpactEvent" => call.args.len() == 2,
            // Takes a function, named or not.
            "defineSkyLayer" => call.args.len() == 1,
            "defineDamageType" => {
                (1..=2).contains(&call.args.len()) && first_arg_is_object_literal(&call.args)
            }
            "defineStatus" | "defineTransaction" => {
                call.args.len() == 1 && first_arg_is_object_literal(&call.args)
            }
            "defineGear" | "definePlayerRequest" => call.args.is_empty(),
            "defineDefenseLayer" | "defineResource" | "defineAttackToken" | "defineEquipment"
            | "defineSky" | "defineSkyControl" => {
                call.args.is_empty()
                    || (call.args.len() == 1 && first_arg_is_object_literal(&call.args))
            }
            "defineAttack" | "defineStance" | "defineAttackMode" | "defineStrike" => {
                call.args.len() == 1 && first_arg_is_object_literal(&call.args)
            }
            _ => continue,
        };
        if !qualifies {
            continue;
        }

        call.args.insert(
            0,
            swc_ecma_ast::ExprOrSpread {
                spread: None,
                expr: Box::new(Expr::Lit(swc_ecma_ast::Lit::Str(swc_ecma_ast::Str {
                    span: id.span,
                    value: id.sym.clone().into(),
                    raw: None,
                }))),
            },
        );
    }
}

fn first_arg_is_object_literal(args: &[swc_ecma_ast::ExprOrSpread]) -> bool {
    args.first()
        .is_some_and(|arg| arg.spread.is_none() && matches!(*arg.expr, Expr::Object(_)))
}
