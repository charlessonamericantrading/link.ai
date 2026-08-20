// Emisor de componentes Frontend para React / Solid TSX a partir de AST Link.ai
// Transforma `component Name(...) { state ... onMount ... view { ... } }` en TSX idiomático.
//
// ## El bug que motivó esta reescritura
//
// Antes de esta ronda, este módulo trataba una llamada `Service.rpc(args)`
// dentro de un `component` como una llamada de función JS cualquiera:
// `callee(args)` textual, sin `await`, sin importar ni instanciar el
// cliente RPC real (`gen/<app>/client.ts`, que SÍ existe y funciona). El
// import de cabecera (`import { Client } from '../client'`) tampoco
// resolvía a nada exportado de verdad. El resultado: todo `.tsx` generado
// con un componente que llama a un servicio no compilaba en TypeScript, y
// aunque hubiera compilado, `setState(Service.rpc())` habría guardado una
// `Promise` sin resolver en el estado, no el dato.
//
// Encima, `Expr::Closure` solo renderizaba `body.tail` -- una closure de
// SOLO sentencias (el caso típico de un `onClick`, que hace algo y no
// devuelve nada) perdía el cuerpo entero y quedaba `() => undefined`.
//
// Esta reescritura corrige ambas cosas: detecta `Service.member(...)`
// contra la tabla de servicios del programa (mismo criterio que usa
// `effect_infer.rs` para la frontera RPC del sistema de capacidades -- ver
// docs/capabilities.md §5), la traduce a `await <cliente>.member(...)`
// contra una instancia real construida con el factory de `client.ts`, y
// marca `async` cualquier función/closure que la contenga. Verificado
// manualmente con `npx tsc --noEmit` sobre la salida de los 4 ejemplos del
// repo antes de dar esto por terminado.
//
// ## Lo que sigue sin traducirse (límite real, no escondido)
//
// `.length()`, `.take(n)`, `.contains`/`.toUpper`/`.toLower`, y los módulos
// `math`/`json` completos ya se traducen (ver `js_builtin_module`/
// `js_method_rename` más abajo). Lo que sigue sin mapear es `crypto.*`
// (necesitaría la Web Crypto API real, que es ASYNC), `base64.*`
// (necesitaría manejo explícito de UTF-8, `btoa`/`atob` nativos no
// alcanzan) y `env.*` (sin equivalente real dentro de un bundle de
// navegador sin una convención de inyección en build-time que este
// compilador no modela todavía) -- una llamada a cualquiera de esos tres
// dentro de un `component` hoy se emite tal cual y no compila. Documentado
// en el doc comment de `js_builtin_module` para que el próximo que lo
// encuentre no lo redescubra desde cero.

use crate::ast::*;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

/// Nombre de servicio -> nombres de sus miembros (`rpc`/`stream`).
/// `BTreeMap`/`BTreeSet` (no `HashMap`/`HashSet`) a propósito: el orden de
/// iteración entra en el código generado (imports, instanciación de
/// clientes) y tiene que ser estable entre corridas, no depender de un
/// hash.
type ServiceIndex = BTreeMap<String, BTreeSet<String>>;

fn build_service_index(program: &Program) -> ServiceIndex {
    let mut index = ServiceIndex::new();
    for item in &program.items {
        if let Item::Service(s) = item {
            let members = s
                .members
                .iter()
                .map(|m| {
                    let (Member::Rpc(r) | Member::Stream(r)) = m;
                    r.name.clone()
                })
                .collect();
            index.insert(s.name.clone(), members);
        }
    }
    index
}

/// Nombres de tipo NO primitivos referenciados en cualquier posición de tipo
/// del programa (params/state de TODOS los componentes) -- lo que
/// `components.tsx` necesita importar de `./contract` para que las props
/// (`Lead`, `LeadStatus`, ...) resuelvan a algo real en vez de a un nombre
/// libre que TypeScript no puede encontrar. Antes de esta ronda no se
/// importaba ningún tipo de dominio: cualquier componente con una prop
/// `lead: Lead` no compilaba.
fn collect_referenced_type_names(program: &Program, out: &mut BTreeSet<String>) {
    fn walk(ty: &TypeExpr, out: &mut BTreeSet<String>) {
        match ty {
            TypeExpr::Named(name, args, _) => {
                if !matches!(name.as_str(), "Int" | "Int64" | "Float" | "String" | "Bool" | "Void" | "Uuid" | "Timestamp") {
                    out.insert(name.clone());
                }
                for a in args {
                    walk(a, out);
                }
            }
            TypeExpr::Struct(fields) => {
                for f in fields {
                    walk(&f.ty, out);
                }
            }
            TypeExpr::Optional(inner) | TypeExpr::List(inner) => walk(inner, out),
            TypeExpr::Tuple(items) | TypeExpr::Union(items) => {
                for i in items {
                    walk(i, out);
                }
            }
            TypeExpr::Function(params, ret) => {
                for p in params {
                    walk(p, out);
                }
                walk(ret, out);
            }
            TypeExpr::Map(k, v) => {
                walk(k, out);
                walk(v, out);
            }
        }
    }
    for item in &program.items {
        if let Item::Component(c) = item {
            for p in &c.params {
                walk(&p.ty, out);
            }
            for s in &c.state {
                if let Some(t) = &s.ty {
                    walk(t, out);
                }
            }
        }
    }
}

