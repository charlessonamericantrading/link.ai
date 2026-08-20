# 🌐 Link.ai (`.link`)
### Lenguaje de Programación Isomórfico Full-Stack y AI-Native

> **Un solo lenguaje. Un solo sistema de tipos. Cero desincronización. Diseñado para Agentes de IA y Desarrolladores.**

[![Licencia: MIT](https://img.shields.io/badge/Licencia-MIT-blue.svg)](LICENSE)
[![Pruebas: 569 Exitosas](https://img.shields.io/badge/Pruebas-569%20Pasadas-brightgreen.svg)](compiler)
[![Compilador: Rust 2021](https://img.shields.io/badge/Compilador-Rust-orange.svg)](compiler)
[![Protocolo MCP: v1.0](https://img.shields.io/badge/MCP-Servidor%20Nativo-purple.svg)](SPEC.md)

---

## 🚀 Visión General

**Link.ai** es un lenguaje de programación moderno, tipado estáticamente e isomórfico, diseñado para que desarrolladores y modelos de IA (Cursor, Claude, Grok, Antigravity, OpenAI) construyan aplicaciones web completas sin fricción, sin desincronización de esquemas ni código puente entre frontend y backend.

---

## ✨ Características Principales

1. **Seguridad de Tipos Isomórfica de Extremo a Extremo**:
   - Mismo sistema de tipos en frontend, backend y agentes de IA.
   - Inferencia bidireccional de tipos y subtipado estructural de registros.
   - Tipos primitivos: `Int`, `Int64`, `Float`, `String`, `Bool`, `Timestamp`, `Uuid`, `Void` y `Result<T, E>`.

2. **Sistema de Capacidades y Aislamiento de Efectos (`with`)**:
   - Declaración explícita de efectos: `service TaskService with Db`, `component TaskApp with Dom`.
   - **Aislamiento Estricto**: las capacidades se infieren recorriendo el grafo de llamadas completo hasta punto fijo — un `component` no puede alcanzar `Db`/`Fs` ni siquiera a través de un `fn` compartido tres llamadas más abajo — y el compilador rechaza el programa mostrando la cadena exacta de llamadas que introdujo la fuga. Ver [`docs/capabilities.md`](docs/capabilities.md).

3. **Bloques Nativos de Agentes de IA (`agent`) y Servidor MCP**:
   - Definición de herramientas para LLMs con parámetros JSON Schema y lógica de ejecución.
   - Servidor nativo `linkc mcp` vía stdio para integración directa con Cursor, Claude Desktop y herramientas de IA.

4. **Motor de Compilación Multi-Target (`linkc`)**:
   - **Frontend**: Compila declaraciones `component` a React/Solid TSX con `useState` y `useEffect`.
   - **Backend**: Genera clientes RPC tipados y servidores HTTP con SSE streaming en SQLite/Postgres.
   - **Esquemas**: Genera esquemas Zod (`schemas.ts`) y especificaciones OpenAPI 3.1 (`openapi.json`).
   - **WebAssembly**: Emisión nativa de bytecode WebAssembly (`.wasm`).

---

## 🛠️ Comandos CLI (`linkc`)

| Comando | Descripción |
| :--- | :--- |
| `linkc new <nombre>` | Crea un nuevo proyecto Link.ai. |
| `linkc build <app.link> <outdir>` | Genera contratos TS, cliente RPC, componentes React TSX, esquemas Zod, OpenAPI y manifiesto MCP. |
| `linkc serve <app.link> <puerto>` | Inicia el servidor backend HTTP con SQLite embebido y SSE streaming. |
| `linkc test <app.link>` | Ejecuta la suite de pruebas unitarias y de integración. |
| `linkc mcp` | Inicia el servidor Model Context Protocol (MCP) para agentes de IA. |
| `linkc lsp` | Inicia el servidor Language Server Protocol (hover, autocompletado, diagnósticos). |
| `linkc fmt <app.link> [--check]` | Formatea el código fuente canónicamente. |
| `linkc lint <app.link> [--fix]` | Analiza calidad de código y detecta variables no utilizadas. |
| `linkc doc <app.link> [outdir]` | Genera documentación HTML interactiva. |
| `linkc docker <app.link> [outdir]`| Genera Dockerfile y docker-compose listos para producción. |
