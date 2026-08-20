# 🌐 Link.ai (`.link`)
### Full-Stack Isomorphic & AI-Native Programming Language

> **One single language. One type system. Zero sync mismatch. Engineered for AI Agents and Humans.**

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Tests: 569 Passing](https://img.shields.io/badge/Tests-569%20Passing-brightgreen.svg)](compiler)
[![Language: Rust 2021](https://img.shields.io/badge/Compiler-Rust-orange.svg)](compiler)
[![MCP Protocol: v1.0](https://img.shields.io/badge/MCP-Native%20Stdio%20Server-purple.svg)](SPEC.md)

---

## 🚀 Overview

**Link.ai** is a modern, statically typed isomorphic programming language designed from day one so that human developers and AI Agents (Cursor, Claude, Grok, Antigravity, OpenAI) can write, refactor, and reason about full-stack web applications without API drift, schema desynchronization, or multi-language glue code.

```
┌─────────────────────────────────────────────────────────────┐
│                      app.link Source                        │
├──────────────┬──────────────┬───────────────┬───────────────┤
│ Data Models  │   Backend    │   AI Native   │   Frontend    │
│  & Types     │  Services    │  Agent Blocks │ UI Components │
│ `type`/`enum`│ `service+Db` │    `agent`    │ `component`   │
└──────┬───────┴──────┬───────┴───────┬───────┴───────┬───────┘
       │              │               │               │
       ▼              ▼               ▼               ▼
┌──────────────┐┌───────────┐┌────────────────┐┌──────────────┐
│ TypeScript   ││ Type-Safe ││ Model Context  ││ React / Solid│
│ Contracts    ││ SQLite/PG ││ Protocol (MCP) ││  TSX Engine  │
│ & Zod Schema ││ RPC Engine││ Tool Manifest  ││ & Hooks      │
└──────────────┘└───────────┘└────────────────┘└──────────────┘
```

---

## ✨ Key Features

1. **End-to-End Isomorphic Type Safety**:
   - Single source of truth for frontend, backend, and AI agents.
   - Bidirectional type inference with structural width and depth subtyping.
   - Built-in primitives: `Int`, `Int64`, `Float`, `String`, `Bool`, `Timestamp`, `Uuid`, `Void`, and `Result<T, E>`.

2. **System of Capabilities & Effect Isolation (`with`)**:
   - Explicit declaration of system access: `service TaskService with Db`, `component TaskApp with Dom`.
   - **Static Isolation**: capabilities are inferred by walking the whole call graph to a fixed point — a `component` cannot reach `Db`/`Fs` even through a shared `fn` three calls deep — and the compiler rejects the program with the exact call chain that introduced the leak. See [`docs/capabilities.md`](docs/capabilities.md).

3. **Native AI Agent Blocks (`agent`) & MCP Server**:
   - Built-in `agent` construct describing LLM tools with JSON Schema parameters and execution logic.
   - Every generated MCP tool manifest declares its real, inferred effect surface (`x-link-effects`: reads/writes the database, hits the network) — no other MCP server in the ecosystem publishes this today.
   - Built-in `linkc mcp` stdio JSON-RPC server ready to plug directly into Cursor, Claude Desktop, and AI workflows.

4. **Multi-Target Compiler Engine (`linkc`)**:
   - **Frontend**: Compiles `component` declarations into idiomatic React/Solid TSX with `useState` and `useEffect`.
   - **Backend**: Generates type-safe RPC clients and HTTP SSE streaming servers with SQLite/Postgres.
   - **Schemas**: Automatically generates Zod schemas (`schemas.ts`) and OpenAPI 3.1 specifications (`openapi.json`).
   - **WebAssembly**: Native WebAssembly bytecode emission (`.wasm`) for high-performance computation.

---

## 📝 Syntax at a Glance

```link
// 1. Data Models
type Task = {
    id: Int,
    title: String,
    completed: Bool,
    createdAt: Timestamp,
}

db {
    tasks: Task[],
}

// 2. Backend RPC Service
service TaskService with Db {
    rpc list() -> Task[] {
        db.tasks.all()
    }

    rpc create(title: String) -> Task {
        db.tasks.insert(Task {
            id: 0,
            title: title,
            completed: false,
            createdAt: now(),
        })
    }

    rpc toggle(id: Int, completed: Bool) -> Task {
        db.tasks.applyPatch(id, Task { id: id, title: "", completed: completed, createdAt: now() })
    }
}

// 3. AI Agent Tool (MCP Compatible)
agent TaskAssistant {
    description: "Analyzes pending tasks and recommends priority order"
    input: { filterDone?: Bool }
    output: String
    execute {
        let allTasks = db.tasks.all();
        "Analyzed " + allTasks.length().toString() + " tasks."
    }
}

// 4. Frontend UI Component (React TSX Target)
component TaskItem(task: Task, onToggle: (Int, Bool) -> Void) {
    view {
        <div class="flex items-center justify-between p-3 bg-white rounded-lg shadow-sm mb-2">
            <span class={if task.completed { "line-through text-gray-400" } else { "text-gray-800" }}>
                {task.title}
            </span>
            <input
                type="checkbox"
                checked={task.completed}
                onChange={|_: Bool| { onToggle(task.id, !task.completed); }}
            />
        </div>
    }
}
```

---

## 🛠️ CLI Commands (`linkc`)

| Command | Description |
| :--- | :--- |
| `linkc new <name>` | Scaffolds a new Link.ai full-stack project. |
| `linkc build <file.link> <outdir>` | Builds TypeScript contracts, RPC client, React TSX components, Zod schemas, OpenAPI, and MCP tools. |
| `linkc serve <file.link> <port>` | Starts backend HTTP server with embedded SQLite and SSE streaming. |
| `linkc test <file.link>` | Executes integrated behavior and unit tests. |
| `linkc mcp` | Runs the Model Context Protocol (MCP) server for Cursor, Claude, and AI IDEs. |
| `linkc lsp` | Language Server Protocol (hover, completion, goto-def, diagnostics). |
| `linkc fmt <file.link> [--check]` | Formats source code to canonical style. |
| `linkc lint <file.link> [--fix]` | Analyzes code quality and dead code. |
| `linkc doc <file.link> [outdir]` | Generates interactive HTML documentation. |
| `linkc docker <file.link> [outdir]`| Generates production Dockerfile and compose file. |

---

## 🤖 AI Integration & MCP Setup

Link.ai can be added as a custom MCP Server in Cursor, Claude Desktop, or Antigravity:

```json
{
  "mcpServers": {
    "linkc": {
      "command": "linkc",
      "args": ["mcp"]
    }
  }
}
```

When connected, AI agents can dynamically call:
- `link_check`: Verifies types, syntax, and capability isolation in-memory.
- `link_build`: Compiles full-stack contracts, React TSX, and MCP tools.

---

## 📂 Project Structure

```
link.ai/
├── compiler/             # Rust Compiler (`linkc`)
│   ├── src/
│   │   ├── ast.rs        # AST definitions (Full-Stack + Agent + Capability)
│   │   ├── lexer.rs      # Lexer with JSX and null-coalesce support
│   │   ├── parser.rs     # Recursive descent parser
│   │   ├── checker.rs    # Bidirectional type checker & capability verifier
│   │   ├── codegen/
│   │   │   ├── ts_emit.rs        # TypeScript contracts & RPC client
│   │   │   ├── ui_emit.rs        # React TSX components & hooks
│   │   │   ├── mcp_emit.rs       # MCP tool manifest & JSON Schema
│   │   │   ├── zod_emit.rs       # Zod validation schemas
│   │   │   ├── openapi_emit.rs   # OpenAPI 3.1 generator
│   │   │   └── wasm_emit.rs      # Native WASM emitter
│   │   ├── mcp.rs        # Native MCP stdio server
│   │   ├── lsp.rs        # Language Server Protocol engine
│   │   └── runtime/      # Embedded SQLite & RPC runtime engine
├── examples/             # Production examples
│   ├── todo_app.link     # Complete Full-Stack Todo application
│   ├── agent_store.link  # E-commerce store with AI purchasing agent
│   └── users.link        # Flagship user directory & auth demo
├── SPEC.md               # Formal Language Specification v0.2
├── llms.txt              # Concise LLM context guide
└── .cursorrules          # Cursor AI agent instructions
```

---

## 📄 License

Link.ai is open-source software licensed under the [MIT License](LICENSE).
