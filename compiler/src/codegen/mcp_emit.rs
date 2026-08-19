// Emisor de Herramientas para Model Context Protocol (MCP) y LLMs
// Transforma bloques `agent ToolName { description: "...", input: { ... }, output: Ty, execute { ... } }`
// en especificaciones de herramientas MCP JSON-Schema.

use crate::ast::*;
use serde_json::{json, Value};

pub fn emit_mcp_tools_json(program: &Program) -> String {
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

            tools.push(json!({
                "name": ag.name,
                "description": ag.description,
                "inputSchema": input_schema,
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
