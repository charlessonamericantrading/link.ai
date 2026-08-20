//! Inferencia de efectos: del AST al conjunto de capacidades que cada
//! unidad de código REALMENTE necesita (Bloque A, iteración 2).
//!
//! [`effects`](crate::effects) define el vocabulario (qué capacidades
//! existen, qué builtin requiere cuál). Este módulo responde la otra mitad:
//! dado un programa, qué requiere cada `fn`, `rpc`, `agent` y `component`.
//!
//! ## Por qué es una pasada aparte y no vive dentro del checker
//!
//! Dos razones, ninguna cosmética:
//!
//! 1. **Los efectos son transitivos.** Si `rpc a()` llama a `fn b()` y `b`
//!    toca `db`, entonces `a` requiere `Db`. Eso NO se puede resolver en un
//!    solo recorrido de arriba a abajo: con recursión mutua (`b` llama a
//!    `c`, `c` llama a `b`) hace falta iterar hasta punto fijo. El checker
//!    de tipos es una pasada única sobre cada cuerpo; forzarlo a converger
//!    lo convertiría en otra cosa.
//! 2. **Riesgo.** `checker.rs` son 4835 líneas que funcionan. Hilar un
//!    acumulador de efectos por sus ~2000 brazos de `match` es una
//!    refactorización enorme con superficie de regresión enorme, para
//!    conseguir exactamente el mismo resultado que este walker de ~400.
//!
//! ## Cómo sabe el walker sobre qué se invoca un método, sin tipos
//!
//! Un método `x.insert(...)` solo tiene efectos si `x` es una colección de
//! `db`. El walker no tiene la tabla de tipos, así que en principio no
//! podría saberlo -- salvo por un invariante que ya existía en el lenguaje
//! y que documenta `types.rs`: `Type::Db`, `Type::Http`, `Type::Crypto` y
//! `Type::Auth` **nunca aparecen en una firma escrita por el usuario**. No
//! hay forma de recibirlos por parámetro ni de devolverlos desde un `fn`.
//!
//! Consecuencia: todo valor con capacidades está enraizado, sintácticamente,
//! en uno de cuatro identificadores globales (`db`, `auth`, `http`,
//! `crypto`), y la única forma de moverlo es un `let` local. Eso convierte
//! lo que sería un análisis de alias completo en [`Root`]: un rastreo de
//! bindings locales de cuatro casos, con shadowing correcto.
//!
//! Si algún día un `fn` puede *recibir* una colección por parámetro, este
//! invariante muere y esta pasada necesita tipos. El test
//! `shadowing_local_gana_sobre_global` es el centinela de esa suposición.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::ast::{
    Block, ComponentDecl, Expr, Item, JsxAttrValue, Member, Program, Spanned, Stmt, ViewNode,
};
use crate::effects::{
    allowed_groups, effect_of_free_fn, effect_of_method, implicit_caps, is_op_allowed, Cap,
    CapGroup, CapSet, GroupSet, NetOp, Receiver, Target,
};
use crate::token::Span;

/// Una unidad de código con superficie de efectos propia.
///
/// `Ord` derivado (y `BTreeMap` en vez de `HashMap` para todo lo que se
/// itera) porque el orden entra en mensajes de error y en el manifiesto
/// MCP: tiene que ser el mismo en cada corrida y en cada máquina.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NodeId {
    Fn(String),
    Rpc { service: String, member: String },
    Agent(String),
    Component(String),
    Test(String),
}

impl NodeId {
    /// Etiqueta legible para la cadena de llamadas de un diagnóstico.
    pub fn label(&self) -> String {
        match self {
            NodeId::Fn(n) => format!("fn {n}"),
            NodeId::Rpc { service, member } => format!("{service}.{member}"),
            NodeId::Agent(n) => format!("agent {n}"),
            NodeId::Component(n) => format!("component {n}"),
            NodeId::Test(n) => format!("test \"{n}\""),
        }
    }

    /// Dónde corre este nodo.
    ///
    /// `Fn` es `Shared`, pero ese target NO se impone sobre el `fn` mismo
    /// (ver [`Enforcement`]): un `fn` es polimórfico en entorno y su
    /// legalidad la decide quien lo llama. `Shared` acá significa "no
    /// aporta capacidades implícitas propias", que es lo que hace que un
    /// `fn` puro siga siendo compartible entre cliente y servidor.
    pub fn target(&self) -> Target {
        match self {
            NodeId::Fn(_) => Target::Shared,
            NodeId::Component(_) => Target::Browser,
            // Los tests corren en el intérprete, del lado del servidor.
            NodeId::Rpc { .. } | NodeId::Agent(_) | NodeId::Test(_) => Target::Server,
        }
    }
}

/// Qué verificaciones aplican a un nodo.
///
/// No todos los nodos se tratan igual, y las diferencias son de diseño del
/// lenguaje, no atajos de implementación:
///
/// - **`fn` no declara y nunca falla por sí solo.** Un `fn` es *polimórfico
///   en entorno*: el mismo `fn validate` es válido dentro de un `rpc` e
///   inválido dentro de un `component`, y eso no depende de él sino de
///   quién lo llama. Sus efectos se infieren y se propagan; el error, si lo
///   hay, aparece en el sitio de uso, que es donde el programador puede
///   hacer algo al respecto. Obligarlo a declarar convertiría cada cambio
///   interno en una cascada de `with` por todo el árbol de llamadas.
/// - **`agent` no declara porque la gramática no le da dónde.** No hay
///   cláusula `with` en `AgentDecl` (GRAMMAR.md §2.4). Sus capacidades son
///   100% inferidas -- y eso no es una carencia: es exactamente lo que
///   permite que el manifiesto MCP publique los efectos reales de cada
///   herramienta sin que nadie los anote a mano.
/// - **`test` no se verifica.** Corre en el intérprete con acceso total, a
///   propósito: un test que tenga que declarar capacidades es fricción sin
///   ningún beneficio de seguridad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Enforcement {
    /// Exigir que todo lo que requiere esté declarado con `with`.
    pub require_declaration: bool,
    /// Prohibir requerir capacidades que su entorno no puede ejecutar.
    pub enforce_target: bool,
}

impl NodeId {
    pub fn enforcement(&self) -> Enforcement {
        match self {
            NodeId::Rpc { .. } => {
                Enforcement { require_declaration: true, enforce_target: true }
            }
            NodeId::Component(_) => {
                Enforcement { require_declaration: true, enforce_target: true }
            }
            // Sin `with` en la gramática: solo se le puede exigir coherencia
            // con su entorno, no declaración.
            NodeId::Agent(_) => {
                Enforcement { require_declaration: false, enforce_target: true }
            }
            NodeId::Fn(_) | NodeId::Test(_) => {
                Enforcement { require_declaration: false, enforce_target: false }
            }
        }
    }
}

