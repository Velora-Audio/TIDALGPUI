//! O runtime tokio estático do app: toda a rede roda nele, fora da thread
//! da UI.
//!
//! A ponte com o GPUI segue `GPUI-KIT/website/docs/task.md`: a UI larga o
//! trabalho aqui com [`spawn`], aguarda o `JoinHandle` num `cx.spawn` e
//! aplica o resultado na entidade via `WeakEntity::update` + `cx.notify`.
//! Nada de GPUI (entidade, `Context`, `cx`) é tocado dentro do runtime.

use std::future::Future;
use std::sync::LazyLock;

/// O runtime de todas as tarefas de rede (multi-thread).
/// Produção usa 2 workers (rede leve); testes usam 8 porque ~20 testes
/// de UI rodam em paralelo no mesmo processo e cada um sobe o seu
/// `test_server` + cliente nesse runtime compartilhado — com 2 workers a
/// rede atrasa sob `cargo test --workspace` com carga e os timeouts de
/// 3–5 s estouram (flake `sticky_bar_on_radio_page` 1/20).
static RUNTIME: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
    let workers = if cfg!(test) { 8 } else { 2 };
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(workers)
        .thread_name("tidalgpui-runtime")
        .enable_all()
        .build()
        .expect("runtime tokio do app")
});

/// O runtime compartilhado do app. A UI fala com ele pelo [`spawn`]; o
/// acesso direto (`block_on`) é do fetch do player e dos testes (o
/// servidor HTTP local roda nele).
pub fn runtime() -> &'static tokio::runtime::Runtime {
    &RUNTIME
}

/// Roda um future no runtime compartilhado, fora da thread da UI.
pub fn spawn<F>(fut: F) -> tokio::task::JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    RUNTIME.spawn(fut)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn spawn_returns_the_result_through_the_handle() {
        // A ponte que o app inteiro usa: o `JoinHandle` entrega o resultado
        // de volta a quem aguardar.
        let answer = runtime().block_on(spawn(async { 40 + 2 }));
        assert_eq!(answer.expect("tarefa do runtime"), 42);
    }

    #[test]
    fn runtime_workers_are_named() {
        // Tarefas simultâneas provam os workers; o nome da thread confere
        // o `thread_name` do builder (2 em produção, 8 em teste).
        let tasks: Vec<_> = (0..8).map(|_| spawn(thread_name_of_worker())).collect();
        let names = runtime().block_on(async {
            let mut names = Vec::with_capacity(tasks.len());
            for task in tasks {
                names.push(task.await.expect("tarefa do runtime"));
            }
            names
        });
        assert!(
            names.iter().all(|name| name == "tidalgpui-runtime"),
            "threads do runtime sem o nome esperado"
        );
    }

    /// O nome da thread do worker que roda a tarefa, após uma pequena
    /// espera para o runtime espalhar as tarefas.
    async fn thread_name_of_worker() -> String {
        tokio::time::sleep(Duration::from_millis(20)).await;
        std::thread::current()
            .name()
            .map(str::to_string)
            .unwrap_or_default()
    }
}
