# Sistema de Capacidades y Seguridad en Link.ai (`with`)

El **Sistema de Capacidades** de Link.ai es un modelo de efectos formales diseñado para garantizar la seguridad y el aislamiento entre entornos de ejecución (Frontend vs. Backend vs. Agentes).

---

## 1. ¿Por qué un Sistema de Capacidades?

En aplicaciones tradicionales full-stack escritas en TypeScript o JavaScript, es común cometer errores donde código de servidor (como consultas directas a SQL o acceso al sistema de archivos) se filtra inadvertidamente en paquetes de cliente, o donde componentes UI invocan APIs no autorizadas.

Link.ai resuelve esto en la raíz del lenguaje mediante **Capacidades Declarativas**:
- Todo bloque que requiera interactuar con el mundo exterior debe declarar explícitamente qué capacidades necesita.
- El verificador de tipos comprueba estáticamente que ninguna operación exceda las capacidades otorgadas.

---

## 2. Capacidades Nativas del Sistema

Link.ai incluye 5 capacidades estándar:

| Capacidad | Descripción | Entorno Permitido |
| :--- | :--- | :--- |
| `Db` | Acceso a colecciones de base de datos tipada (`db.*`). | **Solo Backend** |
| `Fs` | Lectura y escritura en el sistema de archivos del host. | **Solo Backend** |
| `Net` | Realización de peticiones HTTP salientes y sockets. | Backend y Agentes |
| `Env` | Lectura de variables de entorno y secretos del sistema. | **Solo Backend** |
| `Dom` | Manipulación de la interfaz gráfica y eventos de navegador. | **Solo Frontend** |

---

## 3. Declaración y Uso

### Servicios de Backend con `Db` y `Env`
```link
service PaymentService with Db, Net, Env {
    rpc processCharge(userId: Int, amount: Float) -> Bool {
        let user = db.users.find(userId);
        // Net.post(...) y lectura de secretos
        true
    }
}
```

### Componentes de Frontend con `Dom`
```link
component Counter with Dom {
    state count: Int = 0

    view {
        <div>
            <p>{"Contador: "}{count}</p>
            <button onClick={|_| { count = count + 1; }}>
                {"Incrementar"}
            </button>
        </div>
    }
}
```

---

## 4. Regla de Aislamiento Estricto (Browser Target)

El compilador `linkc` impone la siguiente regla invariable:

> **Un `component` no puede declarar ni utilizar directa ni indirectamente las capacidades `Db`, `Fs` o `Env`.**

Si un desarrollador o agente de IA intenta escribir:
```link
component InvalidComponent with Db { ... } // ❌ ERROR DE COMPILACIÓN
```

El compilador emitirá un error semántico inmediato impidiendo la generación de código:
```
error: el componente 'InvalidComponent' no puede requerir la capacidad 'Db'
  --> app.link:10:28
   |
10 | component InvalidComponent with Db {
   |                             ^^^^^^ componentes UI solo pueden ejecutarse en target navegador/DOM
```

---

## 5. Definición de Capacidades Personalizadas

Los desarrolladores pueden definir sus propios dominios de capacidad mediante la palabra clave `capability`:

```link
capability Analytics {
    trackEvent,
    identifyUser,
}

service AnalyticsService with Analytics {
    rpc logVisit(page: String) -> Void {
        // Ejecución autorizada para Analytics
    }
}
```
