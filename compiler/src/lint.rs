//! Linter estático para análisis de calidad de código en Link.
//! Detecta variables no utilizadas, mutabilidad redundante, tests vacíos y
//! capacidades declaradas de más.

use crate::ast::{Block, Expr, Item, Member, Program, Stmt};
use crate::effect_infer::{EffectTable, NodeId};

#[derive(Debug, Clone, PartialEq)]
pub struct LintWarning {
    pub rule: &'static str,
    pub message: String,
    pub line: usize,
    pub col: usize,
}

pub fn lint_program(program: &Program) -> Vec<LintWarning> {
    let mut warnings = Vec::new();

    for item in &program.items {
        match item {
            Item::Fn(f) => {
                lint_block(&f.body, &mut warnings);
            }
            Item::Service(s) => {
                let has_auth = s.members.iter().any(|m| match m {
                    Member::Rpc(r) | Member::Stream(r) => r.annotation.is_some(),
                });
                let has_unauth = s.members.iter().any(|m| match m {
                    Member::Rpc(r) | Member::Stream(r) => r.annotation.is_none(),
                });

                if has_auth && has_unauth {
                    warnings.push(LintWarning {
                        rule: "mixed-service-auth",
                        message: format!(
                            "el servicio '{}' mezcla RPCs protegidos por @requires/@authenticated con RPCs públicos sin anotación",
                            s.name
                        ),
                        line: s.span.line,
                        col: s.span.col,
                    });
                }

                for m in &s.members {
                    let rpc = match m {
                        Member::Rpc(r) | Member::Stream(r) => r,
                    };
                    lint_block(&rpc.body, &mut warnings);
                }
            }
            Item::Test(t) => {
                if t.body.stmts.is_empty() && t.body.tail.is_none() {
                    warnings.push(LintWarning {
                        rule: "empty-test",
                        message: format!("el bloque de prueba \"{}\" está vacío y no realiza aserciones", t.name),
                        line: t.span.line,
                        col: t.span.col,
                    });
                } else {
                    lint_block(&t.body, &mut warnings);
                }
            }
            _ => {}
        }
    }

    lint_unused_capabilities(program, &mut warnings);

    warnings
}

/// `with Db, Net` cuando el cuerpo solo usa `Db` no es un error -- el
/// checker (`checker.rs::check_capabilities`) ya lo deja pasar a propósito,
/// porque declarar de más es seguro (ver docs/capabilities.md §6). Pero sí
/// es ruido: infla la superficie de confianza que un revisor humano o un
/// host de agentes de IA le atribuye a un `service`/`component`, y hace que
/// `linkc doc` / el manifiesto MCP describan una herramienta como más
/// invasiva de lo que en verdad es. Por eso vive acá, en el linter de
/// calidad, y no como error de tipos.
fn lint_unused_capabilities(program: &Program, warnings: &mut Vec<LintWarning>) {
    let table = EffectTable::infer(program);
    for item in &program.items {
        let (node, name, span) = match item {
            Item::Service(s) if !s.capabilities.is_empty() => {
                // Un warning por servicio alcanza -- reportar por cada rpc
                // repetiría el mismo consejo tantas veces como miembros
                // tenga, sin agregar información nueva.
                let unused: std::collections::BTreeSet<_> = s
                    .members
                    .iter()
                    .map(|m| {
                        let (Member::Rpc(r) | Member::Stream(r)) = m;
                        table.unused_declared(&NodeId::Rpc {
                            service: s.name.clone(),
                            member: r.name.clone(),
                        })
                    })
                    .reduce(|a, b| a.intersection(&b).copied().collect())
                    .unwrap_or_default();
                if unused.is_empty() {
                    continue;
                }
                let names: Vec<&str> = unused.iter().map(|g| g.as_str()).collect();
                warnings.push(LintWarning {
                    rule: "unused-capability",
                    message: format!(
                        "el servicio '{}' declara 'with {}' pero ningún rpc la usa realmente",
                        s.name,
                        names.join(", ")
                    ),
                    line: s.span.line,
                    col: s.span.col,
                });
                continue;
            }
            Item::Component(c) if !c.capabilities.is_empty() => {
                (NodeId::Component(c.name.clone()), c.name.clone(), c.span)
            }
            _ => continue,
        };
        let unused = table.unused_declared(&node);
        if unused.is_empty() {
            continue;
        }
        let names: Vec<&str> = unused.iter().map(|g| g.as_str()).collect();
        warnings.push(LintWarning {
            rule: "unused-capability",
            message: format!("'{}' declara 'with {}' pero no lo usa realmente", name, names.join(", ")),
            line: span.line,
            col: span.col,
        });
    }
}

