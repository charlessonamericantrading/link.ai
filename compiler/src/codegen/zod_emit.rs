//! Generador de esquemas Zod (schemas.ts) a partir de tipos Link.
//! Permite validación de formularios en React y runtime type safety con Zod.

use crate::ast::{Item, Program, TypeExpr};
use crate::checker::Checker;
use crate::types::Type;
use std::collections::{HashMap, HashSet};

fn render_zod_type(ty: &Type) -> String {
    match ty {
        Type::Int => "z.number().int()".to_string(),
        Type::Int64 => "z.union([z.number().int(), z.string(), z.bigint()])".to_string(),
        Type::Float => "z.number()".to_string(),
        Type::String => "z.string()".to_string(),
        Type::Bool => "z.boolean()".to_string(),
        Type::Void => "z.void()".to_string(),
        Type::Timestamp => "z.string().datetime()".to_string(),
        Type::Uuid => "z.string().uuid()".to_string(),
        Type::Optional(inner) => format!("{}.nullable()", render_zod_type(inner)),
        Type::List(elem) => format!("z.array({})", render_zod_type(elem)),
        Type::MapOf(k, v) => format!("z.record({}, {})", render_zod_type(k), render_zod_type(v)),
        Type::Tuple(elems) => {
            let rendered: Vec<_> = elems.iter().map(render_zod_type).collect();
            format!("z.tuple([{}])", rendered.join(", "))
        }
        Type::Struct { name: Some(n), .. } => format!("{}Schema", n),
        Type::Struct { name: None, fields } => {
            let mut parts = Vec::new();
            for f in fields {
                let f_ty = render_zod_type(&f.ty);
                let optional_suffix = if f.optional { ".optional()" } else { "" };
                parts.push(format!("  {}: {}{}", f.name, f_ty, optional_suffix));
            }
            format!("z.object({{\n{}\n}})", parts.join(",\n"))
        }
        Type::Enum(name) => format!("{}Schema", name),
        Type::ResultOf(ok_ty, err_ty) => {
            format!(
                "z.discriminatedUnion(\"ok\", [\n  z.object({{ ok: z.literal(true), value: {} }}),\n  z.object({{ ok: z.literal(false), error: {} }})\n])",
                render_zod_type(ok_ty),
                render_zod_type(err_ty)
            )
        }
        Type::PatchOf(inner) => {
            format!("{}.partial()", render_zod_type(inner))
        }
        Type::Union(members) => {
            let rendered: Vec<_> = members.iter().map(render_zod_type).collect();
            format!("z.union([{}])", rendered.join(", "))
        }
        Type::Generic(name, args) => {
            if args.is_empty() {
                format!("{}Schema", name)
            } else {
                let rendered_args: Vec<_> = args.iter().map(render_zod_type).collect();
                format!("{}Schema({})", name, rendered_args.join(", "))
            }
        }
        _ => "z.unknown()".to_string(),
    }
}

/// Nombres de `type`/`enum` DECLARADOS que aparecen en posición de tipo
/// dentro de `ty_expr` -- lo que la lectura de `t.name` de otro item
/// necesita para existir ANTES de la propia (ver la nota de
/// `schema_emission_order` sobre por qué esto es necesario).
fn collect_schema_deps(ty_expr: &TypeExpr, declared: &HashSet<String>, out: &mut HashSet<String>) {
    match ty_expr {
        TypeExpr::Named(name, args, _) => {
            if declared.contains(name) {
                out.insert(name.clone());
            }
            for a in args {
                collect_schema_deps(a, declared, out);
            }
        }
        TypeExpr::Struct(fields) => {
            for f in fields {
                collect_schema_deps(&f.ty, declared, out);
            }
        }
        TypeExpr::Optional(inner) | TypeExpr::List(inner) => collect_schema_deps(inner, declared, out),
        TypeExpr::Tuple(items) | TypeExpr::Union(items) => {
            for i in items {
                collect_schema_deps(i, declared, out);
            }
        }
        TypeExpr::Function(params, ret) => {
            for p in params {
                collect_schema_deps(p, declared, out);
            }
            collect_schema_deps(ret, declared, out);
        }
        TypeExpr::Map(k, v) => {
            collect_schema_deps(k, declared, out);
            collect_schema_deps(v, declared, out);
        }
    }
}

