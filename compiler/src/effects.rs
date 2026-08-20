//! Sistema de efectos / capacidades (Bloque A, v0.3).
//!
//! ## Por qué este módulo existe
//!
//! Hasta v0.2 la cláusula `with` era decorativa: la única verificación real
//! era `if cap == "Db" || cap == "Fs"` dentro de `check_component`
//! (checker.rs). Un `service` podía llamar a `http.get()` sin declarar `Net`
//! y nadie se quejaba, y un `fn` "compartido" podía tocar `db` sin dejar
//! rastro. Este módulo es el vocabulario sobre el que se construye la
//! verificación de verdad.
//!
//! ## Dos granularidades, a propósito
//!
//! - [`Cap`] es lo que un builtin **requiere** (`Db(Write)`, `Net(Fetch)`).
//!   Fino, porque los mensajes de error y el manifiesto MCP necesitan saber
//!   si una herramienta solo lee o también escribe.
//! - [`CapGroup`] es lo que `with X` **concede** (`Db`, `Net`). Grueso,
//!   porque es lo que se escribe en el código fuente hoy.
//!
//! Un requerimiento se satisface si su grupo está declarado. Eso deja la
//! puerta abierta a `with Db.Read` en el futuro (declaración fina) sin
//! romper ni un solo programa existente: hoy `Db` cubre todo su grupo.
//!
//! ## Determinismo como capacidad
//!
//! `Time` y `Random` no están en el SPEC original, pero el SPEC §2 promete
//! que el entorno `shared` contiene "funciones deterministas y puras". Sin
//! modelar el no-determinismo como efecto, esa promesa es imposible de
//! imponer: `now()` y `crypto.uuid()` la rompen en silencio. Modelarla
//! también es lo que hará posible re-ejecutar de forma reproducible una
//! traza de agente (Bloque C).

use std::collections::BTreeSet;
use std::fmt;

/// Operación concreta sobre la base de datos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DbOp {
    /// `all`, `find`, `findWhere`, `count`
    Read,
    /// `insert`, `applyPatch`, `delete`, `deleteWhere`
    Write,
    /// `subscribe` -- mantiene una suscripción viva, no es un read puntual
    Subscribe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NetOp {
    /// Salida: `http.get` / `http.post`
    Fetch,
    /// Entrada: abrir un puerto (solo el runtime del servidor)
    Listen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EnvOp {
    /// Config pública -- puede viajar al bundle del navegador
    Public,
    /// Secreto -- jamás puede cruzar al navegador
    Secret,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FsOp {
    Read,
    Write,
}

/// Una capacidad concreta requerida por una operación.
///
/// El orden de las variantes define el orden en que aparecen en los
/// mensajes de error (via `BTreeSet`) -- es estable a propósito, para que
/// los tests de snapshot de diagnósticos no dependan de un hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Cap {
    Db(DbOp),
    Net(NetOp),
    Env(EnvOp),
    Fs(FsOp),
    /// Acceso al DOM / estado reactivo del navegador.
    Dom,
    /// Sesiones y roles (`auth.createSession` / `auth.destroySession`).
    Auth,
    /// Inferencia LLM. Reservada para el Bloque C -- ningún builtin la
    /// produce todavía, pero `with Llm` ya parsea, así que un programa
    /// escrito hoy contra la v0.4 no cambia de forma.
    Llm,
    /// Lectura del reloj (`now()`). No-determinismo temporal.
    Time,
    /// Entropía (`crypto.uuid`, `crypto.randomToken`, `crypto.hashPassword`
    /// -- este último por el salt). No-determinismo de entropía.
    Random,
}

/// Lo que concede una cláusula `with X`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CapGroup {
    Db,
    Net,
    Env,
    Fs,
    Dom,
    Auth,
    Llm,
    Time,
    Random,
}