/// Un incumplimiento del sistema de capacidades.
#[derive(Debug, Clone, PartialEq)]
pub enum ViolationKind {
    /// Usa una capacidad que su entorno no puede tener nunca. El caso que
    /// el sistema existe para atrapar: un `component` que llega a `Db`.
    ImpossibleInTarget { cap: Cap },
    /// Usa una capacidad real pero no la declaró en su `with`.
    Undeclared { cap: Cap },
    /// Declaró una capacidad que su entorno no puede conceder
    /// (`component X with Db`).
    ForbiddenDeclaration { group: CapGroup },
    /// `with Foo` donde `Foo` no es builtin ni una `capability` declarada.
    UnknownCapability { name: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Violation {
    pub node: NodeId,
    pub kind: ViolationKind,
    pub span: Span,
    /// Cadena de llamadas que introdujo la capacidad, si no fue directa.
    pub chain: Option<String>,
}

impl Violation {
    /// Mensaje de diagnóstico. La cadena de llamadas es lo que lo hace
    /// accionable: sin ella, "este componente no puede usar Db" deja al
    /// programador buscando a mano cuál de sus veinte llamadas fue.
    pub fn message(&self) -> String {
        let who = self.node.label();
        match &self.kind {
            ViolationKind::ImpossibleInTarget { cap } => {
                let target = self.node.target();
                let base = format!(
                    "'{who}' usa la capacidad '{cap}', que no existe en el entorno '{}'",
                    target.as_str()
                );
                match &self.chain {
                    Some(chain) => format!(
                        "{base}\n  llega por: {chain}\n  ayuda: mové esa lógica a un 'rpc' y llamalo desde acá -- una llamada RPC cruza al servidor, un 'fn' se compila adentro del bundle"
                    ),
                    None => format!("{base}\n  ayuda: esta operación solo puede correr en el servidor"),
                }
            }
            ViolationKind::Undeclared { cap } => {
                let group = cap.group();
                let base =
                    format!("'{who}' usa la capacidad '{cap}' pero no la declara con 'with {group}'");
                match &self.chain {
                    Some(chain) => format!("{base}\n  llega por: {chain}"),
                    None => base,
                }
            }
            ViolationKind::ForbiddenDeclaration { group } => format!(
                "'{who}' declara 'with {group}', pero el entorno '{}' no puede tener esa capacidad",
                self.node.target().as_str()
            ),
            ViolationKind::UnknownCapability { name } => {
                let conocidas: Vec<&str> = CapGroup::all().iter().map(|g| g.as_str()).collect();
                format!(
                    "'{who}' declara 'with {name}', que no es una capacidad conocida ni una 'capability' declarada en el programa (builtins: {})",
                    conocidas.join(", ")
                )
            }
        }
    }
}

/// De dónde salió una capacidad, para poder explicarlo.
///
/// Un error que dice "este componente no puede usar Db" es inútil cuando la
/// llamada real está tres funciones más abajo. Guardar la procedencia es lo
/// que permite imprimir la cadena completa en la iteración 3.
#[derive(Debug, Clone, PartialEq)]
pub enum Provenance {
    /// La operación con efecto está en el cuerpo de este mismo nodo.
    Direct { span: Span },
    /// Llegó a través de una llamada a otro nodo.
    Via { callee: NodeId, span: Span },
}

impl Provenance {
    pub fn span(&self) -> Span {
        match self {
            Provenance::Direct { span } | Provenance::Via { span, .. } => *span,
        }
    }
}

/// Un eslabón de la cadena que explica por qué un nodo requiere una
/// capacidad: quién, y en qué posición del archivo.
#[derive(Debug, Clone, PartialEq)]
pub struct ChainLink {
    pub node: NodeId,
    pub span: Span,
}

/// Cómo viaja un efecto por una arista del grafo de llamadas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeKind {
    /// Misma máquina, mismo proceso: los efectos del llamado son también
    /// del llamador.
    Inline,
    /// Frontera de serialización navegador -> servidor. Un `rpc` invocado
    /// desde un `component` NO se ejecuta en el navegador: `codegen/ts_emit.rs`
    /// lo compila a `await fetch(...)` contra el servidor (ver el
    /// `client.ts` generado). Los efectos del servidor no cruzan; lo único
    /// que el llamador realmente hace es una petición de red.
    ///
    /// Esta distinción es la que hace verdadera la garantía central del
    /// lenguaje: un `component` NUNCA puede terminar requiriendo `Db`,
    /// porque la frontera convierte cualquier efecto de servidor en
    /// `Net.fetch`. Sin esto, todo componente que llame a un rpc "requeriría"
    /// la base de datos, que es exactamente lo contrario de lo que pasa.
    RpcBoundary,
}

#[derive(Debug, Clone)]
struct Edge {
    callee: NodeId,
    span: Span,
    kind: EdgeKind,
}

/// Resultado de la inferencia sobre un programa completo.
#[derive(Debug, Default)]
pub struct EffectTable {
    required: BTreeMap<NodeId, CapSet>,
    provenance: BTreeMap<NodeId, BTreeMap<Cap, Provenance>>,
    declared: BTreeMap<NodeId, GroupSet>,
    /// Nombres de `with` que no son capacidades builtin (p.ej. una
    /// `capability Foo { ... }` declarada por el usuario). Se preservan para
    /// que la iteración 3 pueda decidir si son un error o una extensión.
    unknown_declared: BTreeMap<NodeId, Vec<String>>,
    spans: BTreeMap<NodeId, Span>,
}

impl EffectTable {
    /// Capacidades que este nodo requiere de verdad, ya propagadas por el
    /// grafo de llamadas. Vacío si el nodo no existe.
    pub fn required(&self, node: &NodeId) -> CapSet {
        self.required.get(node).cloned().unwrap_or_default()
    }

    /// Grupos que este nodo declara con `with`.
    pub fn declared(&self, node: &NodeId) -> GroupSet {
        self.declared.get(node).cloned().unwrap_or_default()
    }