/// Orden de emisión de los `type`/`enum` del programa, seguro para `const`
/// (Kahn topológico: cada nombre sale recién cuando todo lo que referencia
/// ya salió).
///
/// Antes de esta ronda, este emisor iteraba `program.items` en orden de
/// declaración del SOURCE -- `export const XSchema = z.object({ y:
/// YSchema })` cuando `type X` estaba escrito antes que `type Y`/`enum Y`
/// en el `.link` fuente (el caso típico: un `type` con un campo de un
/// `enum` declarado más abajo, como `ai_crm_showcase.link`'s `Lead.status:
/// LeadStatus`). `const` no tiene hoisting real en JS -- eso rompía tanto
/// en runtime ("used before initialization") como en `tsc --strict`
/// (`TS2448`/`TS2454`), verificado con `npx tsc --noEmit` contra los 4
/// ejemplos del repo.
///
/// Los enums no aportan dependencias en este emisor porque
/// `render_zod_type`/la rama `Item::Enum` de abajo solo listan nombres de
/// variante (`z.enum([...])`) -- correcto para un enum "simple" (todas sus
/// variantes sin campos), pero un enum con variantes CON campos (como
/// `ValidationError` en `users.link`) queda con la MISMA forma, ignorando
/// esos campos por completo. Ese es un bug real y distinto (forma de
/// esquema incorrecta, no orden de declaración) -- documentado acá a
/// propósito para no esconderlo, fuera del alcance de este arreglo.
///
/// Si hay un ciclo (dos tipos que se referencian mutuamente, o un tipo
/// recursivo referenciándose a sí mismo -- ninguno de los 4 ejemplos del
/// repo lo hace hoy) esta función no se cuelga: vuelca el resto en su
/// orden original y sigue. Zod sí tiene un mecanismo real para esquemas
/// recursivos (`z.lazy(() => XSchema)`), pero no está implementado --
/// mismo criterio: un límite real, declarado, no una trampa silenciosa.
fn schema_emission_order(program: &Program) -> Vec<usize> {
    let declared: HashSet<String> = program
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Type(t) => Some(t.name.clone()),
            Item::Enum(e) => Some(e.name.clone()),
            _ => None,
        })
        .collect();

    // nombre -> (índice en program.items, dependencias)
    let mut deps: HashMap<String, HashSet<String>> = HashMap::new();
    let mut index_of: HashMap<String, usize> = HashMap::new();
    for (idx, item) in program.items.iter().enumerate() {
        match item {
            Item::Type(t) => {
                let mut d = HashSet::new();
                if let TypeExpr::Struct(fields) = &t.ty {
                    for f in fields {
                        collect_schema_deps(&f.ty, &declared, &mut d);
                    }
                }
                d.remove(&t.name);
                deps.insert(t.name.clone(), d);
                index_of.insert(t.name.clone(), idx);
            }
            Item::Enum(e) => {
                // Una variante ADT (con campos, ej. `InvalidEmail { field:
                // String }`) puede referenciar otro `type`/`enum` del
                // programa igual que un `type` -- mismo riesgo de TDZ que
                // arregla este topo-sort, solo que ningún ejemplo del repo
                // lo ejercita todavía porque sus variantes con campos solo
                // usan primitivos.
                let mut d = HashSet::new();
                for v in &e.variants {
                    if let Some(fields) = &v.fields {
                        for f in fields {
                            collect_schema_deps(&f.ty, &declared, &mut d);
                        }
                    }
                }
                d.remove(&e.name);
                deps.insert(e.name.clone(), d);
                index_of.insert(e.name.clone(), idx);
            }
            _ => {}
        }
    }

    let mut emitted: HashSet<String> = HashSet::new();
    let mut order: Vec<usize> = Vec::new();
    while emitted.len() < deps.len() {
        let mut ready: Vec<&String> = deps
            .iter()
            .filter(|(name, d)| !emitted.contains(*name) && d.iter().all(|dep| emitted.contains(dep)))
            .map(|(name, _)| name)
            .collect();
        if ready.is_empty() {
            // Ciclo -- el resto sale en orden original, no en bucle infinito.
            let mut rest: Vec<&String> = deps.keys().filter(|n| !emitted.contains(*n)).collect();
            rest.sort_by_key(|n| index_of[*n]);
            for n in rest {
                order.push(index_of[n]);
                emitted.insert(n.clone());
            }
            break;
        }
        // Desempate estable por posición original: entre dos nombres sin
        // relación de dependencia entre sí, no hay motivo para reordenar.
        ready.sort_by_key(|n| index_of[*n]);
        for n in ready {
            order.push(index_of[n]);
            emitted.insert(n.clone());
        }
    }
    order
}

