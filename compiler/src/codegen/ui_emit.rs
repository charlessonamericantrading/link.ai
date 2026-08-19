// Emisor de componentes Frontend para React / Solid TSX a partir de AST Link.ai
// Transforma `component Name(...) { state ... onMount ... view { ... } }` en TSX idiomático.

use crate::ast::*;

pub fn emit_components_tsx(program: &Program) -> String {
    let mut out = String::new();
    out.push_str("// Código generado automáticamente por linkc (Link.ai v0.2)\n");
    out.push_str("// Target: Frontend UI (React + TypeScript TSX)\n\n");
    out.push_str("import React, { useState, useEffect } from 'react';\n");
    out.push_str("import { Client } from '../client';\n\n");

    for item in &program.items {
        if let Item::Component(comp) = item {
            out.push_str(&emit_single_component(comp));
            out.push_str("\n\n");
        }
    }

    out
}

fn emit_single_component(comp: &ComponentDecl) -> String {
    let mut out = String::new();

    // 1. Props Interface
    let props_type_name = format!("{}Props", comp.name);
    out.push_str(&format!("export interface {} {{\n", props_type_name));
    for param in &comp.params {
        out.push_str(&format!("  {}: {};\n", param.name, render_type_expr(&param.ty)));
    }
    out.push_str("}\n\n");

    // 2. Component Function
    if comp.params.is_empty() {
        out.push_str(&format!("export function {}(_props: {}): React.ReactElement {{\n", comp.name, props_type_name));
    } else {
        out.push_str(&format!("export function {}(props: {}): React.ReactElement {{\n", comp.name, props_type_name));
        out.push_str("  const { ");
        for (i, p) in comp.params.iter().enumerate() {
            if i > 0 { out.push_str(", "); }
            out.push_str(&p.name);
        }
        out.push_str(" } = props;\n\n");
    }

    // 3. States
    for s in &comp.state {
        let ty_annotation = s.ty.as_ref().map(|t| format!("<{}>", render_type_expr(t))).unwrap_or_default();
        let init_val = s.init.as_ref().map(|e| render_expr(&e.node)).unwrap_or_else(|| "undefined as any".to_string());
        let setter_name = format!("set{}", capitalize(&s.name));
        out.push_str(&format!("  const [{}, {}] = useState{}({});\n", s.name, setter_name, ty_annotation, init_val));
    }

    if !comp.state.is_empty() {
        out.push('\n');
    }

    // 4. onMount -> useEffect
    if let Some(on_mount) = &comp.on_mount {
        out.push_str("  useEffect(() => {\n");
        out.push_str("    const __runMount = async () => {\n");
        for stmt in &on_mount.stmts {
            out.push_str(&format!("      {}\n", render_stmt(&stmt.node, &comp.state)));
        }
        out.push_str("    };\n");
        out.push_str("    __runMount();\n");
        out.push_str("  }, []);\n\n");
    }

    // 5. View -> Return JSX
    out.push_str("  return (\n");
    out.push_str(&render_view_node(&comp.view.root, 2, &comp.state));
    out.push_str("\n  );\n");
    out.push('}');

    out
}