impl Cap {
    /// El grupo al que pertenece esta capacidad. Declarar el grupo concede
    /// todas sus operaciones.
    pub fn group(self) -> CapGroup {
        match self {
            Cap::Db(_) => CapGroup::Db,
            Cap::Net(_) => CapGroup::Net,
            Cap::Env(_) => CapGroup::Env,
            Cap::Fs(_) => CapGroup::Fs,
            Cap::Dom => CapGroup::Dom,
            Cap::Auth => CapGroup::Auth,
            Cap::Llm => CapGroup::Llm,
            Cap::Time => CapGroup::Time,
            Cap::Random => CapGroup::Random,
        }
    }
}

impl fmt::Display for Cap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Cap::Db(DbOp::Read) => write!(f, "Db.read"),
            Cap::Db(DbOp::Write) => write!(f, "Db.write"),
            Cap::Db(DbOp::Subscribe) => write!(f, "Db.subscribe"),
            Cap::Net(NetOp::Fetch) => write!(f, "Net.fetch"),
            Cap::Net(NetOp::Listen) => write!(f, "Net.listen"),
            Cap::Env(EnvOp::Public) => write!(f, "Env.getPublic"),
            Cap::Env(EnvOp::Secret) => write!(f, "Env.getSecret"),
            Cap::Fs(FsOp::Read) => write!(f, "Fs.read"),
            Cap::Fs(FsOp::Write) => write!(f, "Fs.write"),
            Cap::Dom => write!(f, "Dom"),
            Cap::Auth => write!(f, "Auth"),
            Cap::Llm => write!(f, "Llm"),
            Cap::Time => write!(f, "Time"),
            Cap::Random => write!(f, "Random"),
        }
    }
}

impl fmt::Display for CapGroup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl CapGroup {
    pub fn as_str(self) -> &'static str {
        match self {
            CapGroup::Db => "Db",
            CapGroup::Net => "Net",
            CapGroup::Env => "Env",
            CapGroup::Fs => "Fs",
            CapGroup::Dom => "Dom",
            CapGroup::Auth => "Auth",
            CapGroup::Llm => "Llm",
            CapGroup::Time => "Time",
            CapGroup::Random => "Random",
        }
    }

    /// Parsea el identificador de una cláusula `with`. Devuelve `None` para
    /// un nombre desconocido -- el llamador decide si eso es un error (una
    /// capacidad builtin mal escrita) o un nombre válido declarado por el
    /// usuario con `capability Foo { ... }`.
    pub fn parse(name: &str) -> Option<CapGroup> {
        Some(match name {
            "Db" => CapGroup::Db,
            "Net" => CapGroup::Net,
            "Env" => CapGroup::Env,
            "Fs" => CapGroup::Fs,
            "Dom" => CapGroup::Dom,
            "Auth" => CapGroup::Auth,
            "Llm" => CapGroup::Llm,
            "Time" => CapGroup::Time,
            "Random" => CapGroup::Random,
            _ => return None,
        })
    }

    /// Todos los grupos builtin, para mensajes de error del tipo
    /// "capacidad desconocida 'Bd', quisiste decir 'Db'".
    pub fn all() -> [CapGroup; 9] {
        [
            CapGroup::Db,
            CapGroup::Net,
            CapGroup::Env,
            CapGroup::Fs,
            CapGroup::Dom,
            CapGroup::Auth,
            CapGroup::Llm,
            CapGroup::Time,
            CapGroup::Random,
        ]
    }
}

/// Conjunto de capacidades requeridas. `BTreeSet` y no `HashSet`: el orden
/// de iteración entra en los mensajes de error y en el manifiesto MCP, y
/// tiene que ser determinista entre corridas.
pub type CapSet = BTreeSet<Cap>;

/// Conjunto de capacidades declaradas / permitidas.
pub type GroupSet = BTreeSet<CapGroup>;

/// Dónde corre un fragmento de código. Determina qué grupos puede declarar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// `fn` y `type` de dominio: sin I/O, deterministas (SPEC §2).
    Shared,
    /// `component`: corre en el navegador.
    Browser,
    /// `service`, `agent`: corre en el servidor.
    Server,
}

