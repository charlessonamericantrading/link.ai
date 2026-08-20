# Especificación Formal: Link (AgentLang) v0.2
## Lenguaje Full-Stack Isomórfico para la Era de los Agentes de IA

> **Visión:** Un único lenguaje, un único sistema de tipos, cero desincronización y máxima legibilidad para modelos de IA y desarrolladores humanos.

---

## 1. Modelo de Ejecución y Separación de Entornos

Link es un lenguaje **isomórfico** donde los tipos y la lógica de dominio se comparten al 100% entre cliente y servidor, pero el acceso a efectos colaterales e I/O está estrictamente gobernado por un **Sistema de Capacidades (Capabilities)** en tiempo de compilación.

```
                  ┌───────────────────────────────┐
                  │      Código Fuente (.link)    │
                  └───────────────┬───────────────┘
                                  │
                                  ▼
                  ┌───────────────────────────────┐
                  │        Compilador linkc       │
                  │  (Type & Capability Checker)  │
                  └───────────────┬───────────────┘
                                  │
          ┌───────────────────────┼───────────────────────┐
          ▼                       ▼                       ▼
   Target Shared           Target Browser          Target Server
  (Lógica de Dominio)    (UI, Estado, DOM)    (RPCs, DB, Auth, Secrets)
          │                       │                       │
          ▼                       ▼                       ▼
    Tipos Comunes         React / Solid TSX         Bun / Rust Axum
```

---

## 2. Sistema de Capacidades (Capability-Based Effects)

Para evitar la fuga de secretos o llamadas no autorizadas al sistema de archivos/base de datos desde el navegador, Link formaliza los efectos mediante **Capacidades**:

### Capacidades del Sistema:
* `capability Db { query, insert, update, delete, transaction }`
* `capability Env { getSecret, getPublic }`
* `capability Fs { read, write }`
* `capability Net { listen, fetch }`
* `capability Dom { render, events, storage }`

### Reglas del Compilador:
1. **Entorno `browser`:** Solo dispone de capacidades `{ Dom, Net.fetch, Env.getPublic }`.
2. **Entorno `server`:** Dispone de `{ Db, Env.getSecret, Env.getPublic, Fs, Net.listen, Net.fetch }`.
3. **Entorno `shared`:** Cero capacidades de I/O (funciones deterministas y puras).

Cualquier intento de invocar funciones o servicios con capacidades restringidas en un componente UI provoca un **error estático de compilación** antes de generar código.

---

## 3. Sistema de Tipos

### 3.1 Tipos Primitivos
* `Int`: Entero de 64 bits con signo (mapeado a `number` o `bigint` en TS).
* `Float`: Flotante IEEE 754 de 64 bits.
* `Bool`: `true` | `false`.
* `String`: Cadena UTF-8 inmutable.
* `Timestamp`: Fecha/hora UTC con precisión de milisegundos (ISO-8601).
* `Uuid`: Identificador único universal v4/v7.
* `Void`: Ausencia de valor de retorno.

### 3.2 Nullability y Presencia de Campos
| Sintaxis | Significado | Mapeo TypeScript | JSON en el Cable |
|---|---|---|---|
| `field: T` | Obligatorio y presente | `field: T` | `"field": <valor>` |
| `field: T?` | Presente, pero puede ser `null` | `field: T \| null` | `"field": null` |
| `field?: T` | Opcional (puede omitirse) | `field?: T` | Clave omitida |
| `field?: T?`| Opcional o nulable | `field?: T \| null` | Omitida o `null` |

### 3.3 Tipos Algebraicos (ADTs) y Structs
```link
type User = {
    id: Uuid,
    name: String,
    email: String,
    role: Role,
    avatarUrl?: String?,
    createdAt: Timestamp,
}

enum Role {
    Admin,
    Member,
    Guest,
}

enum Result<T, E> {
    Ok { value: T },
    Err { error: E },
}

enum Option<T> {
    Some { value: T },
    None,
}
```

---

## 4. Backend: Base de Datos y Servicios RPC

### 4.1 Base de Datos Tipada (`db`)
```link
db {
    users: User[],
    posts: Post[],
}
```