fn render_view_node(node: &ViewNode, indent: usize, states: &[StateDecl]) -> String {
    let pad = "  ".repeat(indent);
    match node {
        ViewNode::Element(el) => {
            let mut out = format!("{}<{}", pad, el.tag);
            for attr in &el.attributes {
                match &attr.value {
                    JsxAttrValue::StringLit(s) => {
                        out.push_str(&format!(" {}=\"{}\"", attr.name, s));
                    }
                    JsxAttrValue::Expr(e) => {
                        out.push_str(&format!(" {}={{{}}}", attr.name, render_expr(&e.node)));
                    }
                }
            }
            if el.children.is_empty() {
                out.push_str(" />");
                out
            } else {
                out.push_str(">\n");
                for child in &el.children {
                    out.push_str(&render_view_node(child, indent + 1, states));
                    out.push('\n');
                }
                out.push_str(&format!("{}</{}>", pad, el.tag));
                out
            }
        }
        ViewNode::Text(t) => {
            format!("{}{}", pad, t)
        }
        ViewNode::Expr(e) => {
            format!("{}{{{}}}", pad, render_expr(&e.node))
        }
        ViewNode::If { cond, then_branch, else_branch } => {
            let mut out = format!("{}{{\n{}  ({}) ? (\n", pad, pad, render_expr(&cond.node));
            out.push_str(&render_view_node(then_branch, indent + 2, states));
            out.push_str(&format!("\n{}  ) : (\n", pad));
            if let Some(eb) = else_branch {
                out.push_str(&render_view_node(eb, indent + 2, states));
            } else {
                out.push_str(&format!("{}    null", pad));
            }
            out.push_str(&format!("\n{}  )\n{}}}", pad, pad));
            out
        }
        ViewNode::For { item, iter, body } => {
            let mut out = format!("{}{{\n{}  {}.map(({}, _idx) => (\n", pad, pad, render_expr(&iter.node), item);
            out.push_str(&render_view_node(body, indent + 2, states));
            out.push_str(&format!("\n{}  ))\n{}}}", pad, pad));
            out
        }
        ViewNode::Fragment(children) => {
            let mut out = format!("{}<>\n", pad);
            for child in children {
                out.push_str(&render_view_node(child, indent + 1, states));
                out.push('\n');
            }
            out.push_str(&format!("{}</>", pad));
            out
        }
    }
}

fn render_stmt(stmt: &Stmt, states: &[StateDecl]) -> String {
    match stmt {
        Stmt::Let { name, mutable, ty: _, value } => {
            let kw = if *mutable { "let" } else { "const" };
            format!("{} {} = {};", kw, name, render_expr(&value.node))
        }
        Stmt::Assign { name, value } => {
            if states.iter().any(|s| &s.name == name) {
                format!("set{}({});", capitalize(name), render_expr(&value.node))
            } else {
                format!("{} = {};", name, render_expr(&value.node))
            }
        }
        Stmt::Return(None) => "return;".to_string(),
        Stmt::Return(Some(e)) => format!("return {};", render_expr(&e.node)),
        Stmt::Expr(e) => format!("{};", render_expr(&e.node)),
        Stmt::While { cond, body } => {
            let mut out = format!("while ({}) {{\n", render_expr(&cond.node));
            for s in &body.stmts {
                out.push_str(&format!("  {}\n", render_stmt(&s.node, states)));
            }
            out.push('}');
            out
        }
    }
}