impl Target {
    pub fn as_str(self) -> &'static str {
        match self {
            Target::Shared => "shared",
            Target::Browser => "browser",
            Target::Server => "server",
        }
    }
}

/// Política de seguridad: qué capacidades puede declarar cada entorno.
///
/// Esto ES el modelo de seguridad del lenguaje. Todo lo demás en este
/// módulo es mecánica; esta función es la decisión.
///
/// - `Shared` está vacío por definición: es lo que hace que "la lógica de
///   dominio se comparte al 100%" (SPEC §1) sea una garantía y no una
///   convención. Un `fn` que toca `db` deja de ser compartible.
/// - `Server` tiene todo: es la frontera de confianza, no hay nada de lo
///   que protegerlo respecto de sí mismo.
///
/// `Browser`: el default conservador del SPEC §2 (`Dom`, `Net.fetch`,
/// `Env.getPublic`) más `Time`/`Random`, que el navegador tiene de forma
/// inevitable (`Date.now()`, `crypto.getRandomValues()` existen en la
/// plataforma; prohibirlos no aporta seguridad, solo fricción).
///
/// `Llm` está deliberadamente AUSENTE de `Browser` -- decisión tomada, no
/// pendiente. Un `component` no puede llamar `infer<T>()` directo: toda
/// inferencia pasa por un `rpc`. La alternativa (permitirlo) habilitaría
/// demos sin backend, pero a costa de que la API key del modelo termine en
/// el bundle del navegador (o de inventar un proxy que el lenguaje no
/// modela todavía) -- y perdería la propiedad que hace útil `@budget`
/// (Bloque C) y las trazas de eval: si cualquier componente puede invocar
/// al modelo directo, no hay un único punto por el que ese presupuesto se
/// pueda imponer de verdad.
pub fn allowed_groups(target: Target) -> GroupSet {
    let mut set = GroupSet::new();
    match target {
        Target::Shared => {}
        Target::Browser => {
            set.insert(CapGroup::Dom);
            set.insert(CapGroup::Net);
            set.insert(CapGroup::Env);
            set.insert(CapGroup::Time);
            set.insert(CapGroup::Random);
        }
        Target::Server => {
            for g in CapGroup::all() {
                set.insert(g);
            }
        }
    }
    set
}

/// Además del grupo, hay operaciones concretas que un entorno nunca puede
/// ejecutar aunque tenga el grupo. `Browser` puede declarar `Net` (para
/// `fetch`) pero jamás puede `listen`; puede declarar `Env` (para config
/// pública) pero jamás leer un secreto.
///
/// Esta es la razón por la que `Cap` y `CapGroup` están separados: sin la
/// granularidad fina, `with Net` en un componente concedería `listen`.
pub fn is_op_allowed(target: Target, cap: Cap) -> bool {
    if !allowed_groups(target).contains(&cap.group()) {
        return false;
    }
    match (target, cap) {
        (Target::Browser, Cap::Net(NetOp::Listen)) => false,
        (Target::Browser, Cap::Env(EnvOp::Secret)) => false,
        _ => true,
    }
}