    /// Nombres de `with` que no corresponden a ninguna capacidad builtin.
    pub fn unknown_declared(&self, node: &NodeId) -> &[String] {
        self.unknown_declared.get(node).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn span_of(&self, node: &NodeId) -> Option<Span> {
        self.spans.get(node).copied()
    }

    /// Todos los nodos analizados, en orden estable.
    pub fn nodes(&self) -> impl Iterator<Item = &NodeId> {
        self.required.keys()
    }

    /// Capacidades declaradas pero que ningún camino de ejecución usa.
    ///
    /// No es un error (declarar de más es seguro, solo ruidoso); es
    /// material para un lint, y para que la documentación generada no mienta
    /// sobre lo que una herramienta MCP realmente toca.
    pub fn unused_declared(&self, node: &NodeId) -> GroupSet {
        let used: BTreeSet<CapGroup> = self.required(node).iter().map(|c| c.group()).collect();
        self.declared(node).difference(&used).copied().collect()
    }

    /// Reconstruye la cadena de llamadas que introdujo `cap` en `node`.
    ///
    /// El primer eslabón es `node`; el último es donde está la operación con
    /// efecto de verdad. Devuelve vacío si `node` no requiere `cap`.
    ///
    /// El corte por `visited` no es defensivo de más: con recursión mutua
    /// (`a` llama a `b`, `b` llama a `a`) la propagación por punto fijo
    /// puede dejar a cada uno apuntando al otro, y seguir los enlaces sin
    /// cortar sería un bucle infinito dentro del renderizador de errores.
    pub fn chain(&self, node: &NodeId, cap: Cap) -> Vec<ChainLink> {
        let mut chain = Vec::new();
        let mut visited: HashSet<NodeId> = HashSet::new();
        let mut current = node.clone();
        loop {
            if !visited.insert(current.clone()) {
                break;
            }
            let Some(prov) = self.provenance.get(&current).and_then(|m| m.get(&cap)) else {
                break;
            };
            chain.push(ChainLink { node: current.clone(), span: prov.span() });
            match prov {
                Provenance::Direct { .. } => break,
                Provenance::Via { callee, .. } => current = callee.clone(),
            }
        }
        chain
    }

    /// Renderiza la cadena como `component X -> fn y -> db.users.insert`.
    /// Vacío si la cadena tiene un solo eslabón (el efecto es directo, no
    /// hace falta explicar nada).
    pub fn render_chain(&self, node: &NodeId, cap: Cap) -> Option<String> {
        let chain = self.chain(node, cap);
        if chain.len() < 2 {
            return None;
        }
        let parts: Vec<String> = chain.iter().map(|l| l.node.label()).collect();
        Some(parts.join(" -> "))
    }

    /// Todas las violaciones del sistema de capacidades, en orden estable.
    ///
    /// `user_capabilities` son los nombres declarados con
    /// `capability Foo { ... }` en el programa: un `with Foo` contra uno de
    /// ellos es legal aunque `Foo` no sea builtin (el lenguaje permite
    /// declarar capacidades propias; hoy no tienen semántica de efectos
    /// asociada, así que no se verifican más allá de que existan).
    pub fn violations(&self, user_capabilities: &HashSet<String>) -> Vec<Violation> {
        let mut out = Vec::new();
        for node in self.required.keys() {
            let rules = node.enforcement();
            let target = node.target();
            // `infer` puebla `spans` para todo nodo que crea, asi que el
            // fallback es inalcanzable en la practica; existe para que una
            // violacion nunca se pierda en silencio por falta de posicion.
            let span = self.span_of(node).unwrap_or(Span::new(0, 0, 1, 1));

            for name in self.unknown_declared(node) {
                if !user_capabilities.contains(name) {
                    out.push(Violation {
                        node: node.clone(),
                        kind: ViolationKind::UnknownCapability { name: name.clone() },
                        span,
                        chain: None,
                    });
                }
            }

            let declared = self.declared(node);
            if rules.enforce_target {
                for group in &declared {
                    if !allowed_groups(target).contains(group) {
                        out.push(Violation {
                            node: node.clone(),
                            kind: ViolationKind::ForbiddenDeclaration { group: *group },
                            span,
                            chain: None,
                        });
                    }
                }
            }

            let implicit = implicit_caps(target);
            for cap in self.required(node) {
                let chain = self.render_chain(node, cap);
                let cap_span =
                    self.provenance.get(node).and_then(|m| m.get(&cap)).map(|p| p.span()).unwrap_or(span);
                // Imposible gana sobre no-declarada: decirle a alguien que
                // declare `with Db` en un componente cuando `Db` no existe
                // en el navegador lo mandaría a arreglar el error
                // equivocado.
                if rules.enforce_target && !is_op_allowed(target, cap) {
                    out.push(Violation {
                        node: node.clone(),
                        kind: ViolationKind::ImpossibleInTarget { cap },
                        span: cap_span,
                        chain,
                    });
                    continue;
                }
                if rules.require_declaration
                    && !implicit.contains(&cap)
                    && !declared.contains(&cap.group())
                {
                    out.push(Violation {
                        node: node.clone(),
                        kind: ViolationKind::Undeclared { cap },
                        span: cap_span,
                        chain,
                    });
                }
            }
        }
        out
    }

    /// Analiza un programa completo: recolección directa + punto fijo.
    pub fn infer(program: &Program) -> EffectTable {
        let index = ProgramIndex::build(program);
        let mut table = EffectTable::default();
        // nodo -> aristas salientes. Se conserva aparte de
        // `required` porque el punto fijo lo recorre muchas veces.
        let mut edges: BTreeMap<NodeId, Vec<Edge>> = BTreeMap::new();

        for item in &program.items {
            match item {
                Item::Fn(f) => {
                    let node = NodeId::Fn(f.name.clone());
                    table.spans.insert(node.clone(), f.span);
                    table.declared.insert(node.clone(), GroupSet::new());
                    let mut w = Walker::new(&index, node.target());
                    w.bind_params(f.params.iter().map(|p| p.name.as_str()));
                    w.walk_block(&f.body);
                    table.absorb(node.clone(), w.direct, w.direct_spans);
                    edges.insert(node, w.edges);
                }
                Item::Service(s) => {
                    for member in &s.members {
                        let (Member::Rpc(r) | Member::Stream(r)) = member;
                        let node = NodeId::Rpc { service: s.name.clone(), member: r.name.clone() };
                        table.spans.insert(node.clone(), r.span);
                        table.record_declared(&node, &s.capabilities);
                        let mut w = Walker::new(&index, node.target());
                        w.bind_params(r.params.iter().map(|p| p.name.as_str()));
                        w.walk_block(&r.body);
                        table.absorb(node.clone(), w.direct, w.direct_spans);
                        edges.insert(node, w.edges);
                    }
                }
                Item::Agent(a) => {
                    let node = NodeId::Agent(a.name.clone());
                    table.spans.insert(node.clone(), a.span);
                    // Un `agent` no tiene cláusula `with` en la gramática
                    // v0.2 -- sus capacidades son 100% inferidas. Eso es
                    // justamente lo que hace que el manifiesto MCP pueda
                    // declararlas sin que nadie las escriba a mano.
                    table.declared.insert(node.clone(), GroupSet::new());
                    let mut w = Walker::new(&index, node.target());
                    w.bind_params(a.input_fields.iter().map(|f| f.name.as_str()));
                    w.walk_block(&a.body);
                    table.absorb(node.clone(), w.direct, w.direct_spans);
                    edges.insert(node, w.edges);
                }
                Item::Component(c) => {
                    let node = NodeId::Component(c.name.clone());
                    table.spans.insert(node.clone(), c.span);
                    table.record_declared(&node, &c.capabilities);
                    let mut w = Walker::new(&index, node.target());
                    w.bind_params(c.params.iter().map(|p| p.name.as_str()));
                    w.walk_component(c);
                    table.absorb(node.clone(), w.direct, w.direct_spans);
                    edges.insert(node, w.edges);
                }
                Item::Test(t) => {
                    let node = NodeId::Test(t.name.clone());
                    table.spans.insert(node.clone(), t.span);
                    table.declared.insert(node.clone(), GroupSet::new());
                    let mut w = Walker::new(&index, node.target());
                    w.walk_block(&t.body);
                    table.absorb(node.clone(), w.direct, w.direct_spans);
                    edges.insert(node, w.edges);
                }
                _ => {}
            }
        }

        table.propagate(&edges);
        table
    }

    fn record_declared(&mut self, node: &NodeId, names: &[String]) {
        let mut groups = GroupSet::new();
        let mut unknown = Vec::new();
        for name in names {
            match CapGroup::parse(name) {
                Some(g) => {
                    groups.insert(g);
                }
                None => unknown.push(name.clone()),
            }
        }
        self.declared.insert(node.clone(), groups);
        if !unknown.is_empty() {
            self.unknown_declared.insert(node.clone(), unknown);
        }
    }

    fn absorb(&mut self, node: NodeId, direct: CapSet, spans: BTreeMap<Cap, Span>) {
        let prov = self.provenance.entry(node.clone()).or_default();
        for cap in &direct {
            if let Some(span) = spans.get(cap) {
                prov.entry(*cap).or_insert(Provenance::Direct { span: *span });
            }
        }
        self.required.insert(node, direct);
    }

    /// Punto fijo: repetir "cada nodo absorbe los efectos de lo que llama"
    /// hasta que una vuelta completa no agregue nada.
    ///
    /// Termina siempre: `Cap` es un conjunto finito y cada vuelta solo
    /// agrega, nunca quita, así que el tamaño total es monótono creciente y
    /// acotado. La cota de `MAX_ROUNDS` es un cinturón de seguridad contra
    /// un bug futuro en esa monotonía, no parte del algoritmo -- si se
    /// alcanza, el resultado sigue siendo conservador (subconjunto de lo
    /// real), nunca inventa capacidades que no existen.
    fn propagate(&mut self, edges: &BTreeMap<NodeId, Vec<Edge>>) {
        const MAX_ROUNDS: usize = 1000;
        for _ in 0..MAX_ROUNDS {
            let mut changed = false;
            for (node, callees) in edges {
                for edge in callees {
                    // Una frontera RPC no transporta efectos: ya aportó
                    // `Net.fetch` en el walker y ahí termina.
                    if edge.kind == EdgeKind::RpcBoundary {
                        continue;
                    }
                    let (callee, call_span) = (&edge.callee, &edge.span);
                    let inherited = self.required.get(callee).cloned().unwrap_or_default();
                    if inherited.is_empty() {
                        continue;
                    }
                    let mine = self.required.entry(node.clone()).or_default();
                    let mut new_caps = Vec::new();
                    for cap in &inherited {
                        if mine.insert(*cap) {
                            new_caps.push(*cap);
                            changed = true;
                        }
                    }
                    if !new_caps.is_empty() {
                        let prov = self.provenance.entry(node.clone()).or_default();
                        for cap in new_caps {
                            prov.entry(cap).or_insert(Provenance::Via {
                                callee: callee.clone(),
                                span: *call_span,
                            });
                        }
                    }
                }
            }
            if !changed {
                return;
            }
        }
    }
}

/// Tablas de nombres del programa, para distinguir en el walker una llamada
/// a `fn` de una llamada a `Servicio.rpc` de un método builtin.
struct ProgramIndex {
    fns: HashSet<String>,
    services: HashMap<String, HashSet<String>>,
    components: HashSet<String>,
}

impl ProgramIndex {
    fn build(program: &Program) -> ProgramIndex {
        let mut fns = HashSet::new();
        let mut services = HashMap::new();
        let mut components = HashSet::new();
        for item in &program.items {
            match item {
                Item::Fn(f) => {
                    fns.insert(f.name.clone());
                }
                Item::Service(s) => {
                    let members = s
                        .members
                        .iter()
                        .map(|m| {
                            let (Member::Rpc(r) | Member::Stream(r)) = m;
                            r.name.clone()
                        })
                        .collect();
                    services.insert(s.name.clone(), members);
                }
                Item::Component(c) => {
                    components.insert(c.name.clone());
                }
                _ => {}
            }
        }
        ProgramIndex { fns, services, components }
    }
}

/// Raíz con capacidades sobre la que está enraizada una expresión.
/// Ver la nota de módulo sobre por qué cuatro casos alcanzan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Root {
    /// El identificador `db` pelado (todavía no una colección).
    Db,
    /// `db.<coleccion>`, o un local ligado a una.
    DbCollection,
    Auth,
    Http,
    Crypto,
    Env,
    /// Cualquier otra cosa: un valor ordinario, sin capacidades.
    Other,
}

impl Root {
    fn receiver(self) -> Receiver {
        match self {
            Root::DbCollection => Receiver::DbCollection,
            Root::Auth => Receiver::Auth,
            Root::Http => Receiver::Http,
            Root::Crypto => Receiver::Crypto,
            Root::Env => Receiver::Env,
            Root::Db | Root::Other => Receiver::Pure,
        }
    }
}

struct Walker<'a> {
    index: &'a ProgramIndex,
    /// Pila de ámbitos léxicos. Un binding local SIEMPRE gana sobre el
    /// global del mismo nombre -- `let db = 5; db.foo()` no toca la base de
    /// datos, y tratarlo como si lo hiciera sería reportar una capacidad
    /// que el código no usa.
    scopes: Vec<HashMap<String, Root>>,
    direct: CapSet,
    direct_spans: BTreeMap<Cap, Span>,
    edges: Vec<Edge>,
    /// Dónde corre el nodo que se está recorriendo. Decide si una llamada a
    /// un `rpc` es in-process o cruza la frontera de red.
    caller_target: Target,
}