/// Enums cuyas variantes son TODAS unitarias (sin campos) -- mismo criterio
/// que `ts_emit.rs::is_simple_enum`, duplicado acá porque este módulo
/// trabaja directo sobre el AST (como el resto del archivo) y no recibe un
/// `Checker` construido. Un enum "simple" viaja por el cable como un string
/// plano (`"Qualified"`); cualquier otro, como `{ type: "Qualified", ... }`
/// -- ver `render_struct_lit`.
fn build_simple_enum_index(program: &Program) -> BTreeSet<String> {
    program
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Enum(e) if e.variants.iter().all(|v| v.fields.is_none()) => Some(e.name.clone()),
            _ => None,
        })
        .collect()
}

/// Contexto de una sola pasada de render sobre UN componente. `used_services`
/// se llena a medida que se recorren state/onMount/view -- una llamada
/// `Service.rpc()` en cualquiera de los tres registra el servicio acá, y
/// eso es lo que decide, DESPUÉS de renderizar todo el cuerpo, para qué
/// servicios hace falta una instancia real de cliente al principio de la
/// función (ver `emit_single_component`).
struct RenderCtx<'a> {
    services: &'a ServiceIndex,
    simple_enums: &'a BTreeSet<String>,
    used_services: RefCell<BTreeSet<String>>,
}

/// URL base del backend para los clientes RPC instanciados dentro de un
/// componente. Mismo valor que ya usa `templates/frontend/src/main.ts` y
/// `templates/PROJECT_README.md` (`linkc serve main.link 8787`) -- no es
/// configurable todavía; ese es un límite real, no un descuido: hace falta
/// una historia de configuración de entorno (`Env.getPublic`, ver
/// `effects.rs`) para que esto deje de ser un literal.
const API_BASE_URL: &str = "http://localhost:8787";

pub fn emit_components_tsx(program: &Program) -> String {
    let services = build_service_index(program);
    let simple_enums = build_simple_enum_index(program);

    // Solo lo que `./contract` de verdad exporta (`type`/`enum` de nivel de
    // programa) -- intersección con lo referenciado, para no importar un
    // nombre que no existe ahí (ej. un `TypeParam` de un genérico).
    let declared_types: BTreeSet<String> = program
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Type(t) => Some(t.name.clone()),
            Item::Enum(e) => Some(e.name.clone()),
            _ => None,
        })
        .collect();
    let mut referenced = BTreeSet::new();
    collect_referenced_type_names(program, &mut referenced);
    let needed_types: BTreeSet<String> = referenced.intersection(&declared_types).cloned().collect();

    let mut out = String::new();
    out.push_str("// Código generado automáticamente por linkc (Link.ai v0.2)\n");
    out.push_str("// Target: Frontend UI (React + TypeScript TSX)\n\n");
    out.push_str("import React, { useState, useEffect, useMemo } from 'react';\n");
    if !needed_types.is_empty() {
        let names = needed_types.iter().cloned().collect::<Vec<_>>().join(", ");
        out.push_str(&format!("import type {{ {names} }} from './contract';\n"));
    }
    // Import incondicional del factory de cada servicio declarado -- más
    // simple y siempre correcto que rastrear qué componente usa cuál
    // (`noUnusedLocals` no está activado en templates/frontend/tsconfig.json,
    // así que un import sin usar no rompe la compilación).
    for name in services.keys() {
        out.push_str(&format!("import {{ create{name}Client }} from './client';\n"));
    }
    if !services.is_empty() {
        out.push_str(&format!("\nconst API_BASE_URL = \"{API_BASE_URL}\";\n"));
    }
    out.push('\n');

    for item in &program.items {
        if let Item::Component(comp) = item {
            out.push_str(&emit_single_component(comp, &services, &simple_enums));
            out.push_str("\n\n");
        }
    }

    out
}

fn emit_single_component(comp: &ComponentDecl, services: &ServiceIndex, simple_enums: &BTreeSet<String>) -> String {
    let ctx = RenderCtx { services, simple_enums, used_services: RefCell::new(BTreeSet::new()) };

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

    // 3. States (rendered first so `used_services` below reflects only
    //    onMount/view -- un state init llamando a un rpc directo no está
    //    soportado hoy: ver la nota sobre inicializadores async más abajo).
    let mut states_html = String::new();
    for s in &comp.state {
        let ty_annotation = s.ty.as_ref().map(|t| format!("<{}>", render_type_expr(t))).unwrap_or_default();
        let init_val = s.init.as_ref().map(|e| render_expr(&e.node, &comp.state, &ctx)).unwrap_or_else(|| "undefined as any".to_string());
        let setter_name = format!("set{}", capitalize(&s.name));
        states_html.push_str(&format!("  const [{}, {}] = useState{}({});\n", s.name, setter_name, ty_annotation, init_val));
    }

    // 4. onMount -> useEffect
    let mut on_mount_html = String::new();
    if let Some(on_mount) = &comp.on_mount {
        on_mount_html.push_str("  useEffect(() => {\n");
        on_mount_html.push_str("    const __runMount = async () => {\n");
        for stmt in &on_mount.stmts {
            on_mount_html.push_str(&format!("      {}\n", render_stmt(&stmt.node, &comp.state, &ctx)));
        }
        on_mount_html.push_str("    };\n");
        on_mount_html.push_str("    __runMount();\n");
        on_mount_html.push_str("  }, []);\n\n");
    }

    // 5. View -> Return JSX
    let view_html = render_view_node(&comp.view.root, 2, &comp.state, &ctx);

    // 6. Clientes RPC reales -- recién acá, con state/onMount/view ya
    //    recorridos, `used_services` está completo. Van antes de los
    //    `useState` en el texto final: son la fuente de datos, no estado
    //    local.
    let used = ctx.used_services.into_inner();
    if !used.is_empty() {
        for service in &used {
            out.push_str(&format!(
                "  const {} = useMemo(() => create{}Client(API_BASE_URL), []);\n",
                client_var_name(service),
                service
            ));
        }
        out.push('\n');
    }

    out.push_str(&states_html);
    if !comp.state.is_empty() {
        out.push('\n');
    }
    out.push_str(&on_mount_html);

    out.push_str("  return (\n");
    out.push_str(&view_html);
    out.push_str("\n  );\n");
    out.push('}');

    out
}

