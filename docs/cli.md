# Manual del CLI de Link.ai (`linkc`)

El binario `linkc` es la herramienta de línea de comandos integral para desarrollar, verificar, compilar, probar y desplegar aplicaciones Link.ai.

---

## Índice de Comandos

```
linkc new <nombre>                 Inicializa un nuevo proyecto
linkc check <archivo.link>         Verifica sintaxis y tipos sin compilar
linkc build <archivo.link> <dir>   Compila todos los artefactos (TS, TSX, Zod, OpenAPI, MCP)
linkc serve <archivo.link> <port>  Inicia el servidor HTTP backend con base de datos embebida
linkc test <archivo.link>          Ejecuta la suite de pruebas integradas
linkc mcp                          Inicia el servidor Model Context Protocol vía stdio
linkc lsp                          Inicia el servidor Language Server Protocol
linkc fmt <archivo.link> [--check] Formatea el código fuente
linkc lint <archivo.link> [--fix]  Analiza calidad de código y variables sin uso
linkc doc <archivo.link> [dir]     Genera documentación interactiva HTML
linkc docker <archivo.link> [dir]  Genera Dockerfile y docker-compose para producción
```

---

## 1. `linkc new <nombre>`
Crea una estructura de proyecto completa lista para usar con plantillas de backend, frontend y configuración inicial.

```bash
linkc new mi-aplicacion
```

---

## 2. `linkc build <archivo.link> <directorio_salida>`
Compila el archivo fuente y genera en el directorio de salida:
- `contract.d.ts`: Definiciones de tipos TypeScript.
- `client.ts`: Cliente RPC tipado con soporte SSE streaming.
- `components.tsx`: Componentes React TSX compilados con hooks.
- `validators.ts`: Validadores de tipos y runtime.
- `hooks.ts`: React hooks de conveniencia para invocar RPCs.
- `schemas.ts`: Esquemas de validación Zod.
- `openapi.json`: Especificación OpenAPI 3.1 para la API REST.
- `mcp.json`: Manifiesto de herramientas de Agentes de IA.

```bash
linkc build examples/todo_app.link dist/
```

---

## 3. `linkc serve <archivo.link> [puerto]`
Inicia un servidor HTTP backend autónomo en el puerto indicado (por defecto 3000) con base de datos SQLite embebida y soporte para SSE (Server-Sent Events).

```bash
linkc serve examples/todo_app.link 8080
```

---

## 4. `linkc mcp`
Inicia el servidor Model Context Protocol (MCP) que permite a herramientas como Cursor, Claude Desktop o Antigravity comunicarse directamente con el compilador.

```bash
linkc mcp
```

---

## 5. `linkc test <archivo.link>`
Ejecuta todos los bloques `test "nombre" { ... }` declarados en el archivo fuente con aserciones y reporte de resultados.

```bash
linkc test examples/users.link
```

---

## 6. `linkc fmt <archivo.link> [--check]`
Aplica el formateador canónico al código fuente. Con `--check` valida si el archivo cumple las reglas de estilo sin modificarlo (ideal para CI/CD).

```bash
linkc fmt examples/todo_app.link
linkc fmt examples/todo_app.link --check
```

---

## 7. `linkc lint <archivo.link> [--fix]`
Detecta variables no utilizadas, bloques de prueba vacíos y malas prácticas. Con `--fix` aplica correcciones automáticas.

```bash
linkc lint examples/todo_app.link --fix
```

---

## 8. `linkc docker <archivo.link> [dir]`
Genera un `Dockerfile` multi-stage optimizado y un archivo `docker-compose.yml` con soporte para PostgreSQL listo para despliegue.

```bash
linkc docker examples/todo_app.link deploy/
```
