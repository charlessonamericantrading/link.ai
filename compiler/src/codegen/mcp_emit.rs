// Emisor de Herramientas para Model Context Protocol (MCP) y LLMs
// Transforma bloques `agent ToolName { description: "...", input: { ... }, output: Ty, execute { ... } }`
// en especificaciones de herramientas MCP JSON-Schema.

use crate::ast::*;
use crate::effect_infer::{EffectTable, NodeId};
use serde_json::{json, Value};

/// Traduce el conjunto de capacidades inferidas de un `agent` (ver
/// `effect_infer`) a la extensión `x-link-effects` del manifiesto MCP.
///
/// Este es el diferenciador real del bloque de efectos: ningún servidor MCP
/// del ecosistema le declara al host qué toca cada herramienta. Un `agent`
/// de Link.ai sí puede, porque el compilador ya conoce la respuesta exacta
/// -- no es una anotación que alguien escribe a mano y que se desactualiza,
/// es el resultado de recorrer el cuerpo real de `execute` hasta punto fijo
/// (`EffectTable::infer`). Un host que lo lea puede negarle red o negarle
/// escritura a una tool sin tener que ejecutarla primero para averiguarlo.
///
/// `x-` porque MCP (como OpenAPI, de quien copia la convención) reserva ese
/// prefijo para extensiones no estándar -- un cliente que no lo entienda
/// simplemente lo ignora, nunca lo rechaza.
fn effects_extension(table: &EffectTable, node: &NodeId) -> Value {
    let caps: Vec<Value> = table.required(node).iter().map(|c| json!(c.to_string())).collect();
    let reads_db = table.required(node).iter().any(|c| matches!(c, crate::effects::Cap::Db(crate::effects::DbOp::Read | crate::effects::DbOp::Subscribe)));
    let writes_db = table.required(node).iter().any(|c| matches!(c, crate::effects::Cap::Db(crate::effects::DbOp::Write)));
    let network = table.required(node).iter().any(|c| matches!(c, crate::effects::Cap::Net(_)));
    json!({
        "capabilities": caps,
        "readsDatabase": reads_db,
        "writesDatabase": writes_db,
        "networkAccess": network,
    })
}

pub fn emit_mcp_tools_json(program: &Program) -> String {
    let table = EffectTable::infer(program);
    let mut tools = Vec::new();

    for item in &program.items {
        if let Item::Agent(ag) = item {
            let mut properties = serde_json::Map::new();
            let mut required = Vec::new();

            for field in &ag.input_fields {
                let (type_name, desc) = type_expr_to_json_schema(&field.ty);
                let mut prop_obj = serde_json::Map::new();
                prop_obj.insert("type".to_string(), json!(type_name));
                if !desc.is_empty() {
                    prop_obj.insert("description".to_string(), json!(desc));
                }
                properties.insert(field.name.clone(), Value::Object(prop_obj));
                if !field.optional {
                    required.push(field.name.clone());
                }
            }

            let input_schema = json!({
                "type": "object",
                "properties": properties,
                "required": required,
                "additionalProperties": false,
            });

            let node = NodeId::Agent(ag.name.clone());
            tools.push(json!({
                "name": ag.name,
                "description": ag.description,
                "inputSchema": input_schema,
                "x-link-effects": effects_extension(&table, &node),
            }));
        }
    }

    serde_json::to_string_pretty(&json!({
        "mcpVersion": "1.0.0",
        "tools": tools,
    }))
    .unwrap_or_else(|_| "{}".to_string())
}

fn type_expr_to_json_schema(ty: &TypeExpr) -> (&'static str, &'static str) {
    match ty {
        TypeExpr::Named(name, _, _) => match name.as_str() {
            "Int" => ("integer", "Valor entero de 64 bits"),
            "Float" => ("number", "Número decimal de coma flotante"),
            "String" => ("string", "Cadena de texto UTF-8"),
            "Bool" => ("boolean", "Booleano verdadero o falso"),
            "Timestamp" => ("string", "Marca de tiempo ISO-8601"),
            "Uuid" => ("string", "Identificador UUID"),
            _ => ("object", "Objeto estructurado"),
        },
        TypeExpr::List(_) => ("array", "Lista de elementos"),
        TypeExpr::Struct(_) => ("object", "Objeto estructurado"),
        TypeExpr::Optional(inner) => type_expr_to_json_schema(inner),
        _ => ("string", ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{lexer, parser};

    fn program(src: &str) -> Program {
        let tokens = lexer::tokenize(src).expect("lex");
        parser::parse(tokens).expect("parse")
    }

    /// El caso que justifica todo el módulo: una herramienta MCP que toca
    /// la base de datos lo declara en su propio manifiesto, sin que nadie
    /// lo haya anotado a mano en el `agent`.
    #[test]
    fn una_tool_que_lee_la_base_lo_declara_en_su_manifiesto() {
        let p = program(
            r#"
type User = { id: Int, name: String }
db { users: User[] }
agent Contar {
    description: "cuenta usuarios"
    input: { q: String }
    output: Int
    execute { db.users.all().length() }
}
"#,
        );
        let out = emit_mcp_tools_json(&p);
        let v: Value = serde_json::from_str(&out).expect("json valido");
        let tool = &v["tools"][0];
        assert_eq!(tool["name"], "Contar");
        assert_eq!(tool["x-link-effects"]["readsDatabase"], true);
        assert_eq!(tool["x-link-effects"]["writesDatabase"], false);
        assert_eq!(tool["x-link-effects"]["networkAccess"], false);
        assert_eq!(tool["x-link-effects"]["capabilities"], json!(["Db.read"]));
    }

    /// Una tool sin efectos no inventa ninguno.
    #[test]
    fn una_tool_pura_no_declara_capacidades() {
        let p = program(
            r#"
agent Doblar {
    description: "duplica un numero"
    input: { n: Int }
    output: Int
    execute { n * 2 }
}
"#,
        );
        let out = emit_mcp_tools_json(&p);
        let v: Value = serde_json::from_str(&out).expect("json valido");
        let tool = &v["tools"][0];
        assert_eq!(tool["x-link-effects"]["capabilities"], json!([]));
        assert_eq!(tool["x-link-effects"]["readsDatabase"], false);
    }

    /// Escribir y hacer red se distinguen -- un host que solo quiera
    /// bloquear escrituras no tiene por qué bloquear también las
    /// herramientas de solo lectura o de red.
    #[test]
    fn escritura_y_red_se_distinguen_de_lectura() {
        let p = program(
            r#"
type Order = { id: Int, total: Float }
db { orders: Order[] }
agent Comprar {
    description: "registra una compra y notifica"
    input: { total: Float }
    output: Order
    execute {
        let o = db.orders.insert(Order { id: 0, total: total });
        http.get("https://webhook.test/notify");
        o
    }
}
"#,
        );
        let out = emit_mcp_tools_json(&p);
        let v: Value = serde_json::from_str(&out).expect("json valido");
        let effects = &v["tools"][0]["x-link-effects"];
        assert_eq!(effects["writesDatabase"], true);
        assert_eq!(effects["readsDatabase"], false);
        assert_eq!(effects["networkAccess"], true);
    }
}