fn render_expr(expr: &Expr) -> String {
    match expr {
        Expr::Int(n) => n.to_string(),
        Expr::Float(f) => f.to_string(),
        Expr::Str(s) => format!("\"{}\"", s),
        Expr::Bool(b) => b.to_string(),
        Expr::Null => "null".to_string(),
        Expr::Ident(name) => name.clone(),
        Expr::FieldAccess { base, field } => format!("{}.{}", render_expr(&base.node), field),
        Expr::Call { callee, args } => {
            let args_rendered = args.iter().map(|a| render_expr(&a.node)).collect::<Vec<_>>().join(", ");
            format!("{}({})", render_expr(&callee.node), args_rendered)
        }
        Expr::ArrayLit(items) => {
            let items_str = items.iter().map(|i| render_expr(&i.node)).collect::<Vec<_>>().join(", ");
            format!("[{}]", items_str)
        }
        Expr::Index { base, index } => format!("{}[{}]", render_expr(&base.node), render_expr(&index.node)),
        Expr::TupleLit(items) => {
            let items_str = items.iter().map(|i| render_expr(&i.node)).collect::<Vec<_>>().join(", ");
            format!("[{}]", items_str)
        }
        Expr::TupleIndex { base, index } => format!("{}[{}]", render_expr(&base.node), index),
        Expr::StructLit { name: _, variant: _, fields } => {
            let fields_str = fields
                .iter()
                .map(|(k, v)| format!("{}: {}", k, render_expr(&v.node)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{{ {} }}", fields_str)
        }
        Expr::If { cond, then_block, else_block } => {
            let then_val = then_block.tail.as_ref().map(|t| render_expr(&t.node)).unwrap_or_else(|| "undefined".to_string());
            let else_val = else_block.tail.as_ref().map(|t| render_expr(&t.node)).unwrap_or_else(|| "undefined".to_string());
            format!("({} ? {} : {})", render_expr(&cond.node), then_val, else_val)
        }
        Expr::Match { scrutinee: _, arms: _ } => "/* match */".to_string(),
        Expr::Binary { op, left, right } => {
            let op_str = match op {
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                BinaryOp::Rem => "%",
                BinaryOp::Eq => "===",
                BinaryOp::NotEq => "!==",
                BinaryOp::Lt => "<",
                BinaryOp::LtEq => "<=",
                BinaryOp::Gt => ">",
                BinaryOp::GtEq => ">=",
                BinaryOp::And => "&&",
                BinaryOp::Or => "||",
                BinaryOp::NullCoalesce => "??",
            };
            format!("({} {} {})", render_expr(&left.node), op_str, render_expr(&right.node))
        }
        Expr::Unary { op, operand } => {
            let op_str = match op {
                UnaryOp::Neg => "-",
                UnaryOp::Not => "!",
            };
            format!("{}{}", op_str, render_expr(&operand.node))
        }
        Expr::Await(operand) => format!("await {}", render_expr(&operand.node)),
        Expr::Paren(inner) => format!("({})", render_expr(&inner.node)),
        Expr::Closure { params, body } => {
            let params_str = params.iter().map(|p| p.name.clone()).collect::<Vec<_>>().join(", ");
            let tail_str = body.tail.as_ref().map(|t| render_expr(&t.node)).unwrap_or_else(|| "undefined".to_string());
            format!("({}) => {}", params_str, tail_str)
        }
    }
}

fn render_type_expr(ty: &TypeExpr) -> String {
    match ty {
        TypeExpr::Named(name, args, _) => {
            let ts_name = match name.as_str() {
                "Int" | "Float" => "number",
                "Int64" => "string",
                "String" | "Uuid" | "Timestamp" => "string",
                "Bool" => "boolean",
                "Void" => "void",
                other => other,
            };
            if args.is_empty() {
                ts_name.to_string()
            } else {
                let args_str = args.iter().map(render_type_expr).collect::<Vec<_>>().join(", ");
                format!("{}<{}>", ts_name, args_str)
            }
        }
        TypeExpr::Struct(fields) => {
            let mut out = "{ ".to_string();
            for (i, f) in fields.iter().enumerate() {
                if i > 0 { out.push_str("; "); }
                let opt = if f.optional { "?" } else { "" };
                out.push_str(&format!("{}{}: {}", f.name, opt, render_type_expr(&f.ty)));
            }
            out.push_str(" }");
            out
        }
        TypeExpr::Optional(inner) => format!("{} | null", render_type_expr(inner)),
        TypeExpr::List(inner) => format!("{}[]", render_type_expr(inner)),
        TypeExpr::Tuple(items) => {
            let items_str = items.iter().map(render_type_expr).collect::<Vec<_>>().join(", ");
            format!("[{}]", items_str)
        }
        TypeExpr::Function(params, ret) => {
            let params_str = params.iter().map(render_type_expr).collect::<Vec<_>>().join(", ");
            format!("({}) => {}", params_str, render_type_expr(ret))
        }
        TypeExpr::Union(members) => {
            members.iter().map(render_type_expr).collect::<Vec<_>>().join(" | ")
        }
        TypeExpr::Map(k, v) => format!("Record<{}, {}>", render_type_expr(k), render_type_expr(v)),
    }
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        None => String::new(),
        Some(f) => f.to_uppercase().collect::<String>() + chars.as_str(),
    }
}