/// `CrmService` -> `crmServiceClient`: nombre de la variable local que
/// sostiene la instancia del cliente RPC de ese servicio.
fn client_var_name(service_name: &str) -> String {
    format!("{}Client", decapitalize(service_name))
}

fn decapitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        None => String::new(),
        Some(f) => f.to_lowercase().collect::<String>() + chars.as_str(),
    }
}

/// `class` y `for` son atributos HTML válidos pero palabras reservadas de
/// JS -- React los expone bajo otro nombre (`className`, `htmlFor`). Sin
/// esto, cada elemento del árbol de vista con `class="..."` fallaba contra
/// los tipos reales de `@types/react` (`Property 'class' does not exist...
/// Did you mean 'className'?`), verificado con `npx tsc --noEmit` sobre
/// los 4 ejemplos del repo -- eran, con diferencia, el error más frecuente
/// de toda la salida generada.
fn react_attr_name(name: &str) -> &str {
    match name {
        "class" => "className",
        "for" => "htmlFor",
        other => other,
    }
}

fn render_view_node(node: &ViewNode, indent: usize, states: &[StateDecl], ctx: &RenderCtx) -> String {
    let pad = "  ".repeat(indent);
    match node {
        ViewNode::Element(el) => {
            let mut out = format!("{}<{}", pad, el.tag);
            for attr in &el.attributes {
                let name = react_attr_name(&attr.name);
                match &attr.value {
                    JsxAttrValue::StringLit(s) => {
                        out.push_str(&format!(" {}=\"{}\"", name, s));
                    }
                    JsxAttrValue::Expr(e) => {
                        let rendered = render_on_change_closure(attr.name.as_str(), &e.node, states, ctx)
                            .unwrap_or_else(|| render_expr(&e.node, states, ctx));
                        out.push_str(&format!(" {}={{{}}}", name, rendered));
                    }
                }
            }
            if el.children.is_empty() {
                out.push_str(" />");
                out
            } else {
                out.push_str(">\n");
                for child in &el.children {
                    out.push_str(&render_view_node(child, indent + 1, states, ctx));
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
            format!("{}{{{}}}", pad, render_expr(&e.node, states, ctx))
        }
        ViewNode::If { cond, then_branch, else_branch } => {
            let mut out = format!("{}{{\n{}  ({}) ? (\n", pad, pad, render_expr(&cond.node, states, ctx));
            out.push_str(&render_view_node(then_branch, indent + 2, states, ctx));
            out.push_str(&format!("\n{}  ) : (\n", pad));
            if let Some(eb) = else_branch {
                out.push_str(&render_view_node(eb, indent + 2, states, ctx));
            } else {
                out.push_str(&format!("{}    null", pad));
            }
            out.push_str(&format!("\n{}  )\n{}}}", pad, pad));
            out
        }
        ViewNode::For { item, iter, body } => {
            let mut out = format!("{}{{\n{}  {}.map(({}, _idx) => (\n", pad, pad, render_expr(&iter.node, states, ctx), item);
            out.push_str(&render_view_node(body, indent + 2, states, ctx));
            out.push_str(&format!("\n{}  ))\n{}}}", pad, pad));
            out
        }
        ViewNode::Fragment(children) => {
            let mut out = format!("{}<>\n", pad);
            for child in children {
                out.push_str(&render_view_node(child, indent + 1, states, ctx));
                out.push('\n');
            }
            out.push_str(&format!("{}</>", pad));
            out
        }
    }
}

fn render_stmt(stmt: &Stmt, states: &[StateDecl], ctx: &RenderCtx) -> String {
    match stmt {
        Stmt::Let { name, mutable, ty: _, value } => {
            let kw = if *mutable { "let" } else { "const" };
            format!("{} {} = {};", kw, name, render_expr(&value.node, states, ctx))
        }
        Stmt::Assign { name, value } => {
            if states.iter().any(|s| &s.name == name) {
                format!("set{}({});", capitalize(name), render_expr(&value.node, states, ctx))
            } else {
                format!("{} = {};", name, render_expr(&value.node, states, ctx))
            }
        }
        Stmt::Return(None) => "return;".to_string(),
        Stmt::Return(Some(e)) => format!("return {};", render_expr(&e.node, states, ctx)),
        Stmt::Expr(e) => format!("{};", render_expr(&e.node, states, ctx)),
        Stmt::While { cond, body } => {
            let mut out = format!("while ({}) {{\n", render_expr(&cond.node, states, ctx));
            for s in &body.stmts {
                out.push_str(&format!("  {}\n", render_stmt(&s.node, states, ctx)));
            }
            out.push('}');
            out
        }
        // `parallel` (Bloque B v0) es una construcción del intérprete
        // (hilos de SO reales) -- el checker lo prohíbe fuera de un `fn`/
        // `rpc`/`agent` (nunca dentro de un `component`, ver
        // checker.rs::check_parallel_stmt), así que un programa que
        // compiló nunca llega hasta acá con uno de estos. El comentario es
        // un placeholder sintácticamente válido en JS, no un error --
        // mismo criterio que `Expr::Match => "/* match */"` más abajo.
        Stmt::Parallel { .. } => "/* parallel no soportado dentro de un component */".to_string(),
    }
}

/// Si `callee` es `Servicio.miembro` y `Servicio` es un servicio real del
/// programa (no chequea shadowing local -- ver la nota de módulo: es un
/// límite deliberado de este codegen, no del sistema de capacidades, que sí
/// lo verifica en `effect_infer.rs`), devuelve el nombre del servicio.
/// Módulos builtin de Link.ai con equivalente directo y SEGURO en JS --
/// nunca async, nunca necesita una librería aparte. Solo `math`/`json`: los
/// nombres de método ya coinciden 1:1, cambia únicamente la capitalización
/// del módulo (Link usa minúscula, JS usa `Math`/`JSON`).
///
/// `crypto`/`base64`/`env` NO están acá a propósito, no por olvido:
/// - `crypto.hashSha256`/`hashPassword`/etc necesitarían la Web Crypto API
///   real (`crypto.subtle.digest`), que es ASYNC -- el mismo problema que
///   ya resolvió el puente de RPC más arriba en este archivo, pero acá
///   para un método builtin en vez de una llamada a servicio. No
///   implementado todavía.
/// - `base64.encode`/`decode` necesitarían manejo explícito de UTF-8
///   (`btoa`/`atob` nativos solo son seguros para Latin1); implementarlo
///   mal sería peor que no implementarlo.
/// - `env.*` no tiene ningún equivalente real dentro de un bundle de
///   navegador sin una convención de inyección en build-time (tipo
///   `import.meta.env.VITE_*`) que este compilador no modela todavía.
///
/// Los tres se emiten tal cual si se usan dentro de un `component` y no
/// compilan -- documentado como límite real, no escondido.
fn js_builtin_module(name: &str) -> Option<&'static str> {
    match name {
        "math" => Some("Math"),
        "json" => Some("JSON"),
        _ => None,
    }
}

/// Métodos de `String`/`List` (GRAMMAR.md §3.8) cuyo nombre en Link.ai no
/// coincide con el de JS pero existen con comportamiento idéntico bajo
/// otro nombre.
fn js_method_rename(link_method: &str) -> Option<&'static str> {
    match link_method {
        "contains" => Some("includes"),
        "toUpper" => Some("toUpperCase"),
        "toLower" => Some("toLowerCase"),
        _ => None,
    }
}

