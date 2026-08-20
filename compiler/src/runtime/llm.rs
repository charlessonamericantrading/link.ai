//! Ejecución real de `infer<T>()` (Bloque C, SPEC.md §6.1).
//!
//! El checker (`checker.rs::check_infer_call`) ya garantiza, ANTES de que
//! cualquier código de este archivo corra, que: `T` resuelve a un struct,
//! el tipo de error es exactamente `LlmError`, y la capacidad `Llm` fue
//! declarada. Este módulo asume todo eso -- si `call_infer` recibe un `Type`
//! que no es `Struct`, es un bug de otra parte, no algo que este archivo
//! deba volver a validar.
//!
//! ## Por qué la API key nunca es responsabilidad del LENGUAJE
//!
//! El compilador, el intérprete y el propio `.link` fuente NUNCA contienen
//! ninguna credencial -- exactamente como un programa en cualquier otro
//! lenguaje real lee sus secretos del entorno en el momento de ejecutarse,
//! no de su código fuente. `call_infer` lee `ANTHROPIC_API_KEY` de
//! `std::env::var` en el momento de la llamada; si no está configurada, eso
//! es un `LlmError.ProviderError` como cualquier otro fallo del proveedor,
//! nunca un error de compilación ni una razón para negarse a generar código.
//!
//! ## Por qué esto nunca deja escapar un `RuntimeError`
//!
//! Todo lo que puede salir mal acá (falta la key, la red falla, el
//! proveedor devuelve un error, el modelo no cumple el schema) se traduce a
//! un `Value` de `Result<T, LlmError>` -- nunca a un `Err(RuntimeError)` que
//! aborte la request entera. Es lo que hace útil declarar `Result<T,
//! LlmError>` como tipo de retorno: el `.link` que llama a `infer` puede
//! `match`earlo, no queda a merced de que el proceso completo falle.

use super::{err, json_to_typed_value, RuntimeError, Value};
use crate::checker::Checker;
use crate::types::Type;
use serde_json::{json, Value as Json};

const DEFAULT_BASE_URL: &str = "https://api.anthropic.com";
const DEFAULT_MODEL: &str = "claude-sonnet-5";
const ANTHROPIC_VERSION: &str = "2023-06-01";
const MAX_TOKENS: u32 = 4096;
/// Intento inicial + 1 reintento con el error de validación como feedback.
/// Ver `docs/capabilities.md`/SPEC.md §6.1 -- un presupuesto configurable
/// (`@budget`) queda fuera de v0 a propósito, ver la nota de módulo en
/// `checker.rs::check_infer_call`.
const MAX_ATTEMPTS: usize = 2;

/// JSON Schema completamente inline (sin `$ref`) para `ty` -- a diferencia
/// de `codegen/openapi_emit.rs::type_to_json_schema` (que SÍ usa `$ref` a un
/// registro de `components/schemas`), acá no hay registro: el schema entero
/// viaja en un solo request a la API del proveedor, así que un struct
/// nombrado tiene que expandirse en el lugar, no referenciarse.
fn json_schema_for(ty: &Type, checker: &Checker) -> Json {
    match ty {
        Type::Int | Type::Int64 => json!({"type": "integer"}),
        Type::Float => json!({"type": "number"}),
        Type::String | Type::Uuid => json!({"type": "string"}),
        Type::Bool => json!({"type": "boolean"}),
        Type::Timestamp => json!({"type": "string", "format": "date-time"}),
        Type::Optional(inner) => {
            let mut inner_schema = json_schema_for(inner, checker);
            if let Some(obj) = inner_schema.as_object_mut() {
                obj.insert("nullable".to_string(), json!(true));
            }
            inner_schema
        }
        Type::List(inner) => json!({"type": "array", "items": json_schema_for(inner, checker)}),
        Type::Struct { fields, .. } => {
            let mut props = serde_json::Map::new();
            let mut required = Vec::new();
            for f in fields {
                props.insert(f.name.clone(), json_schema_for(&f.ty, checker));
                if !f.optional {
                    required.push(Json::String(f.name.clone()));
                }
            }
            json!({
                "type": "object",
                "properties": props,
                "required": required,
                "additionalProperties": false,
            })
        }
        Type::Enum(name) => enum_json_schema(name, checker),
        // Fuera de alcance de v0 -- documentado, no silencioso: un campo de
        // uno de estos tipos dentro de un `T` de `infer<T>` produce un
        // schema vacío (`{}`, "cualquier cosa" para el proveedor) en vez de
        // fallar la compilación, porque `check_infer_call` solo exige que
        // el `T` de nivel superior sea un struct -- no valida recursivamente
        // cada campo. Ningún ejemplo del repo llega a este caso.
        _ => json!({}),
    }
}