pub fn emit_zod_schemas(program: &Program) -> Result<String, String> {
    let (checker, errors) = Checker::build_symbols(program);
    if let Some(e) = errors.into_iter().next() {
        return Err(e.to_string());
    }

    let mut out = String::new();
    out.push_str("// Generado automáticamente por linkc — no editar a mano.\n\n");
    out.push_str("import { z } from \"zod\";\n\n");

    for idx in schema_emission_order(program) {
        match &program.items[idx] {
            Item::Enum(e) => {
                // "Simple" (todas las variantes sin campos, GRAMMAR.md §4 --
                // mismo criterio que `ts_emit.rs::is_simple_enum`) viaja
                // como string plano; con al menos una variante CON campos,
                // como unión discriminada por `type`. Antes de esta ronda
                // TODO enum se emitía como `z.enum([...])` sin importar
                // esto -- para uno con campos (`ValidationError` en
                // `users.link`) eso descartaba los campos por completo:
                // `z.enum(["InvalidEmail", "TooShort"])` no exige ni valida
                // `field`/`min`, y ni siquiera coincide con la forma real
                // que `isValidationError` (validators.ts) espera en el
                // wire (`{ type: "...", ...campos }`).
                let all_unit = e.variants.iter().all(|v| v.fields.is_none());
                if all_unit {
                    let variants: Vec<String> = e.variants.iter().map(|v| format!("\"{}\"", v.name)).collect();
                    out.push_str(&format!("export const {}Schema = z.enum([{}]);\n", e.name, variants.join(", ")));
                } else {
                    out.push_str(&format!("export const {}Schema = z.discriminatedUnion(\"type\", [\n", e.name));
                    for v in &e.variants {
                        let mut parts = vec![format!("type: z.literal(\"{}\")", v.name)];
                        if let Some(fields) = &v.fields {
                            for f in fields {
                                let ty = checker.resolve_type(&f.ty).map_err(|e| e.to_string())?;
                                let zod_ty = render_zod_type(&ty);
                                let optional_suffix = if f.optional { ".optional()" } else { "" };
                                parts.push(format!("{}: {}{}", f.name, zod_ty, optional_suffix));
                            }
                        }
                        out.push_str(&format!("  z.object({{ {} }}),\n", parts.join(", ")));
                    }
                    out.push_str("]);\n");
                }
                out.push_str(&format!("export type {} = z.infer<typeof {}Schema>;\n\n", e.name, e.name));
            }
            Item::Type(t) => {
                if let TypeExpr::Struct(fields) = &t.ty {
                    out.push_str(&format!("export const {}Schema = z.object({{\n", t.name));
                    for f in fields {
                        let ty = checker.resolve_type(&f.ty).map_err(|e| e.to_string())?;
                        let zod_ty = render_zod_type(&ty);
                        let optional_suffix = if f.optional { ".optional()" } else { "" };
                        out.push_str(&format!("  {}: {}{},\n", f.name, zod_ty, optional_suffix));
                    }
                    out.push_str("});\n");
                    out.push_str(&format!("export type {} = z.infer<typeof {}Schema>;\n\n", t.name, t.name));
                }
            }
            _ => {}
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer;
    use crate::parser;

    #[test]
    fn test_zod_emit_generates_valid_schemas() {
        let code = r#"
            enum Status { Active, Inactive }
            type User = {
                id: Int,
                name: String,
                email: String?,
                status: Status,
                createdAt: Timestamp,
            }
        "#;
        let tokens = lexer::tokenize(code).unwrap();
        let program = parser::parse(tokens).unwrap();
        let zod_out = emit_zod_schemas(&program).unwrap();

        assert!(zod_out.contains("export const StatusSchema = z.enum([\"Active\", \"Inactive\"]);"), "{zod_out}");
        assert!(zod_out.contains("export const UserSchema = z.object({"), "{zod_out}");
        assert!(zod_out.contains("id: z.number().int()"), "{zod_out}");
        assert!(zod_out.contains("email: z.string().nullable()"), "{zod_out}");
        assert!(zod_out.contains("createdAt: z.string().datetime()"), "{zod_out}");
    }

    fn emit(src: &str) -> String {
        let tokens = lexer::tokenize(src).unwrap();
        let program = parser::parse(tokens).unwrap();
        emit_zod_schemas(&program).unwrap()
    }

    /// El caso que motivó este arreglo: un enum con AL MENOS una variante
    /// con campos (`ValidationError` en `users.link`) se emitía como
    /// `z.enum(["InvalidEmail", "TooShort"])` -- ni exigía ni validaba
    /// `field`/`min`, y no coincidía con la forma real
    /// (`{ type, ...campos }`) que el resto del pipeline ya usa.
    #[test]
    fn enum_con_payload_se_emite_como_union_discriminada() {
        let out = emit(
            r#"
enum ValidationError {
    InvalidEmail { field: String },
    TooShort { field: String, min: Int },
}
"#,
        );
        assert!(out.contains("z.discriminatedUnion(\"type\", ["), "{out}");
        assert!(out.contains("z.object({ type: z.literal(\"InvalidEmail\"), field: z.string() })"), "{out}");
        assert!(
            out.contains("z.object({ type: z.literal(\"TooShort\"), field: z.string(), min: z.number().int() })"),
            "{out}"
        );
        assert!(!out.contains("z.enum(["), "un enum con payload no debe caer al string plano: {out}");
    }

    /// Un enum sin NINGUNA variante con campos sigue viajando como string
    /// plano -- el arreglo no debe volver todo más pesado sin necesidad.
    #[test]
    fn enum_simple_sigue_siendo_string_plano() {
        let out = emit("enum Role { Admin, Member, Guest }");
        assert!(out.contains("z.enum([\"Admin\", \"Member\", \"Guest\"]);"), "{out}");
        assert!(!out.contains("discriminatedUnion"), "{out}");
    }

    /// Mixto: algunas variantes sin campos, otras con -- TODAS deben ir
    /// como objeto tageado (una variante sin campos = `{ type: "X" }` nada
    /// más), no solo las que tienen payload. Mismo criterio que
    /// `ts_emit.rs`/`ui_emit.rs` para este caso.
    #[test]
    fn enum_mixto_tagea_incluso_las_variantes_sin_campos() {
        let out = emit(
            r#"
enum Shape {
    Circle { radius: Float },
    Point,
}
"#,
        );
        assert!(out.contains("z.object({ type: z.literal(\"Point\") })"), "{out}");
    }

    /// Una variante ADT puede referenciar otro `type`/`enum` del programa
    /// -- mismo riesgo de orden que ya se arregló para `type`, ahora
    /// también para enums con campos.
    #[test]
    fn variante_con_payload_que_referencia_otro_tipo_se_ordena_correctamente() {
        let out = emit(
            r#"
enum Outer { Wraps { inner: Inner } }
enum Inner { A, B }
"#,
        );
        let pos_inner = out.find("InnerSchema = z.enum").expect("Inner presente");
        let pos_outer = out.find("OuterSchema = z.discriminatedUnion").expect("Outer presente");
        assert!(pos_inner < pos_outer, "{out}");
    }

    /// El caso real que rompía `tsc --strict`: un `type` declarado ANTES
    /// que el `enum` que uno de sus campos referencia (el orden exacto de
    /// `ai_crm_showcase.link`: `type Lead` antes que `enum LeadStatus`).
    #[test]
    fn enum_referenciado_se_emite_antes_que_el_type_que_lo_usa_aunque_este_declarado_despues() {
        let out = emit(
            r#"
type Lead = { id: Int, status: LeadStatus }
enum LeadStatus { New, Qualified }
"#,
        );
        let pos_enum = out.find("LeadStatusSchema = z.enum").expect("enum schema presente");
        let pos_type = out.find("LeadSchema = z.object").expect("type schema presente");
        assert!(pos_enum < pos_type, "LeadStatusSchema debe declararse antes que LeadSchema:\n{out}");
    }

    /// Cadena transitiva de tres niveles: A depende de B, B depende de C --
    /// C tiene que salir primero, sin importar en qué orden los escribió
    /// el autor del `.link`.
    #[test]
    fn dependencia_transitiva_se_ordena_correctamente() {
        let out = emit(
            r#"
type A = { b: B }
type B = { c: C }
type C = { n: Int }
"#,
        );
        let pos_a = out.find("ASchema").unwrap();
        let pos_b = out.find("BSchema").unwrap();
        let pos_c = out.find("CSchema").unwrap();
        assert!(pos_c < pos_b && pos_b < pos_a, "{out}");
    }

    /// Sin ninguna relación de dependencia entre sí, dos items conservan su
    /// orden original -- el topo-sort no debe barajar sin motivo.
    #[test]
    fn sin_dependencias_se_conserva_el_orden_original() {
        let out = emit("type Z = { n: Int }\ntype A = { n: Int }\n");
        assert!(out.find("ZSchema").unwrap() < out.find("ASchema").unwrap(), "{out}");
    }

    // Deliberadamente SIN test de "dos types mutuamente recursivos (A <-> B)":
    // `schema_emission_order` en sí los maneja bien (cae al orden original,
    // ver su doc comment), pero `checker.resolve_type` -- llamado más abajo
    // en `emit_zod_schemas` para CUALQUIER programa, con o sin este arreglo
    // de orden -- hace stack overflow real con un par de structs
    // mutuamente recursivos. Es un bug preexistente en `checker.rs`, más
    // profundo que el de este archivo; un test que lo dispara tumbaría el
    // binario entero de `cargo test` (no solo fallaría), así que no vive
    // acá hasta que ese bug tenga su propio arreglo.
}