fn rpc_target<'e>(callee: &'e Expr, ctx: &RenderCtx) -> Option<&'e str> {
    let Expr::FieldAccess { base, field } = callee else { return None };
    let Expr::Ident(name) = &base.node else { return None };
    let members = ctx.services.get(name)?;
    members.contains(field).then_some(name.as_str())
}

/// `true` si `e` -- sin bajar a un `Expr::Closure` anidado, que es su
/// propio scope de función -- contiene una llamada a un rpc. Determina si
/// la función/closure que contiene DIRECTAMENTE a `e` necesita `async`.
fn expr_needs_async(e: &Expr, ctx: &RenderCtx) -> bool {
    match e {
        Expr::Call { callee, args } => {
            rpc_target(&callee.node, ctx).is_some() || args.iter().any(|a| expr_needs_async(&a.node, ctx)) || expr_needs_async(&callee.node, ctx)
        }
        Expr::FieldAccess { base, .. } | Expr::TupleIndex { base, .. } => expr_needs_async(&base.node, ctx),
        Expr::Index { base, index } => expr_needs_async(&base.node, ctx) || expr_needs_async(&index.node, ctx),
        Expr::ArrayLit(items) | Expr::TupleLit(items) => items.iter().any(|i| expr_needs_async(&i.node, ctx)),
        Expr::StructLit { fields, .. } => fields.iter().any(|(_, v)| expr_needs_async(&v.node, ctx)),
        Expr::If { cond, then_block, else_block } => {
            expr_needs_async(&cond.node, ctx) || block_needs_async(then_block, ctx) || block_needs_async(else_block, ctx)
        }
        Expr::Binary { left, right, .. } => expr_needs_async(&left.node, ctx) || expr_needs_async(&right.node, ctx),
        Expr::Unary { operand, .. } => expr_needs_async(&operand.node, ctx),
        Expr::Await(inner) | Expr::Paren(inner) => expr_needs_async(&inner.node, ctx),
        // Una closure anidada es su propio scope: si ELLA necesita async,
        // se marca a sí misma cuando se renderiza -- no obliga a la función
        // que la contiene.
        Expr::Closure { .. } => false,
        Expr::Match { .. } => false,
        Expr::Int(_) | Expr::Float(_) | Expr::Str(_) | Expr::Bool(_) | Expr::Null | Expr::Ident(_) => false,
    }
}

fn block_needs_async(block: &Block, ctx: &RenderCtx) -> bool {
    block.stmts.iter().any(|s| stmt_needs_async(&s.node, ctx)) || block.tail.as_ref().is_some_and(|t| expr_needs_async(&t.node, ctx))
}

fn stmt_needs_async(stmt: &Stmt, ctx: &RenderCtx) -> bool {
    match stmt {
        Stmt::Let { value, .. } | Stmt::Assign { value, .. } | Stmt::Expr(value) => expr_needs_async(&value.node, ctx),
        Stmt::Return(Some(e)) => expr_needs_async(&e.node, ctx),
        Stmt::Return(None) => false,
        Stmt::While { cond, body } => expr_needs_async(&cond.node, ctx) || block_needs_async(body, ctx),
        // Nunca aparece dentro de un `component` en un programa que
        // compiló -- ver la nota en `render_stmt`.
        Stmt::Parallel { .. } => false,
    }
}