### 4.2 Servicios RPC (`service`)
```link
service UserService with Db, Env {
    @auth(Role.Admin, Role.Member)
    rpc create(name: String, email: String) -> Result<User, String> {
        if !email.contains("@") {
            return Result.Err { error: "Email inválido" };
        }
        let user = db.users.insert(User {
            id: Uuid.generate(),
            name: name,
            email: email,
            role: Role.Member,
            createdAt: now(),
        });
        Result.Ok { value: user }
    }

    rpc list() -> User[] {
        db.users.all()
    }

    stream watchUsers() -> User {
        while true {
            db.users.subscribe()
        }
    }
}
```

---

## 5. Frontend: Componentes UI Reactivos (`component`)

Link permite definir componentes de interfaz de usuario de forma declarativa y reactiva:

```link
component UserCard(user: User, onSelect: fn(Uuid) -> Void) {
    view {
        <div class="user-card" onClick={() => onSelect(user.id)}>
            <h3>{user.name}</h3>
            <p>{user.email}</p>
            <span class={"badge " + user.role}>{user.role}</span>
        </div>
    }
}

component UserDashboard with Dom {
    state users: User[] = []
    state loading: Bool = true
    state errorMsg?: String?

    onMount {
        let res = await UserService.list();
        users = res;
        loading = false;
    }

    view {
        <div class="dashboard">
            <h1>{"Gestión de Usuarios"}</h1>
            if loading {
                <p>{"Cargando usuarios..."}</p>
            } else {
                <div class="grid">
                    for user in users {
                        <UserCard user={user} onSelect={(id) => log(id)} />
                    }
                </div>
            }
        </div>
    }
}
```

---

## 6. Primitivas Nativas para Agentes de IA (`agent` & MCP)

Link introduce bloques de primera clase para declarar herramientas y capacidades de agentes inteligentes:

```link
agent SearchUsersTool {
    description: "Busca usuarios por nombre o correo electrónico en la base de datos"
    input: {
        query: String,
        limit?: Int,
    }
    output: User[]

    execute {
        let max = limit ?? 10;
        db.users.filter(u => u.name.contains(query) || u.email.contains(query)).take(max)
    }
}
```

El compilador `linkc` compila automáticamente estos bloques en:
1. Herramientas nativas de **Model Context Protocol (MCP)** expuestas vía stdio o SSE (`linkc mcp`).
2. Definiciones JSON-Schema compatibles con OpenAI Tools y Anthropic Tool Calling.

### 6.1 Inferencia Tipada (`infer<T>()`)

> **Estado:** implementado de punta a punta -- chequeo de tipos,
> verificación de capacidades, exhaustividad de `match` sobre `LlmError`, y
> ejecución real contra la Messages API de Anthropic (`linkc test`/`linkc
> serve`), con reintento automático (una vez) cuando la salida del modelo no
> matchea el schema de `T`, usando el error de validación real como
> feedback. La API key nunca vive en el `.link` fuente ni en el compilador
> -- se lee de `ANTHROPIC_API_KEY` en el entorno del proceso que corre
> `linkc serve`/`linkc test`, exactamente como cualquier programa en
> cualquier lenguaje lee sus secretos en tiempo de ejecución. Sin esa
> variable configurada, `infer(...)` no falla el proceso: devuelve
> `Result.Err { error: LlmError.ProviderError { ... } }`, un valor que el
> `.link` que lo llamó puede `match`ear.

`infer<T>()` es una llamada de biblioteca especial (no una palabra clave
nueva) que fuerza al modelo a devolver una instancia estructurada de `T`.
Solo es válida en una posición donde el tipo esperado ya se conoce como
`Result<T, LlmError>` -- el mismo mecanismo de chequeo bidireccional
(`⇐`) que ya usa la construcción de `Result.Ok{}`/`Result.Err{}` (§3.5):

```link
type Triage = {
    priority: String,
    summary: String,
}

service Support with Llm {
    rpc triage(ticket: String) -> Result<Triage, LlmError> {
        infer(ticket)
    }
}
```

Reglas:
- `T` debe resolver a un `struct` -- es lo que se convierte en el JSON
  Schema que fuerza la salida estructurada del modelo.
- El tipo de error siempre es `LlmError`, un enum **builtin** (como
  `Result`/`Patch`/`Map`) con dos variantes: `InvalidOutput { details:
  String }` (el modelo no devolvió algo que matchee `T`) y
  `ProviderError { message: String }` (fallo de red/API). Un programa
  puede declarar su propio `enum LlmError { ... }`, que tiene precedencia
  sobre el builtin.
