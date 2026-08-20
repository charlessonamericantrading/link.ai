//! Ejecución real de `parallel { ... }` (Bloque B v0, concurrencia
//! estructurada acotada).
//!
//! ## Por qué está limitado a `http.get`/`http.post`
//!
//! `Env` (`HashMap<String, Rc<RefCell<Value>>>`) y `Checker` (con varios
//! campos `RefCell` -- `resolving_types`, `infer_types`, `hover_result`)
//! NO son `Send`/`Sync`. Ninguno de los dos puede cruzar a un
//! `std::thread::spawn` sin una reescritura mucho más grande del intérprete
//! (cambiar `Rc<RefCell<_>>` por `Arc<Mutex<_>>` en todo `runtime/mod.rs` y
//! `checker.rs` -- una apuesta de arquitectura evaluada y descartada para
//! v0, ver el historial de esta sesión).
//!
//! `check_parallel_stmt` (checker.rs) restringe cada binding de un
//! `parallel` a ser SINTÁCTICAMENTE `http.get(...)`/`http.post(...)` --
//! nunca `infer(...)`, nunca una llamada a `db`, nunca una variable que
//! resuelva a lo mismo. Esa restricción es lo que hace este archivo
//! posible: los ARGUMENTOS de cada llamada (URLs, cuerpos -- siempre
//! `String`) se evalúan en `eval_block` (runtime/mod.rs), contra el `Env`
//! compartido, ANTES de llegar acá -- por eso este módulo ni siquiera
//! IMPORTA `Env`/`Checker`/`Fns`, mismo criterio de frontera que ya separa
//! `runtime/llm.rs` del resto del intérprete. Lo único que cruza a cada
//! hilo hijo es un `String` ya evaluado, dueño de sus propios datos,
//! trivialmente `Send`.
//!
//! `infer(...)` queda fuera de v0 por la misma razón: validar la
//! respuesta del modelo contra `T` necesita `&Checker` completo
//! (`json_to_typed_value`), no solo un par de tablas de solo lectura.

/// Forma de la llamada que un binding de `parallel` tiene permitida, ya
/// extraída (por `eval_block`) de la expresión que `check_parallel_stmt`
/// garantizó tenía esta forma exacta.
pub(crate) enum LeafCall {
    Get { url: String },
    Post { url: String, body: String },
}

/// Lanza un hilo de SO por llamada, las corre todas de verdad en paralelo,
/// y une antes de devolver -- `calls` y el resultado están en el MISMO
/// orden (el de declaración de los bindings), nunca en orden de qué hilo
/// terminó primero: con timing de red real, ese orden cambia de corrida en
/// corrida, y el resultado de este bloque no debería.
pub(crate) fn run_parallel(calls: Vec<(String, LeafCall)>) -> Vec<(String, Result<String, String>)> {
    let handles: Vec<(String, std::thread::JoinHandle<Result<String, String>>)> = calls
        .into_iter()
        .map(|(name, call)| {
            let handle = std::thread::spawn(move || match call {
                LeafCall::Get { url } => match ureq::get(&url).call() {
                    Ok(resp) => Ok(resp.into_string().unwrap_or_default()),
                    Err(e) => Err(format!("error HTTP al hacer GET a {url}: {e}")),
                },
                LeafCall::Post { url, body } => match ureq::post(&url).send_string(&body) {
                    Ok(resp) => Ok(resp.into_string().unwrap_or_default()),
                    Err(e) => Err(format!("error HTTP al hacer POST a {url}: {e}")),
                },
            });
            (name, handle)
        })
        .collect();

    handles
        .into_iter()
        .map(|(name, handle)| {
            let outcome = handle.join().unwrap_or_else(|_| Err("el hilo de 'parallel' entró en panic".to_string()));
            (name, outcome)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sin depender de red real: dos "URLs" que ninguna resuelve deberían
    /// fallar las dos, cada una con SU propio mensaje, en el orden de
    /// declaración -- confirma que `run_parallel` no se cuelga ni pierde
    /// ningún resultado, sin necesitar un servidor mock para esto.
    #[test]
    fn dos_llamadas_que_fallan_devuelven_sus_dos_errores_en_orden() {
        let results = run_parallel(vec![
            ("a".to_string(), LeafCall::Get { url: "http://127.0.0.1:1/no-existe-a".to_string() }),
            ("b".to_string(), LeafCall::Get { url: "http://127.0.0.1:1/no-existe-b".to_string() }),
        ]);
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].0, "a");
        assert_eq!(results[1].0, "b");
        assert!(results[0].1.is_err());
        assert!(results[1].1.is_err());
    }

    #[test]
    fn una_sola_llamada_funciona_igual_que_dos() {
        let results = run_parallel(vec![("a".to_string(), LeafCall::Get { url: "http://127.0.0.1:1".to_string() })]);
        assert_eq!(results.len(), 1);
        assert!(results[0].1.is_err(), "puerto 1 no deberia tener nada escuchando");
    }
}