/// Mismo criterio "simple vs ADT" que ya usan `ts_emit.rs`, `ui_emit.rs` y
/// `zod_emit.rs` para todo enum (ver esos archivos): variantes todas sin
/// campos -> enum de string; al menos una con campos -> unión de objetos
/// taggeados. `enum_name` no resuelto en `checker.enums` (no debería pasar,
/// `check_infer_call` ya recorrió el `T` real vía el checker) cae a un
/// schema vacío en vez de entrar en pánico.
fn enum_json_schema(enum_name: &str, checker: &Checker) -> Json {
    let Some(decl) = checker.enums.get(enum_name) else {
        return json!({});
    };
    let all_unit = decl.variants.iter().all(|v| v.fields.is_none());
    if all_unit {
        let names: Vec<Json> = decl.variants.iter().map(|v| Json::String(v.name.clone())).collect();
        return json!({"type": "string", "enum": names});
    }
    let variants: Vec<Json> = decl
        .variants
        .iter()
        .map(|v| {
            let mut props = serde_json::Map::new();
            props.insert("type".to_string(), json!({"type": "string", "enum": [v.name.clone()]}));
            let mut required = vec![Json::String("type".to_string())];
            if let Some(fields) = &v.fields {
                for f in fields {
                    let resolved = checker.resolve_type(&f.ty).unwrap_or(Type::Dynamic);
                    props.insert(f.name.clone(), json_schema_for(&resolved, checker));
                    if !f.optional {
                        required.push(Json::String(f.name.clone()));
                    }
                }
            }
            json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
        })
        .collect();
    json!({"oneOf": variants})
}

/// `Result.Ok { value: ... }` / `Result.Err { error: LlmError.Variant{...} }`
/// -- mismo `Value::Variant` que produce `Expr::StructLit` al evaluar esa
/// sintaxis a mano (ver `eval_expr`), para que `infer(...)` sea
/// indistinguible en runtime de haber escrito el `Result`/`LlmError` a mano.
fn result_ok(value: Value) -> Value {
    Value::Variant { enum_name: "Result".to_string(), variant: "Ok".to_string(), fields: vec![("value".to_string(), value)] }
}

fn llm_error(variant: &str, field: &str, message: impl Into<String>) -> Value {
    Value::Variant {
        enum_name: "Result".to_string(),
        variant: "Err".to_string(),
        fields: vec![(
            "error".to_string(),
            Value::Variant {
                enum_name: "LlmError".to_string(),
                variant: variant.to_string(),
                fields: vec![(field.to_string(), Value::Str(message.into()))],
            },
        )],
    }
}

/// Todo lo que `call_infer` necesita saber sobre el proveedor, en un solo
/// lugar -- deliberadamente NO lee `std::env::var` directo adentro de la
/// lógica de la llamada. Dos motivos:
/// 1. Testeable sin mutar estado de proceso compartido: `cargo test` corre
///    tests en paralelo por default, y `std::env::set_var` en un test
///    corre la carrera con cualquier otro test que lea la misma variable
///    al mismo tiempo. Con la config como parámetro explícito, un test
///    arma la suya propia sin tocar el entorno del proceso para nada.
/// 2. Es el único punto de lectura de `ANTHROPIC_API_KEY` -- construirlo
///    UNA vez en el sitio de llamada (`eval_expr`) en vez de en cada
///    intento del loop de reintento de más abajo.
pub(crate) struct LlmConfig {
    pub api_key: String,
    pub base_url: String,
    pub model: String,
}

impl LlmConfig {
    /// `None` si no hay `ANTHROPIC_API_KEY` configurada -- el único caso en
    /// el que `call_infer` puede devolver un `LlmError.ProviderError` sin
    /// haber intentado ninguna llamada de red.
    pub(crate) fn from_env() -> Option<Self> {
        let api_key = std::env::var("ANTHROPIC_API_KEY").ok().filter(|k| !k.trim().is_empty())?;
        Some(LlmConfig {
            api_key,
            base_url: std::env::var("LINK_LLM_BASE_URL").unwrap_or_else(|_| DEFAULT_BASE_URL.to_string()),
            model: std::env::var("LINK_LLM_MODEL").unwrap_or_else(|_| DEFAULT_MODEL.to_string()),
        })
    }
}

