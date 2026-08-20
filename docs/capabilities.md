# Sistema de Capacidades y Efectos en Link.ai (`with`)

El **Sistema de Capacidades** de Link.ai es un sistema de efectos verificado en tiempo de compilación. Garantiza el aislamiento entre entornos de ejecución (navegador, servidor, código compartido) y publica la superficie de efectos real de cada herramienta de agente.

> **Estado:** implementado y verificado a partir de v0.3. El compilador infiere los efectos de cada unidad de código recorriendo el grafo de llamadas completo hasta punto fijo, y rechaza el programa si alguno excede lo que su entorno permite. No es una convención ni un lint: `linkc check` falla.

---

## 1. Qué problema resuelve

En una app full-stack en TypeScript es habitual que código de servidor —una consulta SQL, la lectura de un secreto— acabe filtrándose al bundle del cliente a través de un módulo "compartido" que alguien importó desde ambos lados. Nada en el lenguaje lo impide; se descubre en producción.

Link.ai lo resuelve en la raíz:

1. Cada operación con efectos (`db.users.insert`, `http.get`, `auth.createSession`, `now()`) tiene una capacidad asociada.
2. El compilador propaga esas capacidades por el grafo de llamadas: si un `rpc` llama a un `fn` que toca la base, el `rpc` requiere `Db`.
3. Cada entorno tiene una lista de capacidades posibles. Requerir algo fuera de esa lista es un error de compilación, sin importar a cuántos saltos de distancia esté la operación.

---

## 2. Capacidades

Las capacidades se declaran por **grupo** (`with Db`) y se requieren por **operación** (`Db.write`). Declarar el grupo concede todas sus operaciones.

| Grupo | Operaciones | Producida por |
| :--- | :--- | :--- |
| `Db` | `read`, `write`, `subscribe` | `db.<col>.all/find/findWhere/count`, `insert/applyPatch/delete/deleteWhere`, `subscribe` |
| `Net` | `fetch`, `listen` | `http.get`, `http.post` |
| `Env` | `getPublic`, `getSecret` | `env.getPublic(name)`, `env.getSecret(name)` -- `String?`, lee `std::env::var` en el proceso del servidor |
| `Fs` | `read`, `write` | *(reservado)* |
| `Auth` | — | `auth.createSession`, `auth.destroySession` |
| `Dom` | — | tener `state` o `onMount` en un `component` |
| `Time` | — | `now()` |
| `Random` | — | `crypto.uuid`, `crypto.randomToken`, `crypto.hashPassword` |
| `Llm` | — | `infer<T>()` -- ver SPEC.md §6.1 (implementado de punta a punta, incluida la ejecución real contra Anthropic) |

`crypto.hashSha256` y `crypto.verifyPassword` son **puras**: un hash es una función determinista de su entrada, así que pueden correr en código compartido y verificarse con el mismo código en cliente y servidor.

---

## 3. Entornos

| Entorno | Quién | Puede declarar | Implícitas |
| :--- | :--- | :--- | :--- |
| `server` | `service`, `agent`, `test` | todas | `Time`, `Random` |
| `browser` | `component` | `Dom`, `Net.fetch`, `Env.getPublic`, `Time`, `Random` | `Net.fetch` |
| `shared` | `fn` | ninguna | ninguna |

**Capacidad implícita** no significa capacidad debilitada: sigue inferida, sigue documentada, sigue prohibida donde el entorno no la tiene. Solo no hace falta escribirla. El criterio para hacerla implícita es que declararla no proteja de nada, porque el entorno la tiene igual — el proceso del servidor puede leer el reloj con o sin `with Time`, y un componente que no pudiera llamar a su propio backend no serviría para nada.

Nótese que `browser` puede declarar `Net` pero nunca ejecuta `Net.listen`, y puede declarar `Env` pero nunca `Env.getSecret`. Por eso los grupos y las operaciones están separados.

---

## 4. Qué se verifica en cada bloque

| Bloque | ¿Declara? | ¿Se le impone el entorno? |
| :--- | :--- | :--- |
| `service` / `rpc` | **sí**, obligatorio | sí |
| `component` | **sí**, obligatorio | sí |
| `agent` | no (la gramática no tiene `with` para `agent`) | sí |
| `fn` | no | **no** |
| `test` | no | no |

### Por qué un `fn` no declara

