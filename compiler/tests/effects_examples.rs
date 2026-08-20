//! Caracterización del sistema de efectos contra los ejemplos reales del
//! repo, ANTES de que la iteración 3 empiece a rechazar programas.
//!
//! El objetivo de este archivo no es "que pase", es medir: si la inferencia
//! dice que `examples/users.link` necesita capacidades que su código no
//! declara, entonces imponer la regla rompería un ejemplo publicado, y eso
//! hay que saberlo ahora y no cuando ya está en el CHANGELOG.
//!
//! Correr `cargo test --test effects_examples -- --nocapture` imprime la
//! tabla completa.

use std::path::{Path, PathBuf};

use linkc::effect_infer::{EffectTable, NodeId};
use linkc::effects::{is_op_allowed, CapGroup};
use linkc::{lexer, parser};

fn examples_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("examples")
}

fn table_for(file: &str) -> EffectTable {
    let path = examples_dir().join(file);
    let src = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("no se pudo leer {path:?}: {e}"));
    let tokens = lexer::tokenize(&src).unwrap_or_else(|e| panic!("lex {file}: {e}"));
    let program = parser::parse(tokens).unwrap_or_else(|e| panic!("parse {file}: {e:?}"));
    EffectTable::infer(&program)
}

const EXAMPLES: [&str; 4] =
    ["todo_app.link", "agent_store.link", "users.link", "ai_crm_showcase.link"];

/// Imprime, para cada ejemplo, qué infirió el análisis frente a qué declara
/// el código fuente. Es la medición que decide el alcance de la iteración 3.
#[test]
fn reporte_de_efectos_de_los_ejemplos() {
    for file in EXAMPLES {
        let t = table_for(file);
        println!("\n=== {file} ===");
        for node in t.nodes() {
            let req = t.required(node);
            let dec = t.declared(node);
            if req.is_empty() && dec.is_empty() {
                continue;
            }
            let req_s: Vec<String> = req.iter().map(|c| c.to_string()).collect();
            let dec_s: Vec<String> = dec.iter().map(|g| g.to_string()).collect();
            println!(
                "  {:<34} requiere[{}]  declara[{}]",
                node.label(),
                req_s.join(", "),
                dec_s.join(", ")
            );
            let faltantes: Vec<String> = req
                .iter()
                .filter(|c| !dec.contains(&c.group()))
                .map(|c| c.to_string())
                .collect();
            if !faltantes.is_empty() {
                println!("      SIN DECLARAR: {}", faltantes.join(", "));
                for cap in req.iter().filter(|c| !dec.contains(&c.group())) {
                    if let Some(chain) = t.render_chain(node, *cap) {
                        println!("      cadena {cap}: {chain}");
                    }
                }
            }
            let sobrantes = t.unused_declared(node);
            if !sobrantes.is_empty() {
                let s: Vec<String> = sobrantes.iter().map(|g| g.to_string()).collect();
                println!("      DECLARADA SIN USAR: {}", s.join(", "));
            }
        }
    }
}

/// Los ejemplos parsean y el análisis no explota con ninguno.
#[test]
fn todos_los_ejemplos_se_analizan() {
    for file in EXAMPLES {
        let t = table_for(file);
        assert!(t.nodes().count() > 0, "{file} no produjo ningun nodo con efectos");
    }
}

/// La garantía central del lenguaje, medida contra código real: ningún
/// `component` de ningún ejemplo alcanza una capacidad que el navegador no
/// puede tener (`Db`, `Fs`, `Env.getSecret`, `Net.listen`).
///
/// Si esto falla, la iteración 3 tiene un problema real que resolver antes
/// de poder activar la imposición, no un detalle de estilo.
#[test]
fn ningun_componente_de_los_ejemplos_filtra_capacidades_de_servidor() {
    for file in EXAMPLES {
        let t = table_for(file);
        for node in t.nodes() {
            if !matches!(node, NodeId::Component(_)) {
                continue;
            }
            for cap in t.required(node) {
                assert!(
                    is_op_allowed(node.target(), cap),
                    "{file}: {} requiere {cap}, prohibido en el navegador{}",
                    node.label(),
                    t.render_chain(node, cap).map(|c| format!(" (via {c})")).unwrap_or_default()
                );
            }
        }
    }
}

/// Los `agent` no declaran capacidades en la gramática v0.2 -- se infieren
/// enteras. Este test fija esa expectativa: si un `agent` de un ejemplo
/// tocara la base, la inferencia tiene que verlo (es lo que después va al
/// manifiesto MCP para que el host pueda hacer sandbox de verdad).
#[test]
fn los_agentes_de_los_ejemplos_declaran_sus_efectos_reales() {
    let t = table_for("ai_crm_showcase.link");
    let scorer = NodeId::Agent("SmartLeadScorer".into());
    let req = t.required(&scorer);
    assert!(
        req.iter().any(|c| c.group() == CapGroup::Db),
        "SmartLeadScorer llama a db.leads.all(), la inferencia deberia verlo; vio {req:?}"
    );
}