impl<'a> Walker<'a> {
    fn new(index: &'a ProgramIndex, caller_target: Target) -> Walker<'a> {
        Walker {
            index,
            scopes: vec![HashMap::new()],
            direct: CapSet::new(),
            direct_spans: BTreeMap::new(),
            edges: Vec::new(),
            caller_target,
        }
    }

    fn push_edge(&mut self, callee: NodeId, span: Span, kind: EdgeKind) {
        self.edges.push(Edge { callee, span, kind });
    }

    fn bind_params<'n>(&mut self, names: impl Iterator<Item = &'n str>) {
        for n in names {
            self.bind(n, Root::Other);
        }
    }

    fn bind(&mut self, name: &str, root: Root) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string(), root);
        }
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn lookup(&self, name: &str) -> Option<Root> {
        self.scopes.iter().rev().find_map(|s| s.get(name).copied())
    }

    fn add(&mut self, caps: CapSet, span: Span) {
        for cap in caps {
            self.direct.insert(cap);
            self.direct_spans.entry(cap).or_insert(span);
        }
    }

    fn add_one(&mut self, cap: Cap, span: Span) {
        self.direct.insert(cap);
        self.direct_spans.entry(cap).or_insert(span);
    }

    /// A qué raíz con capacidades apunta una expresión, si es que a alguna.
    fn root_of(&self, e: &Spanned<Expr>) -> Root {
        match &e.node {
            Expr::Ident(name) => {
                // El ámbito local primero: shadowing gana.
                if let Some(root) = self.lookup(name) {
                    return root;
                }
                match name.as_str() {
                    "db" => Root::Db,
                    "auth" => Root::Auth,
                    "http" => Root::Http,
                    "crypto" => Root::Crypto,
                    "env" => Root::Env,
                    _ => Root::Other,
                }
            }
            Expr::FieldAccess { base, .. } => match self.root_of(base) {
                // `db.<lo que sea>` es una colección; que exista lo valida
                // el checker, no esta pasada.
                Root::Db => Root::DbCollection,
                _ => Root::Other,
            },
            Expr::Paren(inner) | Expr::Await(inner) => self.root_of(inner),
            _ => Root::Other,
        }
    }

    fn walk_component(&mut self, c: &ComponentDecl) {
        // `Dom` no lo pide tener una `view` -- un componente puramente
        // presentacional (solo params -> JSX) es una función pura de render
        // y debe poder vivir sin capacidades. Lo que lo pide es tener
        // ESTADO reactivo o un ciclo de vida: ahí sí hay algo que el
        // navegador tiene que sostener entre renders.
        //
        // Esta línea es la que separa `LeadCard` (presentacional, sin
        // `with`) de `CrmDashboard` (`state` + `onMount`, `with Dom`) en los
        // ejemplos, sin haber tenido que anotar nada nuevo.
        if !c.state.is_empty() {
            self.add_one(Cap::Dom, c.state[0].span);
        }
        for s in &c.state {
            if let Some(init) = &s.init {
                self.walk_expr(init);
            }
            self.bind(&s.name, Root::Other);
        }
        if let Some(on_mount) = &c.on_mount {
            self.add_one(Cap::Dom, on_mount.span);
            self.push_scope();
            self.walk_block(on_mount);
            self.pop_scope();
        }
        self.walk_view(&c.view.root);
    }

    fn walk_view(&mut self, node: &ViewNode) {
        match node {
            ViewNode::Element(el) => {
                // Renderizar un componente hijo arrastra sus efectos: si el
                // hijo necesita `Dom`, el padre no puede pretender que no.
                if self.index.components.contains(&el.tag) {
                    self.push_edge(NodeId::Component(el.tag.clone()), el.span, EdgeKind::Inline);
                }
                for attr in &el.attributes {
                    if let JsxAttrValue::Expr(e) = &attr.value {
                        self.walk_expr(e);
                    }
                }
                for child in &el.children {
                    self.walk_view(child);
                }
            }
            ViewNode::Text(_) => {}
            ViewNode::Expr(e) => self.walk_expr(e),
            ViewNode::If { cond, then_branch, else_branch } => {
                self.walk_expr(cond);
                self.walk_view(then_branch);
                if let Some(e) = else_branch {
                    self.walk_view(e);
                }
            }
            ViewNode::For { item, iter, body } => {
                self.walk_expr(iter);
                self.push_scope();
                self.bind(item, Root::Other);
                self.walk_view(body);
                self.pop_scope();
            }
            ViewNode::Fragment(children) => {
                for child in children {
                    self.walk_view(child);
                }
            }
        }
    }

    fn walk_block(&mut self, block: &Block) {
        self.push_scope();
        for stmt in &block.stmts {
            self.walk_stmt(&stmt.node);
        }
        if let Some(tail) = &block.tail {
            self.walk_expr(tail);
        }
        self.pop_scope();
    }

    fn walk_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Let { name, value, .. } => {
                self.walk_expr(value);
                // Propaga la raíz: `let c = db.users;` hace que `c.insert()`
                // siga contando como escritura en la base.
                let root = self.root_of(value);
                self.bind(name, root);
            }
            Stmt::Return(Some(e)) | Stmt::Expr(e) | Stmt::Assign { value: e, .. } => {
                self.walk_expr(e)
            }
            Stmt::Return(None) => {}
            Stmt::While { cond, body } => {
                self.walk_expr(cond);
                self.walk_block(body);
            }
            // Bloque B v0: cada binding es SIEMPRE `http.get`/`http.post`
            // (el checker ya lo garantiza, ver check_parallel_stmt) --
            // caminarlo como una expresión cualquiera alcanza para que
            // `walk_call` le atribuya `Net.fetch` gratis, sin ningún caso
            // especial de capacidades acá. Que las llamadas corran
            // concurrentes en runtime no cambia QUÉ capacidades requieren
            // estáticamente, solo CUÁNDO se ejecutan.
            Stmt::Parallel { bindings, .. } => {
                for (name, value) in bindings {
                    self.walk_expr(value);
                    self.bind(name, Root::Other);
                }
            }
        }
    }

    fn walk_expr(&mut self, e: &Spanned<Expr>) {
        match &e.node {
            Expr::Int(_) | Expr::Float(_) | Expr::Str(_) | Expr::Bool(_) | Expr::Null => {}
            Expr::Ident(_) => {}
            Expr::FieldAccess { base, .. } => self.walk_expr(base),
            Expr::Call { callee, args } => {
                self.walk_call(callee, e.span);
                for a in args {
                    self.walk_expr(a);
                }
            }
            Expr::ArrayLit(items) | Expr::TupleLit(items) => {
                for i in items {
                    self.walk_expr(i);
                }
            }
            Expr::Index { base, index } => {
                self.walk_expr(base);
                self.walk_expr(index);
            }
            Expr::TupleIndex { base, .. } => self.walk_expr(base),
            Expr::StructLit { fields, .. } => {
                for (_, v) in fields {
                    self.walk_expr(v);
                }
            }
            Expr::Match { scrutinee, arms } => {
                self.walk_expr(scrutinee);
                for arm in arms {
                    self.push_scope();
                    bind_pattern(&arm.pattern, self);
                    if let Some(g) = &arm.guard {
                        self.walk_expr(g);
                    }
                    match &arm.body {
                        crate::ast::MatchArmBody::Expr(x) => self.walk_expr(x),
                        crate::ast::MatchArmBody::Block(b) => self.walk_block(b),
                    }
                    self.pop_scope();
                }
            }
            Expr::If { cond, then_block, else_block } => {
                self.walk_expr(cond);
                self.walk_block(then_block);
                self.walk_block(else_block);
            }
            Expr::Binary { left, right, .. } => {
                self.walk_expr(left);
                self.walk_expr(right);
            }
            Expr::Unary { operand, .. } => self.walk_expr(operand),
            Expr::Await(inner) | Expr::Paren(inner) => self.walk_expr(inner),
            Expr::Closure { params, body } => {
                // El cuerpo de una closure se ejecuta acá dentro (se pasa a
                // `map`/`filter`/un `onClick`), así que sus efectos son de
                // este nodo. No se difiere ni se aísla.
                self.push_scope();
                for p in params {
                    self.bind(&p.name, Root::Other);
                }
                self.walk_block(body);
                self.pop_scope();
            }
        }
    }

    /// El corazón: clasificar qué es lo que se está llamando.
    fn walk_call(&mut self, callee: &Spanned<Expr>, call_span: Span) {
        match &callee.node {
            Expr::Ident(name) => {
                if self.index.fns.contains(name) && self.lookup(name).is_none() {
                    self.push_edge(NodeId::Fn(name.clone()), call_span, EdgeKind::Inline);
                } else {
                    let caps = effect_of_free_fn(name);
                    self.add(caps, call_span);
                }
            }
            Expr::FieldAccess { base, field } => {
                // `Servicio.rpc(...)`: arista al grafo, no builtin.
                if let Expr::Ident(maybe_service) = &base.node {
                    if self.lookup(maybe_service).is_none() {
                        if let Some(members) = self.index.services.get(maybe_service) {
                            if members.contains(field) {
                                let callee = NodeId::Rpc {
                                    service: maybe_service.clone(),
                                    member: field.clone(),
                                };
                                // Desde el servidor (otro rpc, un agent, un
                                // test) la llamada es in-process y los
                                // efectos propagan. Desde el navegador es un
                                // `fetch` y lo único que el llamador hace de
                                // verdad es red -- ver `EdgeKind::RpcBoundary`.
                                if self.caller_target == Target::Server {
                                    self.push_edge(callee, call_span, EdgeKind::Inline);
                                } else {
                                    self.add_one(Cap::Net(NetOp::Fetch), call_span);
                                    self.push_edge(callee, call_span, EdgeKind::RpcBoundary);
                                }
                                return;
                            }
                        }
                    }
                }
                let recv = self.root_of(base).receiver();
                let caps = effect_of_method(recv, field);
                self.add(caps, call_span);
                // El receptor puede tener efectos propios:
                // `db.users.all().map(...)` -- la base es una llamada.
                self.walk_expr(base);
            }
            other => {
                // Llamada a algo calculado (una closure en una variable,
                // etc.). No se puede resolver estáticamente; se recorre por
                // si el propio callee tiene efectos.
                let _ = other;
                self.walk_expr(callee);
            }
        }
    }
}