fn render_expr(expr: &Expr, states: &[StateDecl], ctx: &RenderCtx) -> String {
    match expr {
        Expr::Int(n) => n.to_string(),
        Expr::Float(f) => f.to_string(),
        Expr::Str(s) => format!("\"{}\"", s),
        Expr::Bool(b) => b.to_string(),
        Expr::Null => "null".to_string(),
        Expr::Ident(name) => name.clone(),
        Expr::FieldAccess { base, field } => format!("{}.{}", render_expr(&base.node, states, ctx), field),
        Expr::Call { callee, args } => {
            if let Some(service) = rpc_target(&callee.node, ctx) {
                ctx.used_services.borrow_mut().insert(service.to_string());
                let Expr::FieldAccess { field, .. } = &callee.node else { unreachable!() };
                let args_rendered = args.iter().map(|a| render_expr(&a.node, states, ctx)).collect::<Vec<_>>().join(", ");
                return format!("await {}.{}({})", client_var_name(service), field, args_rendered);
            }
            if let Expr::FieldAccess { base, field } = &callee.node {
                // Módulo builtin global (`math.sqrt(...)`, `json.parse(...)`)
                // -- el nombre del módulo cambia (Link usa minúscula, JS
                // `Math`/`JSON` van en mayúscula), los métodos ya coinciden
                // 1:1 en nombre y firma. Antes de esto, `math.sqrt(4.0)`
                // se emitía tal cual -- `math` no existe en JS, ni siquiera
                // llegaba a fallar por el método, fallaba por el módulo.
                if let Expr::Ident(module) = &base.node {
                    if let Some(js_module) = js_builtin_module(module) {
                        let args_rendered = args.iter().map(|a| render_expr(&a.node, states, ctx)).collect::<Vec<_>>().join(", ");
                        return format!("{js_module}.{field}({args_rendered})");
                    }
                }
                // `.length()` (String Y List, GRAMMAR.md §3.8) -- JS solo
                // tiene `.length` como propiedad, nunca como método.
                if field == "length" && args.is_empty() {
                    return format!("{}.length", render_expr(&base.node, states, ctx));
                }
                // Métodos de instancia cuyo nombre no coincide con el de JS
                // pero que existen con comportamiento idéntico bajo otro
                // nombre (`contains`/`toUpper`/`toLower`) -- ver
                // `js_method_rename`. `startsWith`/`endsWith`/`trim`/
                // `toString`/`filter`/`map`/`join`/`reverse` ya coinciden
                // de nombre con JS, no necesitan nada acá.
                if let Some(js_method) = js_method_rename(field) {
                    let args_rendered = args.iter().map(|a| render_expr(&a.node, states, ctx)).collect::<Vec<_>>().join(", ");
                    return format!("{}.{js_method}({args_rendered})", render_expr(&base.node, states, ctx));
                }
                // `.take(n)` -- JS no tiene un equivalente de nombre igual
                // para "los primeros n elementos"; `.slice(0, n)` es la
                // forma real.
                if field == "take" {
                    if let [n] = args.as_slice() {
                        return format!("{}.slice(0, {})", render_expr(&base.node, states, ctx), render_expr(&n.node, states, ctx));
                    }
                }
            }
            let args_rendered = args.iter().map(|a| render_expr(&a.node, states, ctx)).collect::<Vec<_>>().join(", ");
            format!("{}({})", render_expr(&callee.node, states, ctx), args_rendered)
        }
        Expr::ArrayLit(items) => {
            let items_str = items.iter().map(|i| render_expr(&i.node, states, ctx)).collect::<Vec<_>>().join(", ");
            format!("[{}]", items_str)
        }
        Expr::Index { base, index } => format!("{}[{}]", render_expr(&base.node, states, ctx), render_expr(&index.node, states, ctx)),
        Expr::TupleLit(items) => {
            let items_str = items.iter().map(|i| render_expr(&i.node, states, ctx)).collect::<Vec<_>>().join(", ");
            format!("[{}]", items_str)
        }
        Expr::TupleIndex { base, index } => format!("{}[{}]", render_expr(&base.node, states, ctx), index),
        Expr::StructLit { name, variant, fields } => render_struct_lit(name, variant, fields, states, ctx),
        Expr::If { cond, then_block, else_block } => {
            let then_val = then_block.tail.as_ref().map(|t| render_expr(&t.node, states, ctx)).unwrap_or_else(|| "undefined".to_string());
            let else_val = else_block.tail.as_ref().map(|t| render_expr(&t.node, states, ctx)).unwrap_or_else(|| "undefined".to_string());
            format!("({} ? {} : {})", render_expr(&cond.node, states, ctx), then_val, else_val)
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
            format!("({} {} {})", render_expr(&left.node, states, ctx), op_str, render_expr(&right.node, states, ctx))
        }
        Expr::Unary { op, operand } => {
            let op_str = match op {
                UnaryOp::Neg => "-",
                UnaryOp::Not => "!",
            };
            format!("{}{}", op_str, render_expr(&operand.node, states, ctx))
        }
        Expr::Await(operand) => format!("await {}", render_expr(&operand.node, states, ctx)),
        Expr::Paren(inner) => format!("({})", render_expr(&inner.node, states, ctx)),
        Expr::Closure { params, body } => render_closure(params, body, states, ctx),
    }
}

