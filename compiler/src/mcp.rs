// Servidor Model Context Protocol (MCP) nativo para Link.ai
// Permite a Agentes de IA (Cursor, Grok, Claude, Antigravity) verificar tipos,
// compilar componentes full-stack e inspeccionar ASTs vía stdio JSON-RPC.

use crate::checker::Checker;
use crate::codegen::{mcp_emit, ts_emit, ui_emit};
use crate::lexer::tokenize;
use crate::parser::parse;
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

pub fn run_mcp_server() -> io::Result<()> {
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    let reader = stdin.lock();

    for line in reader.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }

        let Ok(req): Result<Value, _> = serde_json::from_str(&line) else {
            continue;
        };

        let req_id = req.get("id").cloned().unwrap_or(Value::Null);
        let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");

        let response = match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "serverInfo": {
                        "name": "linkc-mcp",
                        "version": "0.2.0"
                    },
                    "capabilities": {
                        "tools": {
                            "listChanged": false
                        }
                    }
                }
            }),
            "notifications/initialized" => {
                continue; // No response needed for notification
            }
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "tools": [
                        {
                            "name": "link_check",
                            "description": "Verifica sintaxis, tipos y aislamiento de capacidades (browser vs server) en código Link.ai",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "source": {
                                        "type": "string",
                                        "description": "Código fuente .link a verificar"
                                    }
                                },
                                "required": ["source"]
                            }
                        },
                        {
                            "name": "link_build",
                            "description": "Compila código fullstack Link.ai a contratos TypeScript, componentes React TSX y esquemas MCP",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "source": {
                                        "type": "string",
                                        "description": "Código fuente .link a compilar"
                                    }
                                },
                                "required": ["source"]
                            }
                        }
                    ]
                }
            }),
            "tools/call" => {
                let params = req.get("params").unwrap_or(&Value::Null);
                let tool_name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
                let args = params.get("arguments").unwrap_or(&Value::Null);
                let source = args.get("source").and_then(|s| s.as_str()).unwrap_or("");

                match tool_name {
                    "link_check" => {
                        let result_text = match tokenize(source) {
                            Err(e) => format!("Error léxico en línea {}:{}: {}", e.span.line, e.span.col, e.message),
                            Ok(tokens) => match parse(tokens) {
                                Err(errs) => {
                                    let mut msg = format!("❌ {} errores de sintaxis:\n", errs.len());
                                    for err in errs {
                                        msg.push_str(&format!("- Línea {}:{}: {}\n", err.span.line, err.span.col, err.message));
                                    }
                                    msg
                                }
                                Ok(program) => match Checker::check_program(&program) {
                                    Ok(()) => "✅ Verificación exitosa: 0 errores de tipos o capacidades.".to_string(),
                                    Err(errs) => {
                                        let mut msg = format!("❌ {} errores encontrados:\n", errs.len());
                                        for err in errs {
                                            if let Some(span) = err.span {
                                                msg.push_str(&format!("- Línea {}:{}: {}\n", span.line, span.col, err.message));
                                            } else {
                                                msg.push_str(&format!("- {}\n", err.message));
                                            }
                                        }
                                        msg
                                    }
                                }
                            }
                        };
                        json!({
                            "jsonrpc": "2.0",
                            "id": req_id,
                            "result": {
                                "content": [
                                    {
                                        "type": "text",
                                        "text": result_text
                                    }
                                ],
                                "isError": false
                            }
                        })
                    }
                    "link_build" => {
                        let build_res = match tokenize(source) {
                            Err(e) => json!({ "error": format!("Error léxico: {}", e.message) }),
                            Ok(tokens) => match parse(tokens) {
                                Err(errs) => json!({ "syntaxErrors": errs.iter().map(|e| e.to_string()).collect::<Vec<_>>() }),
                                Ok(program) => match Checker::check_program(&program) {
                                    Err(errs) => json!({ "typeErrors": errs.iter().map(|e| e.to_string()).collect::<Vec<_>>() }),
                                    Ok(()) => {
                                        let ts_contracts = ts_emit::emit_contract(&program).unwrap_or_default();
                                        let ts_client = ts_emit::emit_client(&program).unwrap_or_default();
                                        let ui_components = ui_emit::emit_components_tsx(&program);
                                        let mcp_tools = mcp_emit::emit_mcp_tools_json(&program);

                                        json!({
                                            "success": true,
                                            "artifacts": {
                                                "contract.d.ts": ts_contracts,
                                                "client.ts": ts_client,
                                                "components.tsx": ui_components,
                                                "mcp.json": mcp_tools
                                            }
                                        })
                                    }
                                }
                            }
                        };
                        json!({
                            "jsonrpc": "2.0",
                            "id": req_id,
                            "result": {
                                "content": [
                                    {
                                        "type": "text",
                                        "text": serde_json::to_string_pretty(&build_res).unwrap_or_default()
                                    }
                                ],
                                "isError": false
                            }
                        })
                    }
                    _ => json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "error": {
                            "code": -32601,
                            "message": format!("Herramienta desconocida: {}", tool_name)
                        }
                    })
                }
            }
            _ => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "error": {
                    "code": -32601,
                    "message": format!("Método desconocido: {}", method)
                }
            }),
        };

        let resp_str = serde_json::to_string(&response)?;
        writeln!(stdout, "{}", resp_str)?;
        stdout.flush()?;
    }

    Ok(())
}