/// Los bindings de un patrón de `match` entran al ámbito del brazo como
/// valores ordinarios: un patrón nunca puede ligar una raíz con capacidades
/// (no hay forma de hacer `match` sobre `db`).
fn bind_pattern(pattern: &crate::ast::Pattern, w: &mut Walker) {
    use crate::ast::Pattern;
    match pattern {
        Pattern::Bind(name) | Pattern::Type(name, _) => w.bind(name, Root::Other),
        Pattern::Variant { fields: Some(fields), .. } => {
            for f in fields {
                bind_pattern(&f.pattern, w);
            }
        }
        Pattern::Variant { fields: None, .. } | Pattern::Literal(_) => {}
        Pattern::Or(alts) => {
            for a in alts {
                bind_pattern(a, w);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::{is_op_allowed, DbOp, NetOp};
    use crate::lexer;
    use crate::parser;

    fn infer(src: &str) -> EffectTable {
        let tokens = lexer::tokenize(src).expect("lex");
        let program = parser::parse(tokens).expect("parse");
        EffectTable::infer(&program)
    }

    const PRELUDE: &str = r#"
type User = { id: Int, name: String }
db { users: User[] }
"#;

    fn with_prelude(body: &str) -> String {
        format!("{PRELUDE}{body}")
    }

    #[test]
    fn rpc_que_lee_requiere_db_read() {
        let t = infer(&with_prelude(
            r#"
service S with Db {
    rpc list() -> User[] { db.users.all() }
}
"#,
        ));
        let node = NodeId::Rpc { service: "S".into(), member: "list".into() };
        assert_eq!(t.required(&node), CapSet::from([Cap::Db(DbOp::Read)]));
    }

    #[test]
    fn rpc_que_escribe_requiere_db_write() {
        let t = infer(&with_prelude(
            r#"
service S with Db {
    rpc add(name: String) -> User {
        db.users.insert(User { id: 0, name: name })
    }
}
"#,
        ));
        let node = NodeId::Rpc { service: "S".into(), member: "add".into() };
        assert_eq!(t.required(&node), CapSet::from([Cap::Db(DbOp::Write)]));
    }

    /// El caso que motiva todo el módulo: el efecto está en un `fn`, la
    /// declaración `with` está en el `service`, y hay un salto entre medio.
    #[test]
    fn efecto_se_propaga_desde_un_fn_llamado() {
        let t = infer(&with_prelude(
            r#"
fn cuantos() -> Int { db.users.all().length() }
service S with Db {
    rpc total() -> Int { cuantos() }
}
"#,
        ));
        let rpc = NodeId::Rpc { service: "S".into(), member: "total".into() };
        let f = NodeId::Fn("cuantos".into());
        assert_eq!(t.required(&f), CapSet::from([Cap::Db(DbOp::Read)]));
        assert_eq!(
            t.required(&rpc),
            CapSet::from([Cap::Db(DbOp::Read)]),
            "el rpc tiene que heredar el efecto del fn que llama"
        );
    }

    #[test]
    fn propagacion_transitiva_de_tres_saltos() {
        let t = infer(&with_prelude(
            r#"
fn c() -> Int { db.users.all().length() }
fn b() -> Int { c() }
fn a() -> Int { b() }
service S with Db {
    rpc go() -> Int { a() }
}
"#,
        ));
        let rpc = NodeId::Rpc { service: "S".into(), member: "go".into() };
        assert_eq!(t.required(&rpc), CapSet::from([Cap::Db(DbOp::Read)]));
    }

    /// Punto fijo de verdad: sin iterar hasta converger, esto se colgaría o
    /// daría un resultado incompleto según el orden de recorrido.
    #[test]
    fn recursion_mutua_converge() {
        let t = infer(&with_prelude(
            r#"
fn par(n: Int) -> Int { impar(n) }
fn impar(n: Int) -> Int { db.users.all().length() + par(n) }
"#,
        ));
        assert_eq!(t.required(&NodeId::Fn("par".into())), CapSet::from([Cap::Db(DbOp::Read)]));
        assert_eq!(t.required(&NodeId::Fn("impar".into())), CapSet::from([Cap::Db(DbOp::Read)]));
    }

    #[test]
    fn recursion_directa_converge() {
        let t = infer(&with_prelude(
            r#"
fn bucle(n: Int) -> Int { bucle(n) }
"#,
        ));
        assert!(t.required(&NodeId::Fn("bucle".into())).is_empty());
    }

    #[test]
    fn fn_puro_no_requiere_nada() {
        let t = infer("fn doble(x: Int) -> Int { x * 2 }");
        assert!(t.required(&NodeId::Fn("doble".into())).is_empty());
    }

    /// El invariante del que depende `root_of`. Si esto se rompe, la pasada
    /// necesita tipos.
    #[test]
    fn shadowing_local_gana_sobre_global() {
        let t = infer(&with_prelude(
            r#"
fn enganio() -> Int {
    let db = 5;
    db.toString().length()
}
"#,
        ));
        assert!(
            t.required(&NodeId::Fn("enganio".into())).is_empty(),
            "un local llamado 'db' no es la base de datos"
        );
    }

    #[test]
    fn alias_local_de_coleccion_conserva_el_efecto() {
        let t = infer(&with_prelude(
            r#"
service S with Db {
    rpc via_alias() -> User[] {
        let c = db.users;
        c.all()
    }
}
"#,
        ));
        let node = NodeId::Rpc { service: "S".into(), member: "via_alias".into() };
        assert_eq!(
            t.required(&node),
            CapSet::from([Cap::Db(DbOp::Read)]),
            "pasar la coleccion por un let no debe perder el efecto"
        );
    }

    #[test]
    fn efectos_dentro_de_una_closure_cuentan() {
        let t = infer(&with_prelude(
            r#"
service S with Db {
    rpc raro() -> Int {
        let ids = db.users.all().map(|u: User| { db.users.insert(u); 1 });
        ids.length()
    }
}
"#,
        ));
        let node = NodeId::Rpc { service: "S".into(), member: "raro".into() };
        assert_eq!(
            t.required(&node),
            CapSet::from([Cap::Db(DbOp::Read), Cap::Db(DbOp::Write)])
        );
    }

    #[test]
    fn now_marca_time() {
        let t = infer("fn cuando() -> Timestamp { now() }");
        assert_eq!(t.required(&NodeId::Fn("cuando".into())), CapSet::from([Cap::Time]));
    }

    #[test]
    fn http_marca_net_fetch() {
        let t = infer(r#"fn traer() -> String { http.get("https://x.test") }"#);
        assert_eq!(
            t.required(&NodeId::Fn("traer".into())),
            CapSet::from([Cap::Net(NetOp::Fetch)])
        );
    }

    /// Bloque C: `infer(...)` es solo otro identificador libre para el
    /// walker (no hace falta ningún caso especial en este archivo) --
    /// `effect_of_free_fn("infer")` ya lo resuelve a `Cap::Llm`.
    #[test]
    fn infer_marca_llm() {
        let t = infer(
            r#"
type Triage = { priority: String }
service S with Llm {
    rpc triage(p: String) -> Result<Triage, LlmError> { infer(p) }
}
"#,
        );
        let node = NodeId::Rpc { service: "S".into(), member: "triage".into() };
        assert_eq!(t.required(&node), CapSet::from([Cap::Llm]));
    }

    #[test]
    fn env_get_secret_marca_env_secret() {
        let t = infer(r#"fn f() -> String? { env.getSecret("X") }"#);
        assert_eq!(t.required(&NodeId::Fn("f".into())), CapSet::from([Cap::Env(crate::effects::EnvOp::Secret)]));
    }

    #[test]
    fn env_get_public_marca_env_public() {
        let t = infer(r#"fn f() -> String? { env.getPublic("X") }"#);
        assert_eq!(t.required(&NodeId::Fn("f".into())), CapSet::from([Cap::Env(crate::effects::EnvOp::Public)]));
    }

    /// Bloque B v0: cada binding de `parallel` es una llamada de expresión
    /// normal para el walker -- caminarla ya le atribuye `Net.fetch`, sin
    /// ningún caso especial de capacidades (solo `walk_stmt` necesitó un
    /// brazo nuevo, no este archivo entero).
    #[test]
    fn parallel_marca_net_fetch() {
        let t = infer(r#"fn f(u1: String, u2: String) -> String { parallel { a = http.get(u1); b = http.get(u2); } a }"#);
        assert_eq!(t.required(&NodeId::Fn("f".into())), CapSet::from([Cap::Net(NetOp::Fetch)]));
    }

    #[test]
    fn agente_infiere_sus_capacidades_sin_declararlas() {
        let t = infer(&with_prelude(
            r#"
agent Contar {
    description: "cuenta usuarios"
    input: { q: String }
    output: Int
    execute { db.users.all().length() }
}
"#,
        ));
        let node = NodeId::Agent("Contar".into());
        assert_eq!(t.required(&node), CapSet::from([Cap::Db(DbOp::Read)]));
        assert!(t.declared(&node).is_empty());
    }

    #[test]
    fn componente_presentacional_no_requiere_dom() {
        let t = infer(&with_prelude(
            r#"
component Tarjeta(u: User) {
    view { <div>{u.name}</div> }
}
"#,
        ));
        assert!(
            t.required(&NodeId::Component("Tarjeta".into())).is_empty(),
            "un componente sin estado es una funcion de render pura"
        );
    }

    #[test]
    fn componente_con_estado_requiere_dom() {
        let t = infer(&with_prelude(
            r#"
component Panel with Dom {
    state n: Int = 0
    view { <div>{n}</div> }
}
"#,
        ));
        let node = NodeId::Component("Panel".into());
        assert!(t.required(&node).contains(&Cap::Dom));
        assert!(t.declared(&node).contains(&CapGroup::Dom));
        assert!(t.unused_declared(&node).is_empty());
    }

    /// El caso de fuga que el sistema existe para atrapar: un componente que
    /// llega a la base de datos a traves de un `fn` compartido.
    #[test]
    fn componente_que_llama_fn_con_db_hereda_db() {
        let t = infer(&with_prelude(
            r#"
fn contar() -> Int { db.users.all().length() }
component Fuga with Dom {
    state n: Int = contar()
    view { <div>{n}</div> }
}
"#,
        ));
        let node = NodeId::Component("Fuga".into());
        assert!(
            t.required(&node).contains(&Cap::Db(DbOp::Read)),
            "el componente alcanza la base a traves de contar()"
        );
    }

    /// La frontera. Un componente que llama a un rpc hace una peticion HTTP
    /// (`gen/*/client.ts` emite `await fetch(...)`); los efectos de servidor
    /// NO cruzan. Sin esto, todo componente de toda app "requeriria" Db y la
    /// garantia de aislamiento seria inutil por ruidosa.
    #[test]
    fn llamar_un_rpc_desde_el_navegador_no_arrastra_db() {
        let t = infer(&with_prelude(
            r#"
service S with Db {
    rpc list() -> User[] { db.users.all() }
}
component Panel with Dom {
    state us: User[] = []
    onMount { us = S.list(); }
    view { <div>{us.length()}</div> }
}
"#,
        ));
        let comp = NodeId::Component("Panel".into());
        let req = t.required(&comp);
        assert!(!req.contains(&Cap::Db(DbOp::Read)), "Db no debe cruzar la frontera RPC: {req:?}");
        assert!(req.contains(&Cap::Net(NetOp::Fetch)), "un rpc desde el navegador es un fetch");
        assert!(req.contains(&Cap::Dom));
        assert!(
            req.iter().all(|c| is_op_allowed(Target::Browser, *c)),
            "un componente jamas deberia requerir algo prohibido en el navegador: {req:?}"
        );
    }

    /// La otra cara: entre nodos de servidor la llamada es in-process (el
    /// interprete la resuelve sin red), asi que los efectos SI propagan.
    #[test]
    fn un_rpc_llamando_a_otro_rpc_si_propaga() {
        let t = infer(&with_prelude(
            r#"
service S with Db {
    rpc list() -> User[] { db.users.all() }
    rpc total() -> Int { S.list().length() }
}
"#,
        ));
        let total = NodeId::Rpc { service: "S".into(), member: "total".into() };
        assert!(t.required(&total).contains(&Cap::Db(DbOp::Read)));
        assert!(
            !t.required(&total).contains(&Cap::Net(NetOp::Fetch)),
            "en el servidor no hay fetch de por medio"
        );
    }

    /// Un `fn` compartido SI filtra: no hay frontera que lo lave, el codigo
    /// termina en el bundle del navegador tal cual.
    #[test]
    fn un_fn_compartido_no_es_una_frontera() {
        let t = infer(&with_prelude(
            r#"
fn contar() -> Int { db.users.all().length() }
component Fuga with Dom {
    state n: Int = contar()
    view { <div>{n}</div> }
}
"#,
        ));
        assert!(t.required(&NodeId::Component("Fuga".into())).contains(&Cap::Db(DbOp::Read)));
    }

    #[test]
    fn componente_padre_hereda_efectos_del_hijo() {
        let t = infer(&with_prelude(
            r#"
component Hijo with Dom {
    state n: Int = 0
    view { <div>{n}</div> }
}
component Padre {
    view { <Hijo /> }
}
"#,
        ));
        assert!(t.required(&NodeId::Component("Padre".into())).contains(&Cap::Dom));
    }

    #[test]
    fn capacidad_declarada_sin_usar_se_detecta() {
        let t = infer(&with_prelude(
            r#"
service S with Db, Net {
    rpc list() -> User[] { db.users.all() }
}
"#,
        ));
        let node = NodeId::Rpc { service: "S".into(), member: "list".into() };
        assert_eq!(t.unused_declared(&node), GroupSet::from([CapGroup::Net]));
    }

    #[test]
    fn capacidad_no_builtin_se_preserva_como_desconocida() {
        let t = infer(&with_prelude(
            r#"
capability Metrics { record }
service S with Db, Metrics {
    rpc list() -> User[] { db.users.all() }
}
"#,
        ));
        let node = NodeId::Rpc { service: "S".into(), member: "list".into() };
        assert_eq!(t.unknown_declared(&node), ["Metrics"]);
    }

    /// Lo que hace utilizable el diagnostico de la iteracion 3.
    #[test]
    fn la_cadena_explica_el_origen() {
        let t = infer(&with_prelude(
            r#"
fn hondo() -> Int { db.users.all().length() }
fn medio() -> Int { hondo() }
component Fuga with Dom {
    state n: Int = medio()
    view { <div>{n}</div> }
}
"#,
        ));
        let node = NodeId::Component("Fuga".into());
        let rendered = t.render_chain(&node, Cap::Db(DbOp::Read)).expect("debe haber cadena");
        assert_eq!(rendered, "component Fuga -> fn medio -> fn hondo");
    }

    #[test]
    fn cadena_de_un_solo_eslabon_no_se_renderiza() {
        let t = infer(&with_prelude(
            r#"
service S with Db {
    rpc list() -> User[] { db.users.all() }
}
"#,
        ));
        let node = NodeId::Rpc { service: "S".into(), member: "list".into() };
        assert!(t.render_chain(&node, Cap::Db(DbOp::Read)).is_none());
        assert_eq!(t.chain(&node, Cap::Db(DbOp::Read)).len(), 1);
    }

    /// Con recursion mutua la cadena podria ciclar; `visited` lo corta.
    #[test]
    fn la_cadena_termina_con_recursion_mutua() {
        let t = infer(&with_prelude(
            r#"
fn par(n: Int) -> Int { impar(n) }
fn impar(n: Int) -> Int { db.users.all().length() + par(n) }
"#,
        ));
        let chain = t.chain(&NodeId::Fn("par".into()), Cap::Db(DbOp::Read));
        assert!(!chain.is_empty());
        assert!(chain.len() <= 3, "la cadena no debe ciclar, fue {}", chain.len());
    }

    #[test]
    fn stream_con_subscribe_marca_db_subscribe() {
        let t = infer(&with_prelude(
            r#"
service S with Db {
    stream watch() -> User {
        while true { db.users.subscribe() }
    }
}
"#,
        ));
        let node = NodeId::Rpc { service: "S".into(), member: "watch".into() };
        assert!(t.required(&node).contains(&Cap::Db(DbOp::Subscribe)));
    }

    // ---- Iteracion 3: imposicion ----

    fn violaciones(src: &str) -> Vec<Violation> {
        let tokens = lexer::tokenize(src).expect("lex");
        let program = parser::parse(tokens).expect("parse");
        let user_caps: HashSet<String> = program
            .items
            .iter()
            .filter_map(|i| match i {
                crate::ast::Item::Capability(c) => Some(c.name.clone()),
                _ => None,
            })
            .collect();
        EffectTable::infer(&program).violations(&user_caps)
    }

    #[test]
    fn programa_correcto_no_tiene_violaciones() {
        let v = violaciones(&with_prelude(
            r#"
service S with Db {
    rpc list() -> User[] { db.users.all() }
}
component Panel with Dom {
    state us: User[] = []
    onMount { us = S.list(); }
    view { <div>{us.length()}</div> }
}
"#,
        ));
        assert!(v.is_empty(), "no deberia haber violaciones: {v:?}");
    }

    #[test]
    fn rpc_sin_declarar_db_es_violacion() {
        let v = violaciones(&with_prelude(
            r#"
service S {
    rpc list() -> User[] { db.users.all() }
}
"#,
        ));
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].kind, ViolationKind::Undeclared { cap: Cap::Db(DbOp::Read) });
        assert!(v[0].message().contains("with Db"));
    }

    /// El caso central: fuga de la base al navegador via un `fn` compartido.
    #[test]
    fn componente_que_alcanza_db_es_imposible_no_solo_indeclarado() {
        let v = violaciones(&with_prelude(
            r#"
fn contar() -> Int { db.users.all().length() }
component Fuga with Dom {
    state n: Int = 0
    onMount { n = contar(); }
    view { <div>{n}</div> }
}
"#,
        ));
        let imposibles: Vec<&Violation> = v
            .iter()
            .filter(|x| matches!(x.kind, ViolationKind::ImpossibleInTarget { .. }))
            .collect();
        assert_eq!(imposibles.len(), 1, "se esperaba exactamente una: {v:?}");
        let msg = imposibles[0].message();
        assert!(msg.contains("browser"), "{msg}");
        assert!(msg.contains("component Fuga -> fn contar"), "falta la cadena: {msg}");
        // No debe ademas pedirle que declare `with Db`: seria mandarlo a
        // arreglar el error equivocado.
        assert!(
            !v.iter().any(|x| matches!(
                x.kind,
                ViolationKind::Undeclared { cap: Cap::Db(DbOp::Read) }
            )),
            "imposible debe suprimir indeclarado: {v:?}"
        );
    }

    #[test]
    fn componente_que_declara_db_es_violacion() {
        let v = violaciones(&with_prelude(
            r#"
component X with Db {
    state n: Int = 0
    view { <div>{n}</div> }
}
"#,
        ));
        assert!(v
            .iter()
            .any(|x| x.kind == ViolationKind::ForbiddenDeclaration { group: CapGroup::Db }));
    }

    #[test]
    fn capacidad_mal_escrita_se_reporta() {
        let v = violaciones(&with_prelude(
            r#"
service S with Bd {
    rpc list() -> User[] { db.users.all() }
}
"#,
        ));
        assert!(v.iter().any(|x| matches!(
            &x.kind,
            ViolationKind::UnknownCapability { name } if name == "Bd"
        )));
    }

    #[test]
    fn capability_declarada_por_el_usuario_es_legal() {
        let v = violaciones(&with_prelude(
            r#"
capability Metrics { record }
service S with Db, Metrics {
    rpc list() -> User[] { db.users.all() }
}
"#,
        ));
        assert!(
            !v.iter().any(|x| matches!(x.kind, ViolationKind::UnknownCapability { .. })),
            "'with Metrics' con 'capability Metrics' declarada es legal: {v:?}"
        );
    }

    /// `Time` implicita en el servidor: sin esto, casi todo rpc que inserta
    /// tendria que escribir `with Db, Time` (medido en 6 rpc de 3 ejemplos).
    #[test]
    fn time_es_implicita_en_el_servidor() {
        let v = violaciones(&with_prelude(
            r#"
type Evento = { id: Int, cuando: Timestamp }
service S with Db {
    rpc marcar() -> Timestamp { now() }
}
"#,
        ));
        assert!(v.is_empty(), "now() no deberia exigir 'with Time': {v:?}");
    }

    /// ...pero `Shared` sigue siendo verificablemente determinista: el punto
    /// de modelar `Time` como capacidad no se pierde.
    #[test]
    fn time_no_es_implicita_en_shared() {
        assert!(crate::effects::implicit_caps(Target::Shared).is_empty());
        assert!(!is_op_allowed(Target::Shared, Cap::Time));
    }

    #[test]
    fn net_fetch_es_implicita_en_el_navegador() {
        let v = violaciones(&with_prelude(
            r#"
service S with Db {
    rpc list() -> User[] { db.users.all() }
}
component P with Dom {
    state us: User[] = []
    onMount { us = S.list(); }
    view { <div>{us.length()}</div> }
}
"#,
        ));
        assert!(v.is_empty(), "llamar al propio backend no deberia exigir 'with Net': {v:?}");
    }

    /// Un `fn` es polimorfico en entorno: nunca es el que falla. El error
    /// aparece en quien lo usa mal, que es quien puede arreglarlo.
    #[test]
    fn un_fn_con_efectos_no_es_violacion_por_si_mismo() {
        let v = violaciones(&with_prelude(
            r#"
fn contar() -> Int { db.users.all().length() }
service S with Db {
    rpc total() -> Int { contar() }
}
"#,
        ));
        assert!(v.is_empty(), "un fn usado correctamente desde un rpc esta bien: {v:?}");
    }

    #[test]
    fn los_tests_no_declaran_capacidades() {
        let v = violaciones(&with_prelude(
            r#"
service S with Db {
    rpc add(n: String) -> User { db.users.insert(User { id: 0, name: n }) }
}
test "crea" {
    let u = S.add("x");
    assert(u.name == "x");
}
"#,
        ));
        assert!(v.is_empty(), "un test corre con acceso total: {v:?}");
    }

    #[test]
    fn un_agent_no_necesita_declarar_pero_sus_efectos_se_conocen() {
        let src = with_prelude(
            r#"
agent Contar {
    description: "cuenta"
    input: { q: String }
    output: Int
    execute { db.users.all().length() }
}
"#,
        );
        assert!(violaciones(&src).is_empty(), "un agent no tiene donde declarar");
        let t = infer(&src);
        assert!(t.required(&NodeId::Agent("Contar".into())).contains(&Cap::Db(DbOp::Read)));
    }

    #[test]
    fn el_target_de_cada_nodo_es_el_correcto() {
        assert_eq!(NodeId::Fn("x".into()).target(), Target::Shared);
        assert_eq!(NodeId::Component("X".into()).target(), Target::Browser);
        assert_eq!(NodeId::Agent("X".into()).target(), Target::Server);
        assert_eq!(
            NodeId::Rpc { service: "S".into(), member: "m".into() }.target(),
            Target::Server
        );
    }
}