/// `LeadStatus.Qualified {}` -- una construcción de variante de enum -- NO
/// es lo mismo que `User { id: 0, name: n }` -- un struct literal plano.
/// El wire format depende de si el ENUM es "simple" (todas sus variantes
/// sin campos, ver `build_simple_enum_index`): un enum simple viaja como
/// string (`"Qualified"`, ver `ts_emit.rs::is_simple_enum` y el
/// `isLeadStatus` generado en `validators.ts`); cualquier otro, como unión
/// discriminada (`{ type: "Qualified", ...campos }`, ver `isValidationError`
/// en el mismo archivo). Antes de esta ronda, esta rama descartaba `name` Y
/// `variant` sin condición -- `LeadStatus.Qualified {}` se emitía como `{}`
/// pelado, sin el discriminante, rompiendo tanto el tipo TS (`LeadStatus`
/// es un string union, no un objeto) como el validador runtime del cliente.
fn render_struct_lit(
    name: &str,
    variant: &Option<String>,
    fields: &[(String, Spanned<Expr>)],
    states: &[StateDecl],
    ctx: &RenderCtx,
) -> String {
    let fields_str = fields.iter().map(|(k, v)| format!("{}: {}", k, render_expr(&v.node, states, ctx))).collect::<Vec<_>>().join(", ");
    match variant {
        Some(v) if ctx.simple_enums.contains(name) => format!("\"{v}\""),
        Some(v) => {
            let tag = format!("type: \"{v}\"");
            if fields.is_empty() {
                format!("{{ {tag} }}")
            } else {
                format!("{{ {tag}, {fields_str} }}")
            }
        }
        None => format!("{{ {} }}", fields_str),
    }
}

/// `onChange={|value: String| { ... }}` (GRAMMAR.md/SPEC.md ejemplos del
/// checkbox y del input de texto) modela el handler como si recibiera el
/// VALOR ya resuelto -- no el evento crudo del DOM. React entrega un
/// `ChangeEvent<HTMLInputElement>`, cuyo valor real está en
/// `.target.value` (o `.target.checked` para un checkbox). Sin este puente,
/// `newTitle = value;` dentro del closure terminaba asignando el objeto
/// evento entero al estado -- compilaba a `setNewTitle(e)` con `e` siendo
/// el `ChangeEvent`, no el string (`TS2345`, confirmado con `npx tsc
/// --noEmit`).
///
/// Solo aplica a la cláusula `onChange` (nunca a `onClick` y similares,
/// que si reciben el evento crudo sin traducir -- ningún ejemplo del repo
/// lee campos del evento ahí, y el checker no distingue "manejadores de
/// evento" como categoría propia). El tipo declarado del ÚNICO parámetro
/// decide qué extraer: `Bool` -> `.checked`, cualquier otro tipo -> `.value`
/// (`String` es el caso real hoy; el resto de HTML expone su valor como
/// string igual, así que es el fallback razonable). Sin anotación de tipo
/// en el parámetro no hay forma de decidir -- se cae al render genérico
/// (`None`, ver el call site en `render_view_node`), documentado como
/// límite en vez de adivinar.
fn render_on_change_closure(attr_name: &str, expr: &Expr, states: &[StateDecl], ctx: &RenderCtx) -> Option<String> {
    if attr_name != "onChange" {
        return None;
    }
    let Expr::Closure { params, body } = expr else { return None };
    let [p] = params.as_slice() else { return None };
    let extract = match &p.ty {
        Some(TypeExpr::Named(name, _, _)) if name == "Bool" => "__domEvent.target.checked",
        Some(_) => "__domEvent.target.value",
        None => return None,
    };
    let needs_async = block_needs_async(body, ctx);
    let async_kw = if needs_async { "async " } else { "" };
    // Parámetro externo sintético (`__domEvent`, no `e`): el autor del
    // `.link` puede haber elegido `e` como nombre de SU parámetro (pasa en
    // `todo_app.link`) -- reusar ese nombre para el evento crudo chocaría
    // (`const e = e.target...`, un error de sintaxis real, no solo de
    // shadowing).
    let mut out = format!("{async_kw}(__domEvent) => {{\n  const {} = {};\n", p.name, extract);
    for stmt in &body.stmts {
        out.push_str(&format!("  {}\n", render_stmt(&stmt.node, states, ctx)));
    }
    if let Some(tail) = &body.tail {
        out.push_str(&format!("  return {};\n", render_expr(&tail.node, states, ctx)));
    }
    out.push('}');
    Some(out)
}