- Requiere la capacidad `Llm` (`with Llm`, ver `docs/capabilities.md`).
  `Llm` está **ausente** del entorno `browser` a propósito: un `component`
  nunca puede llamar `infer<T>()` directo, siempre a través de un `rpc` --
  es lo que hace que un presupuesto de tokens y una traza de evaluación
  sean imponibles desde un único punto, en vez de desde cualquier parte
  del cliente.
- Sin un tipo esperado conocido (ej. `let x = infer(prompt);` sin
  anotación), es un error de compilación explícito, no una inferencia
  silenciosa de `Dynamic`.

#### Configuración (variables de entorno del servidor)

| Variable | Requerida | Default |
| :--- | :--- | :--- |
| `ANTHROPIC_API_KEY` | Sí -- sin ella, cada `infer(...)` devuelve `Result.Err { LlmError.ProviderError }` | — |
| `LINK_LLM_BASE_URL` | No | `https://api.anthropic.com` |
| `LINK_LLM_MODEL` | No | `claude-sonnet-5` |

`LINK_LLM_BASE_URL` existe para poder apuntar a un proxy propio o a un
servidor de pruebas -- es lo que la propia suite de tests del compilador usa
para verificar el circuito completo (schema, request, reintento, parseo)
contra un servidor local, sin tocar la red real ni gastar una sola llamada
de verdad.

### 6.2 Concurrencia Estructurada Acotada (`parallel { ... }`)

> **Estado:** implementado y verificado -- cada binding corre en un hilo de
> sistema operativo real, verificado con temporización real (dos llamadas
> de ~1s cada una completan el bloque en ~1s, no ~2s). **v0 acota
> `parallel` a `http.get`/`http.post`** -- ni `infer(...)`, ni `db`, ni
> ninguna otra expresión.

```link
service S with Net {
    rpc fetchTwo(u1: String, u2: String) -> String {
        parallel {
            a = http.get(u1);
            b = http.get(u2);
        }
        a + b
    }
}
```

Cada binding de un `parallel` queda disponible después del bloque como si
fuera un `let` inmutable, con el tipo que `http.get`/`http.post` ya
sintetizan (`String`). El primer error de red se reporta en **orden de
declaración** de los bindings, nunca en orden de qué llamada terminó
primero -- con timing de red real ese orden cambia de corrida en corrida, y
el resultado de un programa no debería.

**Por qué está acotado a `http.get`/`http.post` en v0:** el intérprete de
Link.ai usa `Rc<RefCell<_>>` para el entorno de variables (`Env`) y para
varios campos internos de `Checker` -- ninguno de los dos es `Send`, así
que no pueden cruzar a un hilo nuevo sin una reescritura mucho más grande
del intérprete (`Rc`→`Arc`, `RefCell`→`Mutex`, evaluada y descartada para
v0). Restringir cada binding a ser SINTÁCTICAMENTE una llamada hoja a
`http.get`/`http.post` -- nunca una variable que resuelva a lo mismo, nunca
`infer(...)`, nunca `db` -- es lo que hace posible lanzar hilos de SO
reales de todos modos: los argumentos (siempre `String`) se evalúan en el
hilo principal ANTES de lanzar nada, y lo único que cruza a cada hilo hijo
es ese `String` ya evaluado, dueño de sus propios datos. `infer(...)`
queda fuera de v0 por la misma razón: validar la respuesta del modelo
necesita `&Checker` completo, no solo un `String`.

---

## 7. Pipeline del Compilador y Targets de Emisión

1. **`linkc build`**:
   * Genera `gen/contracts.d.ts` (Contratos TypeScript).
   * Genera `gen/client.ts` (Cliente RPC tipado con manejo de errores).
   * Genera `gen/components/` (Componentes TSX para React / Solid).
   * Genera `gen/server.ts` (Servidor HTTP con enrutador Hono/Fastify y adaptadores DB).
   * Genera `gen/openapi.json` (Especificación OpenAPI 3.1).
   * Genera `gen/mcp.json` (Catálogo de herramientas MCP).
2. **`linkc check`**:
   * Type-checking bidireccional + verificación exhaustiva de capacidades en < 50ms.
3. **`linkc dev`**:
   * Servidor de desarrollo con Hot Module Replacement (HMR) full-stack.
