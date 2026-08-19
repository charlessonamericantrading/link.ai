# Componentes Reactivos Frontend y Emisión TSX (`component`)

Link.ai permite escribir interfaces de usuario reactivas directamente en el mismo archivo `.link` donde se definen los tipos y servicios de backend, garantizando cero desincronización en las propiedades y llamadas a APIs.

---

## 1. Declaración de un Componente

Un componente se define con la palabra clave `component`, recibiendo parámetros de entrada (props) fuertemente tipados:

```link
component TodoItem(task: Task, onToggle: (Int, Bool) -> Void, onDelete: (Int) -> Void) {
    view {
        <div class="todo-row">
            <input
                type="checkbox"
                checked={task.completed}
                onChange={|_: Bool| { onToggle(task.id, !task.completed); }}
            />
            <span class={if task.completed { "done" } else { "pending" }}>
                {task.title}
            </span>
            <button onClick={|_: String| { onDelete(task.id); }}>
                {"Eliminar"}
            </button>
        </div>
    }
}
```

---

## 2. Estado Local (`state`) y Ciclo de Vida (`onMount`)

Los componentes pueden declarar variables de estado reactivo y bloques de inicialización que se ejecutan cuando el componente se monta en la pantalla:

```link
component TodoApp with Dom {
    state tasks: Task[] = []
    state newTitle: String = ""
    state loading: Bool = true

    onMount {
        tasks = TaskService.list();
        loading = false;
    }

    view {
        <div class="app-container">
            <h1>{"Mis Tareas"}</h1>
            if loading {
                <p>{"Cargando tareas..."}</p>
            } else {
                <div class="list">
                    for t in tasks {
                        <TodoItem
                            task={t}
                            onToggle={|id: Int, done: Bool| {
                                TaskService.toggle(id, done);
                                tasks = TaskService.list();
                            }}
                            onDelete={|id: Int| {
                                TaskService.remove(id);
                                tasks = TaskService.list();
                            }}
                        />
                    }
                </div>
            }
        </div>
    }
}
```

---

## 3. Generación de Código React TSX

Al ejecutar `linkc build <app.link> <outdir>`, el emisor `ui_emit.rs` produce componentes funcionales de TypeScript con React estándar (`components.tsx`):

- Cada `state name: T = init` se traduce a `const [name, setName] = useState<T>(init);`.
- Cada bloque `onMount` se traduce a `useEffect(() => { ... }, []);`.
- Las expresiones `if` y `for..in` se transforman en operadores ternarios y `.map(...)` optimizados en JSX.
- Las llamadas a servicios backend quedan tipadas automáticamente con el cliente generado `client.ts`.