fn render_closure(params: &[ClosureParam], body: &Block, states: &[StateDecl], ctx: &RenderCtx) -> String {
    let params_str = params.iter().map(|p| p.name.clone()).collect::<Vec<_>>().join(", ");
    let needs_async = block_needs_async(body, ctx);
    let async_kw = if needs_async { "async " } else { "" };

    // Forma concisa: sin sentencias, una sola expresión de cola, sin
    // llamadas a rpc -- se conserva el `(params) => expr` de siempre.
    if body.stmts.is_empty() && !needs_async {
        if let Some(tail) = &body.tail {
            return format!("({}) => {}", params_str, render_expr(&tail.node, states, ctx));
        }
    }

    // Forma completa: bloque real con TODAS las sentencias -- antes de esta
    // ronda, esta rama no existía y cualquier closure con sentencias (el
    // caso típico de un `onClick`) perdía su cuerpo entero.
    let mut out = format!("{async_kw}({params_str}) => {{\n");
    for stmt in &body.stmts {
        out.push_str(&format!("  {}\n", render_stmt(&stmt.node, states, ctx)));
    }
    if let Some(tail) = &body.tail {
        out.push_str(&format!("  return {};\n", render_expr(&tail.node, states, ctx)));
    }
    out.push('}');
    out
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
            // `TypeExpr::Function` (GRAMMAR.md §2.1 `FunctionType`) solo
            // lleva tipos, nunca nombres de parámetro -- eso es correcto en
            // la firma de un `fn`/`rpc`, pero acá esto renderiza la POSICIÓN
            // DE TIPO de una prop como `onToggle: fn(Int, Bool) -> Void`.
            // `(number, boolean) => void` en TS interpreta cada tipo pelado
            // como un NOMBRE de parámetro sin anotar (`Parameter has a name
            // but no type`) -- hace falta un nombre sintético por posición
            // para que sea una posición de tipo válida.
            let params_str = params
                .iter()
                .enumerate()
                .map(|(i, p)| format!("arg{}: {}", i, render_type_expr(p)))
                .collect::<Vec<_>>()
                .join(", ");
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{lexer, parser};

    fn emit(src: &str) -> String {
        let tokens = lexer::tokenize(src).expect("lex");
        let program = parser::parse(tokens).expect("parse");
        emit_components_tsx(&program)
    }

    const PRELUDE: &str = r#"
type User = { id: Int, name: String }
db { users: User[] }
service S with Db {
    rpc list() -> User[] { db.users.all() }
    rpc rename(id: Int, name: String) -> User { db.users.find(id) }
}
"#;

    /// El caso que motivó toda la reescritura: una llamada a un rpc dentro
    /// de un componente tiene que volverse un `await` real contra un
    /// cliente real, no una llamada de función a un identificador
    /// inexistente.
    #[test]
    fn una_llamada_rpc_se_traduce_a_await_sobre_el_cliente_real() {
        let out = emit(&format!(
            "{PRELUDE}\ncomponent Panel with Dom {{\n    state us: User[] = []\n    onMount {{ us = S.list(); }}\n    view {{ <div>{{us.length()}}</div> }}\n}}\n"
        ));
        assert!(out.contains("import { createSClient } from './client';"), "{out}");
        assert!(out.contains("useMemo(() => createSClient(API_BASE_URL), [])"), "{out}");
        assert!(out.contains("await sClient.list()"), "{out}");
        assert!(!out.contains("S.list()"), "no debe quedar la llamada cruda sin traducir: {out}");
    }

    /// Antes de esta ronda, una closure con sentencias (sin expresión de
    /// cola) perdía el cuerpo entero y renderizaba `() => undefined`.
    #[test]
    fn closure_con_sentencias_conserva_su_cuerpo() {
        let out = emit(&format!(
            "{PRELUDE}\ncomponent Panel with Dom {{\n    state us: User[] = []\n    view {{\n        <button onClick={{|_: String| {{ us = S.list(); }}}}>{{\"ir\"}}</button>\n    }}\n}}\n"
        ));
        assert!(!out.contains("=> undefined"), "la closure no deberia perder su cuerpo: {out}");
        assert!(out.contains("setUs(await sClient.list())"), "{out}");
    }

    /// Una closure que SI llama a un rpc tiene que quedar `async`; una que
    /// no, no -- no todo handler necesita el prefijo.
    #[test]
    fn closure_es_async_solo_si_de_verdad_llama_a_un_rpc() {
        let out = emit(&format!(
            "{PRELUDE}\ncomponent Panel with Dom {{\n    state us: User[] = []\n    view {{\n        <button onClick={{|_: String| {{ us = S.list(); }}}}>{{\"ir\"}}</button>\n    }}\n}}\n"
        ));
        assert!(out.contains("async (_) => {"), "{out}");

        let sin_rpc = emit(
            r#"
component Solo(n: Int, onSelect: (Int) -> Void) {
    view { <button onClick={|_: String| { onSelect(n); }}>{"ir"}</button> }
}
"#,
        );
        assert!(!sin_rpc.contains("async"), "un handler que no llama a un rpc no necesita 'async': {sin_rpc}");
    }

    /// `.length()` (String Y List) es un método builtin de Link.ai -- JS
    /// solo tiene `.length` como propiedad.
    #[test]
    fn length_se_traduce_a_propiedad_no_a_metodo() {
        let out = emit(&format!(
            "{PRELUDE}\ncomponent Panel {{\n    view {{ <div>{{\"x\".length()}}</div> }}\n}}\n"
        ));
        assert!(out.contains("\"x\".length"), "{out}");
        assert!(!out.contains("\"x\".length()"), "{out}");
    }

    #[test]
    fn contains_se_traduce_a_includes() {
        let out = emit("component Panel { view { <div>{\"x\".contains(\"y\")}</div> } }");
        assert!(out.contains("\"x\".includes(\"y\")"), "{out}");
    }

    #[test]
    fn to_upper_y_to_lower_se_traducen_a_sus_equivalentes_de_js() {
        let out = emit(
            "component Panel { view { <div>{\"x\".toUpper()}{\"y\".toLower()}</div> } }",
        );
        assert!(out.contains("\"x\".toUpperCase()"), "{out}");
        assert!(out.contains("\"y\".toLowerCase()"), "{out}");
    }

    #[test]
    fn take_se_traduce_a_slice() {
        let out = emit(&format!("{PRELUDE}\ncomponent Panel {{ view {{ <div>{{[1, 2, 3].take(2).length}}</div> }} }}\n"));
        assert!(out.contains("[1, 2, 3].slice(0, 2)"), "{out}");
    }

    #[test]
    fn modulo_math_se_traduce_a_math_mayuscula() {
        let out = emit("component Panel { view { <div>{math.sqrt(4.0)}</div> } }");
        assert!(out.contains("Math.sqrt(4)"), "{out}");
        assert!(!out.contains("math.sqrt"), "{out}");
    }

    #[test]
    fn modulo_json_se_traduce_a_json_mayuscula() {
        let out = emit("component Panel(x: String) { view { <div>{json.stringify(x)}</div> } }");
        assert!(out.contains("JSON.stringify(x)"), "{out}");
    }

    /// Métodos ya de nombre igual a JS (`startsWith`/`endsWith`/`trim`/
    /// `filter`/`map`/`join`/`reverse`) no deben tocarse -- este test fija
    /// que la traducción es selectiva, no una reescritura general de
    /// cualquier llamada a método.
    #[test]
    fn metodos_ya_iguales_a_js_no_se_alteran() {
        let out = emit("component Panel(s: String) { view { <div>{s.trim().startsWith(\"a\")}</div> } }");
        assert!(out.contains("s.trim().startsWith(\"a\")"), "{out}");
    }

    /// `LeadStatus.Qualified {}` sobre un enum "simple" (todas sus
    /// variantes sin campos) tiene que viajar como string plano -- el mismo
    /// wire format que ya usa el resto del pipeline (`ts_emit.rs`,
    /// `validators.ts`).
    #[test]
    fn variante_de_enum_simple_se_renderiza_como_string() {
        let out = emit(
            r#"
enum Status { New, Done }
component Panel {
    state s: Status = Status.New {}
    view { <div>{"x"}</div> }
}
"#,
        );
        assert!(out.contains("useState<Status>(\"New\")"), "{out}");
    }

    /// Un enum con AL MENOS una variante con campos usa unión discriminada
    /// (`{ type, ...campos }`) -- no string.
    #[test]
    fn variante_de_enum_con_payload_se_renderiza_con_tag() {
        let out = emit(
            r#"
enum Err { Invalid { field: String }, Other }
component Panel {
    state e: Err = Err.Other {}
    view { <div>{"x"}</div> }
}
"#,
        );
        assert!(out.contains("{ type: \"Other\" }"), "{out}");
    }

    /// Los tipos de dominio usados en props/state se importan de verdad --
    /// antes, `LeadCardProps { lead: Lead }` no importaba `Lead` de
    /// ninguna parte.
    #[test]
    fn tipos_de_dominio_referenciados_se_importan() {
        let out = emit(&format!("{PRELUDE}\ncomponent Card(u: User) {{\n    view {{ <div>{{u.name}}</div> }}\n}}\n"));
        assert!(out.contains("import type { User } from './contract';"), "{out}");
    }

    /// Un componente sin ningun tipo de dominio en su firma no genera un
    /// import vacio ni roto.
    #[test]
    fn sin_tipos_de_dominio_no_hay_import_de_contract() {
        let out = emit("component Panel { view { <div>{\"x\"}</div> } }");
        assert!(!out.contains("from './contract'"), "{out}");
    }

    /// `class` es un atributo HTML valido pero palabra reservada de JS --
    /// React solo entiende `className`. Sin esto, cada elemento con
    /// `class="..."` fallaba contra `@types/react` real.
    #[test]
    fn class_se_traduce_a_classname() {
        let out = emit(r#"component Panel { view { <div class="a b">{"x"}</div> } }"#);
        assert!(out.contains("className=\"a b\""), "{out}");
        assert!(!out.contains(" class="), "{out}");
    }

    /// Un tipo función en posición de prop (`fn(Int, Bool) -> Void`) solo
    /// lleva tipos, nunca nombres -- hace falta un nombre sintético por
    /// posición para que TS no lo lea como "parámetro sin tipo".
    #[test]
    fn tipo_funcion_en_props_nombra_sus_parametros() {
        let out = emit(
            r#"
component Card(onToggle: (Int, Bool) -> Void) {
    view { <div>{"x"}</div> }
}
"#,
        );
        assert!(out.contains("onToggle: (arg0: number, arg1: boolean) => void"), "{out}");
    }

    /// El caso real que motivó el puente de `onChange`: el handler recibe
    /// el VALOR ya resuelto en el modelo de Link.ai (`|v: String| { ... }`),
    /// no el `ChangeEvent` crudo de React -- sin el puente, asignar ese
    /// parámetro a un state guardaba el evento entero, no el string.
    #[test]
    fn on_change_de_string_extrae_target_value() {
        let out = emit(
            r#"
component Panel with Dom {
    state texto: String = ""
    view {
        <input onChange={|v: String| { texto = v; }} />
    }
}
"#,
        );
        assert!(out.contains("(__domEvent) => {"), "{out}");
        assert!(out.contains("const v = __domEvent.target.value;"), "{out}");
        assert!(out.contains("setTexto(v)"), "{out}");
    }

    /// Un checkbox extrae `.checked`, no `.value` -- el tipo declarado del
    /// parámetro (`Bool`) es lo que decide cuál.
    #[test]
    fn on_change_de_bool_extrae_target_checked() {
        let out = emit(
            r#"
component Panel with Dom {
    state activo: Bool = false
    view {
        <input type="checkbox" onChange={|v: Bool| { activo = v; }} />
    }
}
"#,
        );
        assert!(out.contains("const v = __domEvent.target.checked;"), "{out}");
    }

    /// El puente es exclusivo de `onChange` -- un `onClick` recibe el
    /// evento crudo sin traducir, tal cual antes.
    #[test]
    fn on_click_no_recibe_el_puente_de_on_change() {
        let out = emit(
            r#"
component Panel(onSelect: (Int) -> Void) {
    view { <button onClick={|_: String| { onSelect(1); }}>{"ir"}</button> }
}
"#,
        );
        assert!(!out.contains("__domEvent"), "{out}");
    }
}