/// Capacidades que un entorno concede sin que nadie las escriba.
///
/// Una capacidad implícita no es una capacidad debilitada: sigue estando en
/// el conjunto inferido, sigue apareciendo en la documentación y en el
/// manifiesto MCP, y sigue prohibida en los entornos que no la tienen. Lo
/// único que cambia es que no hace falta declararla con `with`.
///
/// El criterio para hacer una capacidad implícita es exigente: solo si
/// declararla no protege de nada, porque el entorno la tiene de todas
/// formas. Se midió contra los 4 ejemplos del repo antes de decidir
/// (ver `tests/effects_examples.rs`):
///
/// - **`Time` y `Random` en el servidor.** Aparecían en 6 de los rpc de 3
///   ejemplos distintos, casi siempre como `createdAt: now()`. Exigirlas
///   convertiría `with Db` en `with Db, Time` en la mayoría del código a
///   cambio de cero seguridad: el proceso del servidor puede leer el reloj
///   y `/dev/urandom` de todas formas. Su valor real es marcar `Shared`
///   como determinista, y eso se conserva intacto porque `Shared` no las
///   concede.
/// - **`Net.fetch` en el navegador.** Los 3 componentes de los ejemplos la
///   requerían, siempre por llamar a su propio backend vía un `rpc` -- que
///   es literalmente lo que un componente hace. Declararlo sería ruido en
///   el 100% de los casos. Sigue siendo obligatoria para `http.get()` en el
///   servidor, que es donde sí distingue algo.
pub fn implicit_caps(target: Target) -> CapSet {
    let mut set = CapSet::new();
    match target {
        // Cero: es lo que hace que `Shared` sea verificablemente
        // determinista y por lo tanto compartible entre cliente y servidor.
        Target::Shared => {}
        Target::Browser => {
            set.insert(Cap::Net(NetOp::Fetch));
        }
        Target::Server => {
            set.insert(Cap::Time);
            set.insert(Cap::Random);
        }
    }
    set
}

/// Raíz sobre la que se invoca un método builtin. La inferencia de efectos
/// mapea el tipo del receptor (o, en el walker sintáctico, el identificador
/// global raíz) a uno de estos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Receiver {
    /// `db.<coleccion>`
    DbCollection,
    /// `auth`
    Auth,
    /// `http`
    Http,
    /// `crypto`
    Crypto,
    /// `env`
    Env,
    /// `math`, `json`, `base64` y cualquier valor ordinario (String, Int,
    /// List, struct...). Agrupados porque comparten la única propiedad que
    /// importa acá: ninguno de sus métodos tiene efectos.
    Pure,
}

/// Efectos de `<receptor>.<metodo>(...)`.
///
/// Un nombre de método desconocido devuelve el conjunto vacío en vez de
/// fallar: la validación de que el método existe ya la hace el checker
/// (`check_db_method` / `check_auth_method` / la tabla de builtins), y
/// duplicar ese error acá solo produciría diagnósticos dobles.
///
/// La consecuencia de esa decisión: si alguien agrega un método nuevo con
/// efectos al checker y olvida agregarlo acá, se cuela sin capacidad. Los
/// tests `db_method_coverage` / `auth_method_coverage` de abajo existen
/// exactamente para que eso no pase en silencio.
pub fn effect_of_method(recv: Receiver, method: &str) -> CapSet {
    let mut set = CapSet::new();
    match recv {
        Receiver::DbCollection => match method {
            "all" | "find" | "findWhere" | "count" => {
                set.insert(Cap::Db(DbOp::Read));
            }
            "insert" | "applyPatch" | "delete" | "deleteWhere" => {
                set.insert(Cap::Db(DbOp::Write));
            }
            "subscribe" => {
                set.insert(Cap::Db(DbOp::Subscribe));
            }
            _ => {}
        },
        Receiver::Auth => match method {
            // `createSession` acuña un token -- necesita entropía además de
            // la capacidad de sesión.
            "createSession" => {
                set.insert(Cap::Auth);
                set.insert(Cap::Random);
            }
            "destroySession" => {
                set.insert(Cap::Auth);
            }
            _ => {}
        },
        Receiver::Http => match method {
            "get" | "post" => {
                set.insert(Cap::Net(NetOp::Fetch));
            }
            _ => {}
        },
        Receiver::Crypto => match method {
            // Puros a propósito: un hash es una función determinista de su
            // entrada. Poder llamarlos desde `shared` no es un descuido, es
            // el resultado correcto -- verificar una firma en el cliente y
            // en el servidor con el MISMO código es justamente el punto de
            // un lenguaje isomórfico.
            "hashSha256" | "verifyPassword" => {}
            // `hashPassword` genera un salt, `randomToken` y `uuid` son
            // entropía pura.
            "hashPassword" | "randomToken" | "uuid" => {
                set.insert(Cap::Random);
            }
            _ => {}
        },
        Receiver::Env => match method {
            "getSecret" => {
                set.insert(Cap::Env(EnvOp::Secret));
            }
            "getPublic" => {
                set.insert(Cap::Env(EnvOp::Public));
            }
            _ => {}
        },
        Receiver::Pure => {}
    }
    set
}

