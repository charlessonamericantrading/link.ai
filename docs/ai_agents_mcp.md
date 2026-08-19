# Agentes de IA Nativos y Protocolo MCP en Link.ai

Link.ai es el primer lenguaje full-stack que incluye primitivas sintácticas de primera clase para construir y exponer herramientas a modelos de lenguaje (LLMs) mediante el estándar **Model Context Protocol (MCP)**.

---

## 1. Bloques de Agente (`agent`)

Un bloque `agent` define una herramienta directamente invocable por modelos de IA (Cursor, Claude Desktop, Antigravity, Grok, ChatGPT):

```link
agent RecommendProducts {
    description: "Analiza el inventario y sugiere productos según categoría y presupuesto máximo"
    input: {
        category: String,
        maxPrice?: Float,
        limit?: Int,
    }
    output: String
    execute {
        let items = db.products.all().filter(|p: Product| { p.category == category });
        "Encontrados " + items.length().toString() + " productos en la categoría " + category
    }
}
```

### Componentes de un Bloque `agent`
1. **`description`**: Texto claro y descriptivo que el LLM utiliza para saber cuándo y cómo invocar la herramienta.
2. **`input`**: Esquema de parámetros fuertemente tipados. Los tipos opcionales (`T?` o `campo?: T`) se mapean como no obligatorios en el JSON Schema.
3. **`output`**: Tipo de dato de retorno garantizado por el sistema de tipos.
4. **`execute`**: Bloque de código Link.ai que se ejecuta cuando el LLM llama a la herramienta.

---

## 2. Generación de Manifiestos MCP (`mcp.json`)

Al compilar un archivo con `linkc build <app.link> <outdir>`, Link.ai genera automáticamente un archivo `mcp.json` que sigue la especificación formal del Model Context Protocol:

```json
{
  "mcpVersion": "1.0.0",
  "tools": [
    {
      "name": "RecommendProducts",
      "description": "Analiza el inventario y sugiere productos según categoría y presupuesto máximo",
      "inputSchema": {
        "type": "object",
        "properties": {
          "category": { "type": "string" },
          "maxPrice": { "type": "number", "description": "Número flotante de doble precisión" },
          "limit": { "type": "integer", "description": "Entero de 32 bits" }
        },
        "required": ["category"],
        "additionalProperties": false
      }
    }
  ]
}
```

---

## 3. Servidor MCP Nativo Vía Stdio (`linkc mcp`)

El compilador `linkc` incluye un servidor MCP nativo que se comunica mediante JSON-RPC 2.0 por entrada/salida estándar (`stdio`).

### Configuración en Cursor / Claude Desktop / Antigravity

Agrega la siguiente configuración a tu `mcp.json` o configuración de agentes:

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

### Herramientas Expuestas por el Servidor MCP

1. **`link_check`**:
   - **Descripción**: Realiza el análisis léxico, sintáctico y chequeo estático de tipos de un código fuente `.link` en memoria.
   - **Retorno**: Diagnósticos precisos con línea, columna y sugerencias.
2. **`link_build`**:
   - **Descripción**: Compila el código fuente `.link` y genera contratos TypeScript, componentes React TSX, esquemas Zod, OpenAPI y manifiestos MCP.
