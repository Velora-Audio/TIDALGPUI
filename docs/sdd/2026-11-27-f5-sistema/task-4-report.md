# F5 / Task 4: bandeja SNI + exit: relatório

## Commits (main)

1. `4565745` `fix(player): flush do play report no quit fora do contexto tokio`
2. `fa12006` `feat(app): bandeja com menu e exit`

## O que entrou

- `crates/app/src/tray.rs` (+ `tray/tests.rs`): StatusNotifierItem + dbusmenu escritos
  direto com **zbus 5** (já no workspace; nenhuma dependência nova, nenhuma lib de
  sistema). `ksni` não foi usada: o ganho seria poupar ~250 linhas, mas ela traz o
  pânico de bus morta no exit (ksni 0.3) que a referência contorna com `mem::forget`.
- Servidor numa thread própria (`tray`), como `power.rs`/`mpris.rs`: app → bandeja por
  um átomo + `mpsc` de acorde (rótulo Play/Pause: `ItemsPropertiesUpdated` +
  `LayoutUpdated`); bandeja → app por `async_channel` drenado por uma tarefa do
  primeiro plano, como `handoff.rs`/`mpris.rs`.
- Camada pura: `Item` (ids, rótulo, `action()`), `entries()`, `Request`, `resolve()`,
  `on_close()`. Cada item vira a mesma `mpris::Action` (`perform`, agora `pub(crate)`):
  Show = `Raise` (o foco do handoff), Play/Pause = `Toggle`, Quit = `cx.quit()`.
  Clique no ícone (`Activate`) alterna: janela ativa → minimiza, senão `Raise`;
  clique do meio = play/pause.
- "À vista" (`shown`) = o watcher lista o item **e** `IsStatusNotifierHostRegistered`
  é verdadeiro. A thread reconfere a cada 5 s (watcher que reinicia, host tardio) e
  re-registra. Sem barramento/watcher → `shown=false` → fechar sai.
- Fechar a janela: `Window::on_window_should_close` (existe no GPUI e é honrado no
  X11 e no Wayland): `on_close(shown)` → `Hide` (minimiza e cancela o fechamento) ou
  `Quit` (`cx.quit()` e deixa fechar).
- Ícone: o repo **não embarca ícone do app** (só os SVGs da UI e a fonte; o `.desktop`
  da T2 não tem `Icon=`). Sem arquivo novo, a bandeja desenha um pixmap ARGB32 48×48
  (disco ciano com triângulo de play) em código; `IconName` vai vazio.
- `shell/mod.rs`: `attach_tray`; `main.rs`: chama-o e atualiza os comentários do
  `--minimized`.

## Rulings e limitações (documentadas no código)

- **O GPUI não sabe esconder janela** (nem `hide` por janela; só `minimize_window`).
  "Esconder" = minimizar: o app segue no painel de tarefas. Por isso `--minimized` com
  bandeja à vista continua sendo minimizar (o gesto é o mesmo com ou sem bandeja; só os
  comentários mudaram). Esconder de verdade fica para quando o GPUI oferecer.
- **Defesa do exit** (`tray_exit`): o zbus não entra em pânico no destrutor da conexão
  com a bus morta, e nada espera a thread (sem `join`; ela encerra quando o `Handle`
  solta o canal). Uma bus morta só faz as chamadas da thread falharem. Não há o que
  `mem::forget`ar. Registrado no doc do módulo.
- Pode haver um pequeno atraso de até 5 s para a bandeja ser considerada "à vista" se
  o watcher subir depois do app (até lá, fechar sai: o lado seguro).
- Fechar via logout/WM manda o mesmo pedido de close e, com a bandeja à vista, será
  recusado (minimiza); o gerenciador de sessão acaba matando o processo. Não tratado.

## Bug encontrado e corrigido (commit 1)

O `on_app_quit` do `Player` fazia `reporter.shutdown().await` no executor do GPUI, onde
`tokio::time::timeout` panica (`there is no reactor running`). Tornou-se visível ao
testar o quit pela bandeja (`cx.shutdown()` = o que `cx.quit()` dispara): **o quit real
com play report ativo panicava**. Corrigido despachando o flush ao runtime do app
(`runtime::spawn`) e esperando só o `JoinHandle`. Teste de regressão
`player::tests::quit_flushes_report_outside_tokio_context` (vermelho antes, verde depois).

## Testes (binding)

Escritos primeiro contra o esqueleto (`unimplemented!()`): **os 3 falharam (red)**,
`0 passed; 3 failed`. Depois da implementação:

- `tray_menu_drives_player`: ordem do menu, ação de cada item, rótulo que vira
  Pause/Play, ids, `resolve`; e `perform` das ações Play-Pause/Next/Previous chega ao
  `Player` real (observado por `cx.observe`).
- `close_hides_when_tray_shown_quits_otherwise`: `on_close(true)=Hide`, `false=Quit`.
- `quit_saves_session_and_exits`: Quit = `Action::Quit`, o clique no ícone nunca sai;
  `cx.shutdown()` (o caminho do quit) grava o arquivo de sessão da fila da conta.
- Extras: `icon_pixmap_is_argb32`; `#[ignore] bus_registers_and_serves_menu` (watcher
  falso no barramento: registro, `shown`, `GetLayout` `(u(ia{sv}av))`, `Event clicked`,
  `Activate`) — passa sob `dbus-run-session -- cargo test -p tidalgpui tray::tests::bus -- --ignored`.

Seam de teste: `Player::set_queue_account_for_test`; `mpris::tests` ficou `pub(crate)`
com `player_in(state_dir)` compartilhado.

## Verificação

- `nix develop -c cargo test -p tidalgpui -p desktop-platform`: verde (174 + 27 passed).
- `scripts/check.sh` (fmt, clippy `-D warnings`, `cargo test --workspace`): exit 0.
- Bus test sob `dbus-run-session`: ok.
- `nix build .#default -L`: exit 0; smoke `timeout 8 ./result/bin/tidalgpui; echo $?` → 124 (sem watcher SNI no ambiente: a bandeja ficou "fora", o app subiu normal).

## Não verificado

Nenhum host SNI real (KDE/GNOME) foi usado: o menu e o registro foram exercitados só
contra o watcher falso do teste. O visual do ícone e o clique esquerdo/direito em um
painel real ficam para verificação manual.