fn lint_block(block: &Block, warnings: &mut Vec<LintWarning>) {
    let mut declared_lets: Vec<(&String, bool, usize, usize)> = Vec::new();

    for stmt in &block.stmts {
        match &stmt.node {
            Stmt::Let { name, mutable, .. } => {
                if !name.starts_with('_') {
                    declared_lets.push((name, *mutable, stmt.span.line, stmt.span.col));
                }
            }
            Stmt::While { body, .. } => {
                lint_block(body, warnings);
            }
            _ => {}
        }
    }

    for (name, mutable, line, col) in declared_lets {
        let is_used = block_uses_ident(block, name);
        if !is_used {
            warnings.push(LintWarning {
                rule: "unused-var",
                message: format!("la variable '{}' fue declarada pero nunca se utiliza (usa '_{}' si es intencional)", name, name),
                line,
                col,
            });
        } else if mutable {
            let is_reassigned = block_reassigns_ident(block, name);
            if !is_reassigned {
                warnings.push(LintWarning {
                    rule: "unused-mut",
                    message: format!("la variable '{}' fue declarada con 'mut' pero nunca es reasignada", name),
                    line,
                    col,
                });
            }
        }
    }
}

fn block_uses_ident(block: &Block, target: &str) -> bool {
    let mut count = 0;
    for stmt in &block.stmts {
        match &stmt.node {
            Stmt::Let { value, .. } => {
                count += expr_count_ident(&value.node, target);
            }
            Stmt::Assign { name, value } => {
                if name == target {
                    count += 1;
                }
                count += expr_count_ident(&value.node, target);
            }
            Stmt::Expr(e) => {
                count += expr_count_ident(&e.node, target);
            }
            Stmt::Return(Some(e)) => {
                count += expr_count_ident(&e.node, target);
            }
            Stmt::While { cond, body } => {
                count += expr_count_ident(&cond.node, target);
                if block_uses_ident(body, target) {
                    count += 1;
                }
            }
            _ => {}
        }
    }
    if let Some(tail) = &block.tail {
        count += expr_count_ident(&tail.node, target);
    }
    count > 0
}