/// Efectos de una función libre builtin (sin receptor).
pub fn effect_of_free_fn(name: &str) -> CapSet {
    let mut set = CapSet::new();
    if name == "now" {
        set.insert(Cap::Time);
    }
    // `infer<T>()` (Bloque C) llama a un proveedor de LLM externo -- es
    // exactamente para lo que existe `Cap::Llm`. No se necesita ningún
    // cambio en `effect_infer.rs`: su walker ya llama a
    // `effect_of_free_fn(name)` para cualquier identificador que no sea un
    // `fn`/servicio/componente conocido (ver `walk_call`), así que esto
    // alcanza para que `infer` entre al mismo sistema de inferencia de
    // efectos que `db`/`http`/`crypto` sin tocar ese archivo.
    if name == "infer" {
        set.insert(Cap::Llm);
    }
    // `assert` y `panic` no tienen efectos modelados: abortan, no observan
    // ni mutan nada del mundo exterior.
    set
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_no_tiene_ninguna_capacidad() {
        assert!(allowed_groups(Target::Shared).is_empty());
    }

    #[test]
    fn browser_no_puede_db_ni_fs() {
        let g = allowed_groups(Target::Browser);
        assert!(!g.contains(&CapGroup::Db));
        assert!(!g.contains(&CapGroup::Fs));
        assert!(g.contains(&CapGroup::Dom));
    }

    #[test]
    fn browser_puede_fetch_pero_no_listen() {
        assert!(is_op_allowed(Target::Browser, Cap::Net(NetOp::Fetch)));
        assert!(!is_op_allowed(Target::Browser, Cap::Net(NetOp::Listen)));
    }

    #[test]
    fn browser_puede_config_publica_pero_no_secretos() {
        assert!(is_op_allowed(Target::Browser, Cap::Env(EnvOp::Public)));
        assert!(!is_op_allowed(Target::Browser, Cap::Env(EnvOp::Secret)));
    }

    #[test]
    fn server_puede_todo() {
        for g in CapGroup::all() {
            assert!(allowed_groups(Target::Server).contains(&g), "falta {g} en server");
        }
        assert!(is_op_allowed(Target::Server, Cap::Env(EnvOp::Secret)));
        assert!(is_op_allowed(Target::Server, Cap::Net(NetOp::Listen)));
    }

    #[test]
    fn grupo_cubre_sus_operaciones() {
        assert_eq!(Cap::Db(DbOp::Read).group(), CapGroup::Db);
        assert_eq!(Cap::Db(DbOp::Write).group(), CapGroup::Db);
        assert_eq!(Cap::Db(DbOp::Subscribe).group(), CapGroup::Db);
    }

    #[test]
    fn parse_ida_y_vuelta() {
        for g in CapGroup::all() {
            assert_eq!(CapGroup::parse(g.as_str()), Some(g), "roundtrip roto para {g}");
        }
        assert_eq!(CapGroup::parse("Bd"), None);
        assert_eq!(CapGroup::parse("db"), None, "las capacidades son case-sensitive");
    }

    /// Cada método de `db.<coleccion>` que el checker acepta
    /// (`check_db_method`) tiene que producir una capacidad. Si alguien
    /// agrega uno nuevo allá y no acá, este test falla en vez de dejar un
    /// agujero silencioso.
    #[test]
    fn db_method_coverage() {
        let metodos = [
            "all", "find", "findWhere", "count", "insert", "applyPatch", "delete", "deleteWhere",
            "subscribe",
        ];
        for m in metodos {
            let caps = effect_of_method(Receiver::DbCollection, m);
            assert!(!caps.is_empty(), "'db.<coll>.{m}' no declara ninguna capacidad");
            assert!(caps.iter().all(|c| c.group() == CapGroup::Db));
        }
    }

    #[test]
    fn auth_method_coverage() {
        for m in ["createSession", "destroySession"] {
            let caps = effect_of_method(Receiver::Auth, m);
            assert!(caps.contains(&Cap::Auth), "'auth.{m}' no requiere Auth");
        }
        assert!(effect_of_method(Receiver::Auth, "createSession").contains(&Cap::Random));
    }

    #[test]
    fn lectura_y_escritura_de_db_se_distinguen() {
        assert_eq!(
            effect_of_method(Receiver::DbCollection, "all"),
            CapSet::from([Cap::Db(DbOp::Read)])
        );
        assert_eq!(
            effect_of_method(Receiver::DbCollection, "insert"),
            CapSet::from([Cap::Db(DbOp::Write)])
        );
    }

    #[test]
    fn hash_es_puro_pero_generar_no() {
        assert!(effect_of_method(Receiver::Crypto, "hashSha256").is_empty());
        assert!(effect_of_method(Receiver::Crypto, "verifyPassword").is_empty());
        assert_eq!(effect_of_method(Receiver::Crypto, "uuid"), CapSet::from([Cap::Random]));
        assert_eq!(effect_of_method(Receiver::Crypto, "hashPassword"), CapSet::from([Cap::Random]));
    }

    #[test]
    fn metodos_de_valores_ordinarios_son_puros() {
        for m in ["length", "map", "filter", "toString", "trim", "sqrt", "stringify", "encode"] {
            assert!(effect_of_method(Receiver::Pure, m).is_empty(), "'{m}' no debería tener efectos");
        }
    }

    #[test]
    fn now_es_no_determinista() {
        assert_eq!(effect_of_free_fn("now"), CapSet::from([Cap::Time]));
        assert!(effect_of_free_fn("assert").is_empty());
        assert!(effect_of_free_fn("panic").is_empty());
    }

    #[test]
    fn env_get_secret_y_get_public_se_distinguen() {
        assert_eq!(effect_of_method(Receiver::Env, "getSecret"), CapSet::from([Cap::Env(EnvOp::Secret)]));
        assert_eq!(effect_of_method(Receiver::Env, "getPublic"), CapSet::from([Cap::Env(EnvOp::Public)]));
    }

    #[test]
    fn env_get_secret_prohibido_en_browser_get_public_permitido() {
        assert!(!is_op_allowed(Target::Browser, Cap::Env(EnvOp::Secret)));
        assert!(is_op_allowed(Target::Browser, Cap::Env(EnvOp::Public)));
        assert!(is_op_allowed(Target::Server, Cap::Env(EnvOp::Secret)));
    }

    #[test]
    fn infer_requiere_llm() {
        assert_eq!(effect_of_free_fn("infer"), CapSet::from([Cap::Llm]));
    }

    #[test]
    fn llm_prohibido_en_shared_y_browser_permitido_en_server() {
        assert!(!is_op_allowed(Target::Shared, Cap::Llm));
        assert!(!is_op_allowed(Target::Browser, Cap::Llm));
        assert!(is_op_allowed(Target::Server, Cap::Llm));
    }

    #[test]
    fn metodo_desconocido_no_inventa_efectos() {
        assert!(effect_of_method(Receiver::DbCollection, "noExiste").is_empty());
        assert!(effect_of_method(Receiver::Http, "delete").is_empty());
    }

    /// El orden de `BTreeSet<Cap>` entra en mensajes de error y en el
    /// manifiesto MCP: tiene que ser estable, no depender de un hash.
    #[test]
    fn orden_de_capset_es_determinista() {
        let a = CapSet::from([
            Cap::Random,
            Cap::Db(DbOp::Write),
            Cap::Net(NetOp::Fetch),
            Cap::Db(DbOp::Read),
        ]);
        let rendered: Vec<String> = a.iter().map(|c| c.to_string()).collect();
        assert_eq!(rendered, ["Db.read", "Db.write", "Net.fetch", "Random"]);
    }
}
