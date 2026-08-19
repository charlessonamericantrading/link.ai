# vite-plugin-link

Plugin oficial de [Vite](https://vitejs.dev/) para importar y compilar archivos `.link` del lenguaje [Link.ai](https://github.com/charlessonamericantrading/link.ai) con Hot Module Replacement (HMR) y TypeScript de extremo a extremo.

---

## 📦 Instalación

```bash
npm install -D vite-plugin-link
```

---

## ⚡ Uso en `vite.config.ts`

```typescript
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import { linkPlugin } from 'vite-plugin-link';

export default defineConfig({
  plugins: [
    linkPlugin(),
    react(),
  ],
});
```

---

## 🚀 Importar Componentes `.link` en React

```tsx
import React from 'react';
import { TaskApp } from './app.link';

export function Main() {
  return (
    <div className="container mx-auto">
      <TaskApp />
    </div>
  );
}
```