/// Ejecuta `infer(prompt)` contra `target_ty` (el `T` de
/// `Result<T, LlmError>`, ya resuelto por el checker -- ver
/// `Checker::infer_types`). Nunca devuelve `Err`: cualquier fallo se
/// traduce a un `Value` `Result.Err{...}`, ver la nota de módulo.
pub(crate) fn call_infer(prompt: &str, target_ty: &Type, checker: &Checker, config: Option<&LlmConfig>) -> Result<Value, RuntimeError> {
    let Type::Struct { .. } = target_ty else {
        // El checker ya lo garantiza -- si esto se alcanza, `infer_types`
        // quedó desincronizado con lo que `check_infer_call` validó, un bug
        // de ESTE archivo o de ese, no algo que el `.link` fuente pueda
        // provocar. Por eso sí es un `RuntimeError`, no un `LlmError`: no
        // hay ningún `Result<T, LlmError>` válido que devolver cuando ni
        // siquiera se sabe qué forma tiene `T`.
        return Err(err("infer<T>() interno: T no resolvió a un struct (bug -- el checker debería haberlo impedido)"));
    };

    let Some(LlmConfig { api_key, base_url, model }) = config else {
        return Ok(llm_error(
            "ProviderError",
            "message",
            "ANTHROPIC_API_KEY no está configurada en el entorno del servidor",
        ));
    };

    let schema = json_schema_for(target_ty, checker);
    let mut messages: Vec<Json> = vec![json!({"role": "user", "content": prompt})];

    for attempt in 0..MAX_ATTEMPTS {
        let body = json!({
            "model": model,
            "max_tokens": MAX_TOKENS,
            "messages": messages,
            "tools": [{
                "name": "emit_result",
                "description": "Emite el resultado estructurado solicitado, con exactamente esta forma. Llamala siempre, nunca respondas solo con texto.",
                "input_schema": schema,
            }],
            "tool_choice": {"type": "tool", "name": "emit_result"},
        });

        let response = ureq::post(&format!("{base_url}/v1/messages"))
            .set("x-api-key", &api_key)
            .set("anthropic-version", ANTHROPIC_VERSION)
            .set("content-type", "application/json")
            .send_json(body);

        let parsed: Json = match response {
            Ok(resp) => match resp.into_json() {
                Ok(j) => j,
                Err(e) => return Ok(llm_error("ProviderError", "message", format!("la respuesta del proveedor no es JSON válido: {e}"))),
            },
            Err(ureq::Error::Status(code, resp)) => {
                let body_text = resp.into_string().unwrap_or_default();
                return Ok(llm_error("ProviderError", "message", format!("el proveedor respondió {code}: {body_text}")));
            }
            Err(ureq::Error::Transport(t)) => {
                return Ok(llm_error("ProviderError", "message", format!("fallo de red al llamar al proveedor de LLM: {t}")));
            }
        };

        let tool_use_block = parsed
            .get("content")
            .and_then(|c| c.as_array())
            .and_then(|blocks| blocks.iter().find(|b| b.get("type").and_then(|t| t.as_str()) == Some("tool_use")));

        let Some(input) = tool_use_block.and_then(|b| b.get("input")) else {
            return Ok(llm_error(
                "InvalidOutput",
                "details",
                "el modelo no llamó a la herramienta de salida estructurada (respondió solo texto, o se quedó sin tokens)",
            ));
        };

        match json_to_typed_value(input, target_ty, checker, "$") {
            Ok(value) => return Ok(result_ok(value)),
            Err(mismatch) if attempt + 1 < MAX_ATTEMPTS => {
                // Reintento con feedback: se agrega el turno del asistente
                // (la llamada a la tool tal como vino) y un turno de usuario
                // pidiendo la corrección, con el error de validación real --
                // el mismo mensaje que `json_to_typed_value` ya produce para
                // un mismatch de HTTP entrante (el criterio es el mismo,
                // solo que además se le muestra al modelo para que corrija).
                messages.push(json!({"role": "assistant", "content": parsed.get("content").cloned().unwrap_or_else(|| json!([]))}));
                messages.push(json!({
                    "role": "user",
                    "content": format!(
                        "Tu respuesta anterior no tuvo el formato esperado: {}. Corregila e intentá de nuevo, llamando otra vez a la herramienta 'emit_result' con el formato correcto.",
                        mismatch.message
                    )
                }));
                continue;
            }
            Err(mismatch) => return Ok(llm_error("InvalidOutput", "details", mismatch.message)),
        }
    }
    unreachable!("el loop de arriba siempre retorna en su última iteración (ver MAX_ATTEMPTS)")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{lexer, parser};

    fn checker_for(src: &str) -> Checker {
        let tokens = lexer::tokenize(src).expect("lex");
        let program = parser::parse(tokens).expect("parse");
        let (checker, errors) = Checker::build_symbols(&program);
        assert!(errors.is_empty(), "{errors:?}");
        checker
    }

    /// Servidor HTTP local que devuelve, en orden, una respuesta por cada
    /// request entrante -- suficiente para simular tanto la forma real de
    /// la API de Anthropic (Messages API, tool-use) como un reintento (dos
    /// requests, dos respuestas distintas), sin tocar la red real ni
    /// necesitar ninguna API key de verdad. `drop(listener)` antes de que
    /// `tiny_http` rebindee el mismo puerto es el mismo patrón ya
    /// documentado en `tests/server_http.rs::free_port` -- misma ventana de
    /// carrera ya asumida ahí, no una nueva.
    fn spawn_mock_provider(responses: Vec<(u16, Json)>) -> String {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("bind puerto efimero");
        let port = listener.local_addr().expect("local_addr").port();
        drop(listener);
        let server = tiny_http::Server::http(("127.0.0.1", port)).expect("levantar servidor mock");
        std::thread::spawn(move || {
            for (status, body) in responses {
                let Ok(request) = server.recv() else { return };
                let resp = tiny_http::Response::from_string(body.to_string()).with_status_code(status);
                let _ = request.respond(resp);
            }
        });
        format!("http://127.0.0.1:{port}")
    }

    fn cfg(base_url: String) -> LlmConfig {
        LlmConfig { api_key: "clave-de-prueba".to_string(), base_url, model: "modelo-de-prueba".to_string() }
    }

    const TRIAGE_SRC: &str = r#"type Triage = { priority: String, summary: String }"#;

    fn triage_ty() -> Type {
        Type::Struct {
            name: Some("Triage".to_string()),
            fields: vec![
                crate::types::FieldType { name: "priority".to_string(), optional: false, ty: Type::String },
                crate::types::FieldType { name: "summary".to_string(), optional: false, ty: Type::String },
            ],
        }
    }

    /// Sin `LlmConfig` (equivalente a `ANTHROPIC_API_KEY` sin configurar) --
    /// `Result.Err { LlmError.ProviderError }`, nunca un `RuntimeError` que
    /// tumbe la request entera. Esto es lo que hace que un `.link` que
    /// llama `infer` sin la key configurada siga siendo un programa que
    /// corre y responde, no un servidor que crashea.
    #[test]
    fn sin_api_key_da_provider_error_no_runtime_error() {
        let checker = checker_for(TRIAGE_SRC);
        let result = call_infer("hola", &triage_ty(), &checker, None).expect("nunca deberia ser Err");
        match result {
            Value::Variant { enum_name, variant, fields } => {
                assert_eq!(enum_name, "Result");
                assert_eq!(variant, "Err");
                let Value::Variant { variant: err_variant, .. } = &fields[0].1 else { panic!("se esperaba un Value::Variant") };
                assert_eq!(err_variant, "ProviderError");
            }
            other => panic!("se esperaba Result.Err, se encontro {other:?}"),
        }
    }

    /// El camino feliz completo: el mock responde con un `tool_use` que
    /// matchea el schema a la primera -- `infer` tiene que devolver
    /// exactamente `Result.Ok { value: Triage { priority, summary } }`.
    #[test]
    fn camino_feliz_devuelve_result_ok_con_el_struct_construido() {
        let base_url = spawn_mock_provider(vec![(
            200,
            json!({
                "content": [{"type": "tool_use", "id": "toolu_1", "name": "emit_result", "input": {"priority": "alta", "summary": "el cliente esta furioso"}}],
                "stop_reason": "tool_use"
            }),
        )]);
        let checker = checker_for(TRIAGE_SRC);
        let result = call_infer("un ticket", &triage_ty(), &checker, Some(&cfg(base_url))).expect("nunca deberia ser Err");
        match result {
            Value::Variant { enum_name, variant, fields } => {
                assert_eq!(enum_name, "Result");
                assert_eq!(variant, "Ok");
                let Value::Struct(struct_fields) = &fields[0].1 else { panic!("se esperaba un Value::Struct") };
                assert_eq!(struct_fields[0], ("priority".to_string(), Value::Str("alta".to_string())));
                assert_eq!(struct_fields[1], ("summary".to_string(), Value::Str("el cliente esta furioso".to_string())));
            }
            other => panic!("se esperaba Result.Ok, se encontro {other:?}"),
        }
    }

    /// El caso que justifica el loop de reintento: el modelo manda un
    /// `input` que no matchea el schema en el primer intento (falta
    /// `summary`) -- `infer` tiene que reintentar UNA vez con el error
    /// como feedback, y el segundo intento del mock (ya corregido) tiene
    /// que ganar.
    #[test]
    fn reintenta_una_vez_con_feedback_cuando_el_primer_intento_no_matchea_el_schema() {
        let base_url = spawn_mock_provider(vec![
            (
                200,
                json!({
                    "content": [{"type": "tool_use", "id": "toolu_1", "name": "emit_result", "input": {"priority": "alta"}}],
                    "stop_reason": "tool_use"
                }),
            ),
            (
                200,
                json!({
                    "content": [{"type": "tool_use", "id": "toolu_2", "name": "emit_result", "input": {"priority": "alta", "summary": "corregido"}}],
                    "stop_reason": "tool_use"
                }),
            ),
        ]);
        let checker = checker_for(TRIAGE_SRC);
        let result = call_infer("un ticket", &triage_ty(), &checker, Some(&cfg(base_url))).expect("nunca deberia ser Err");
        let Value::Variant { variant, fields, .. } = result else { panic!("se esperaba un Value::Variant") };
        assert_eq!(variant, "Ok", "el segundo intento, ya corregido, tiene que ganar");
        let Value::Struct(struct_fields) = &fields[0].1 else { panic!("se esperaba un Value::Struct") };
        assert!(struct_fields.contains(&("summary".to_string(), Value::Str("corregido".to_string()))));
    }

    /// Agotados los reintentos, sigue sin matchear -- `LlmError.InvalidOutput`,
    /// nunca un panic ni un `RuntimeError`.
    #[test]
    fn agotados_los_reintentos_sin_matchear_da_invalid_output() {
        let bad = (
            200,
            json!({
                "content": [{"type": "tool_use", "id": "toolu_1", "name": "emit_result", "input": {"priority": "alta"}}],
                "stop_reason": "tool_use"
            }),
        );
        let base_url = spawn_mock_provider(vec![bad.clone(), bad]);
        let checker = checker_for(TRIAGE_SRC);
        let result = call_infer("un ticket", &triage_ty(), &checker, Some(&cfg(base_url))).expect("nunca deberia ser Err");
        let Value::Variant { variant, fields, .. } = result else { panic!("se esperaba un Value::Variant") };
        assert_eq!(variant, "Err");
        let Value::Variant { variant: err_variant, fields: err_fields, .. } = &fields[0].1 else { panic!("se esperaba Value::Variant") };
        assert_eq!(err_variant, "InvalidOutput");
        let Value::Str(details) = &err_fields[0].1 else { panic!("se esperaba Value::Str") };
        assert!(details.contains("summary"), "el detalle deberia mencionar el campo que falto: {details}");
    }

    /// Un status no-2xx del proveedor (rate limit, request inválido, etc.)
    /// se traduce a `ProviderError` con el cuerpo real de la respuesta, no
    /// a un panic ni a un reintento ciego.
    #[test]
    fn error_no_2xx_del_proveedor_da_provider_error() {
        let base_url = spawn_mock_provider(vec![(
            429,
            json!({"type": "error", "error": {"type": "rate_limit_error", "message": "demasiadas requests"}}),
        )]);
        let checker = checker_for(TRIAGE_SRC);
        let result = call_infer("un ticket", &triage_ty(), &checker, Some(&cfg(base_url))).expect("nunca deberia ser Err");
        let Value::Variant { variant, fields, .. } = result else { panic!("se esperaba un Value::Variant") };
        assert_eq!(variant, "Err");
        let Value::Variant { variant: err_variant, fields: err_fields, .. } = &fields[0].1 else { panic!("se esperaba Value::Variant") };
        assert_eq!(err_variant, "ProviderError");
        let Value::Str(msg) = &err_fields[0].1 else { panic!("se esperaba Value::Str") };
        assert!(msg.contains("429"), "{msg}");
        assert!(msg.contains("demasiadas requests"), "{msg}");
    }

    /// El modelo respondió pero sin llamar a la tool (solo texto) -- el
    /// caso donde no hay NADA que validar contra el schema, así que tiene
    /// que ser `InvalidOutput` directo, no un intento de leer un `input`
    /// que no existe.
    #[test]
    fn respuesta_sin_tool_use_da_invalid_output() {
        let bad = (200, json!({"content": [{"type": "text", "text": "no puedo ayudar con eso"}], "stop_reason": "end_turn"}));
        let base_url = spawn_mock_provider(vec![bad.clone(), bad]);
        let checker = checker_for(TRIAGE_SRC);
        let result = call_infer("un ticket", &triage_ty(), &checker, Some(&cfg(base_url))).expect("nunca deberia ser Err");
        let Value::Variant { variant, fields, .. } = result else { panic!("se esperaba un Value::Variant") };
        assert_eq!(variant, "Err");
        let Value::Variant { variant: err_variant, .. } = &fields[0].1 else { panic!("se esperaba Value::Variant") };
        assert_eq!(err_variant, "InvalidOutput");
    }

    /// Fallo de red real (nada escuchando en el puerto) -- `Transport`, no
    /// `Status`. Mismo resultado observable (`ProviderError`), camino de
    /// código distinto adentro de `call_infer`.
    #[test]
    fn fallo_de_conexion_da_provider_error() {
        let checker = checker_for(TRIAGE_SRC);
        // Puerto que se pide y se suelta sin que nada quede escuchando ahi.
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let result = call_infer(
            "un ticket",
            &triage_ty(),
            &checker,
            Some(&cfg(format!("http://127.0.0.1:{port}"))),
        )
        .expect("nunca deberia ser Err");
        let Value::Variant { variant, fields, .. } = result else { panic!("se esperaba un Value::Variant") };
        assert_eq!(variant, "Err");
        let Value::Variant { variant: err_variant, .. } = &fields[0].1 else { panic!("se esperaba Value::Variant") };
        assert_eq!(err_variant, "ProviderError");
    }

    #[test]
    fn json_schema_de_un_struct_simple() {
        let checker = checker_for(TRIAGE_SRC);
        let schema = json_schema_for(&triage_ty(), &checker);
        assert_eq!(schema["type"], "object");
        assert_eq!(schema["properties"]["priority"]["type"], "string");
        assert_eq!(schema["required"], json!(["priority", "summary"]));
        assert_eq!(schema["additionalProperties"], false);
    }

    /// Enum "simple" (todas las variantes sin campos, mismo criterio que
    /// `ts_emit.rs`/`zod_emit.rs`) -> `{"type": "string", "enum": [...]}`.
    #[test]
    fn json_schema_de_enum_simple_es_string_enum() {
        let checker = checker_for("enum Status { New, Done }");
        let schema = enum_json_schema("Status", &checker);
        assert_eq!(schema["type"], "string");
        assert_eq!(schema["enum"], json!(["New", "Done"]));
    }

    /// Enum con payload -> `oneOf` de objetos taggeados, mismo criterio que
    /// el resto del pipeline (ver `zod_emit.rs`/`ui_emit.rs` de esta misma
    /// ronda de trabajo).
    #[test]
    fn json_schema_de_enum_con_payload_es_oneof_taggeado() {
        let checker = checker_for("enum Err { Invalid { field: String }, Other }");
        let schema = enum_json_schema("Err", &checker);
        let variants = schema["oneOf"].as_array().expect("oneOf debe ser un array");
        assert_eq!(variants.len(), 2);
        assert_eq!(variants[0]["properties"]["type"]["enum"], json!(["Invalid"]));
        assert_eq!(variants[0]["properties"]["field"]["type"], "string");
        assert_eq!(variants[1]["properties"]["type"]["enum"], json!(["Other"]));
    }
}