Un `fn` es **polimórfico en entorno**: el mismo `fn validate` es válido dentro de un `rpc` e inválido dentro de un `component`, y eso no depende de él sino de quién lo llama. Sus efectos se infieren y se propagan, y el error —si lo hay— aparece en el sitio de uso, que es donde el programador puede hacer algo al respecto. Obligarlo a declarar convertiría cualquier cambio interno en una cascada de `with` por todo el árbol de llamadas.

### Por qué un `agent` no declara

No tiene dónde: `AgentDecl` no tiene cláusula `with` (GRAMMAR.md §2.4). Sus capacidades son 100% inferidas — y eso no es una carencia, es la funcionalidad. Es lo que permite que el manifiesto MCP publique los efectos reales de cada herramienta sin que nadie los anote a mano, para que el host del agente pueda aplicar un sandbox de verdad.

---

## 5. La frontera RPC

Esta es la pieza que hace que el aislamiento sea utilizable en lugar de ruidoso.

Cuando un `component` llama a `Servicio.rpc(...)`, esa llamada **no se ejecuta en el navegador**: el codegen la compila a `await fetch(...)` contra el servidor (ver el `client.ts` generado). Los efectos del servidor no cruzan la frontera. Lo único que el componente hace de verdad es una petición de red.

```link
service CrmService with Db {
    rpc listLeads() -> Lead[] { db.leads.all() }   // requiere Db.read
}

component Dashboard with Dom {
    state leads: Lead[] = []
    onMount { leads = CrmService.listLeads(); }     // requiere Net.fetch, NO Db.read
    view { <div>{leads.length()}</div> }
}
```

De ahí sale una propiedad fuerte: **un `component` nunca puede terminar requiriendo una capacidad de servidor a través de un `rpc`**, porque la frontera las convierte todas en `Net.fetch`.

Un `fn`, en cambio, **no es una frontera**: se compila dentro del bundle del navegador. Por eso sí filtra:

```link
fn contarUsuarios() -> Int { db.users.all().length() }   // requiere Db.read

component Panel with Dom {
    state total: Int = 0
    onMount { total = contarUsuarios(); }                 // ERROR
    view { <div>{total}</div> }
}
```

```
error: 'component Panel' usa la capacidad 'Db.read', que no existe en el entorno 'browser'
  llega por: component Panel -> fn contarUsuarios
  ayuda: mové esa lógica a un 'rpc' y llamalo desde acá -- una llamada RPC cruza
         al servidor, un 'fn' se compila adentro del bundle
  --> app.link:15:17
   |
15 |         total = contarUsuarios();
   |                 ^^^^^^^^^^^^^^^^
```

El caret apunta al **sitio de la llamada**, no a la definición del `fn`, y la cadena `llega por:` reconstruye el camino completo aunque haya diez saltos de por medio.

---

## 6. Declarar de menos y de más

Declarar de menos es un error:

```
error: 'Users.list' usa la capacidad 'Db.read' pero no la declara con 'with Db'
  --> users.link:74:5
   |
74 |     db.users.all().take(limit)
   |     ^^^^^^^^^^^^^^
```

Declarar una capacidad que el entorno no puede conceder también:

```link
component X with Db { ... }   // error: el entorno 'browser' no puede tener esa capacidad
```

Y un nombre que no existe se detecta en vez de ignorarse en silencio:

```
error: 'S.list' declara 'with Bd', que no es una capacidad conocida ni una
       'capability' declarada en el programa
       (builtins: Db, Net, Env, Fs, Dom, Auth, Llm, Time, Random)
```

Declarar de más (`with Db, Net` usando solo `Db`) **no** es un error — es seguro, solo ruidoso. Queda disponible para un lint y para que la documentación generada no exagere lo que una herramienta toca.

---

## 7. Capacidades personalizadas

Se pueden definir dominios propios con `capability`. Hoy no tienen semántica de efectos asociada: el compilador verifica que el nombre exista, nada más.

```link
capability Analytics {
    trackEvent,
    identifyUser,
}

service AnalyticsService with Db, Analytics {
    rpc logVisit(page: String) -> Void { }
}
```

---

## 8. Determinismo

`Time` y `Random` existen como capacidades porque el SPEC §2 promete que el entorno `shared` contiene funciones deterministas y puras. Sin modelar el no-determinismo como efecto esa promesa no se puede imponer: `now()` y `crypto.uuid()` la romperían en silencio.

Como `shared` no concede ninguna implícita, un `fn` que llame a `now()` queda marcado, y cualquier intento de tratarlo como código compartido puro se detecta. Es también la base sobre la que se podrá re-ejecutar de forma reproducible una traza de agente.