fn block_reassigns_ident(block: &Block, target: &str) -> bool {
    for stmt in &block.stmts {
        match &stmt.node {
            Stmt::Assign { name, .. } if name == target => return true,
            Stmt::While { body, .. } => {
                if block_reassigns_ident(body, target) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

fn expr_count_ident(expr: &Expr, target: &str) -> usize {
    match expr {
        Expr::Ident(name) if name == target => 1,
        Expr::Unary { operand, .. } => expr_count_ident(&operand.node, target),
        Expr::Binary { left, right, .. } => {
            expr_count_ident(&left.node, target) + expr_count_ident(&right.node, target)
        }
        Expr::Paren(inner) => expr_count_ident(&inner.node, target),
        Expr::If { cond, then_block, else_block } => {
            expr_count_ident(&cond.node, target)
                + (if block_uses_ident(then_block, target) { 1 } else { 0 })
                + (if block_uses_ident(else_block, target) { 1 } else { 0 })
        }
        Expr::Call { callee, args } => {
            let mut c = expr_count_ident(&callee.node, target);
            for a in args {
                c += expr_count_ident(&a.node, target);
            }
            c
        }
        Expr::FieldAccess { base, .. } => expr_count_ident(&base.node, target),
        Expr::ArrayLit(elems) => elems.iter().map(|e| expr_count_ident(&e.node, target)).sum(),
        _ => 0,
    }
}

/// Corrige automáticamente advertencias corregibles del linter (unused-mut y unused-var).
pub fn fix_source(source: &str, _warnings: &[LintWarning]) -> String {
    let mut fixed = source.to_string();
    let Ok(tokens) = crate::lexer::tokenize(&fixed) else { return fixed; };
    let Ok(program) = crate::parser::parse(tokens) else { return fixed; };
    let warnings = lint_program(&program);

    for w in warnings {
        match w.rule {
            "unused-mut" => {
                if let Some(var_name) = w.message.split('\'').nth(1) {
                    let target_mut = format!("let mut {var_name}");
                    let repl = format!("let {var_name}");
                    fixed = fixed.replace(&target_mut, &repl);
                }
            }
            "unused-var" => {
                if let Some(var_name) = w.message.split('\'').nth(1) {
                    let target_let = format!("let {var_name}");
                    let repl = format!("let _{var_name}");
                    fixed = fixed.replace(&target_let, &repl);

                    let target_mut = format!("let mut {var_name}");
                    let repl_mut = format!("let _{var_name}");
                    fixed = fixed.replace(&target_mut, &repl_mut);
                }
            }
            _ => {}
        }
    }
    fixed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer;
    use crate::parser;

    #[test]
    fn test_linter_warns_on_unused_var_and_unused_mut() {
        let code = r#"
            fn calculate(a: Int) -> Int {
                let unused = 42;
                let mut never_changed = 100;
                never_changed + a
            }
            test "empty test" { }
        "#;
        let tokens = lexer::tokenize(code).unwrap();
        let program = parser::parse(tokens).unwrap();
        let warnings = lint_program(&program);

        assert!(warnings.iter().any(|w| w.rule == "unused-var" && w.message.contains("unused")));
        assert!(warnings.iter().any(|w| w.rule == "unused-mut" && w.message.contains("never_changed")));
        assert!(warnings.iter().any(|w| w.rule == "empty-test"));

        let fixed = fix_source(code, &warnings);
        assert!(fixed.contains("let _unused = 42;"));
        assert!(fixed.contains("let never_changed = 100;"));
    }

    fn lint(src: &str) -> Vec<LintWarning> {
        let tokens = lexer::tokenize(src).expect("lex");
        let program = parser::parse(tokens).expect("parse");
        lint_program(&program)
    }

    #[test]
    fn componente_con_capacidad_sin_usar_se_marca() {
        let warnings = lint(
            r#"
component Panel with Dom, Net {
    state n: Int = 0
    view { <div>{n}</div> }
}
"#,
        );
        let w = warnings.iter().find(|w| w.rule == "unused-capability").expect("deberia advertir");
        assert!(w.message.contains("Net"), "{}", w.message);
        assert!(!w.message.contains("Dom"), "Dom si se usa, no deberia aparecer: {}", w.message);
    }

    #[test]
    fn componente_sin_capacidades_sobrantes_no_advierte() {
        let warnings = lint(
            r#"
component Panel with Dom {
    state n: Int = 0
    view { <div>{n}</div> }
}
"#,
        );
        assert!(!warnings.iter().any(|w| w.rule == "unused-capability"), "{warnings:?}");
    }

    #[test]
    fn servicio_con_capacidad_sin_usar_por_ningun_rpc_se_marca() {
        let warnings = lint(
            r#"
type User = { id: Int, name: String }
db { users: User[] }
service S with Db, Net {
    rpc list() -> User[] { db.users.all() }
}
"#,
        );
        let w = warnings.iter().find(|w| w.rule == "unused-capability").expect("deberia advertir");
        assert!(w.message.contains("Net"), "{}", w.message);
    }

    /// El caso que justifica el `intersection` entre miembros: si CUALQUIER
    /// rpc del servicio usa la capacidad, el servicio entero no la tiene de
    /// mas -- no hay forma de declararla "solo para ese rpc".
    #[test]
    fn capacidad_usada_por_al_menos_un_rpc_no_se_marca_para_el_servicio() {
        let warnings = lint(
            r#"
type User = { id: Int, name: String }
db { users: User[] }
service S with Db, Net {
    rpc list() -> User[] { db.users.all() }
    rpc fetchExterno() -> String { http.get("https://x.test") }
}
"#,
        );
        assert!(!warnings.iter().any(|w| w.rule == "unused-capability"), "{warnings:?}");
    }
}

