# F5 — rodada de correção após a revisão final

**Status:** DONE_WITH_CONCERNS (I1–I3 e M1–M4 corrigidos; portões verdes; desligamento e logout reais não exercitados).
Base `5327eda`, em `main`. M5 e os quatro itens de código morto ficaram fora, como pedido.

## Commits

- `e447a6b fix(app): salvar a sessão no logout e no SIGTERM` (I1)
- `b490542 fix(app): X da barra de título segue a regra da bandeja` (I2)
- `53c7bab fix(app): teste do flush sem espera de relógio` (I3)
- `9fdc26e fix: log do MPRIS, --play na segunda instância e drop da reserva` (M1–M3)
- `6b1b868 docs(testing): roteiro F5 para macOS e Windows` (M4)

## I1 — saída pedida pelo sistema

- `desktop-platform::power::spawn_shutdown_listener`: inibidor `delay` de `shutdown` seguro enquanto o app roda; em `PrepareForShutdown(true)` entrega um `Ack`, espera com `Ack::wait` (teto 5 s) e solta; em `false` retoma. O laço (`watch_shutdown`) é testado com o dublê do inibidor.
- `app::power::serve_exit`: `Player::prepare_quit` (sessão de fila + flush do play report, o mesmo do `on_app_quit`), `ack.done()`, `cx.quit()`. O flush é esperado antes do quit porque o GPUI só dá 200 ms aos observadores.
- SIGTERM: `tokio::signal`. A feature `signal` não estava ligada; liguei em `crates/app/Cargo.toml`. Nenhuma crate nova (`Cargo.lock` igual). O handler só avisa a thread da interface.
- Os dois ouvintes não sobem sob `cfg!(test)`.
- Vermelho: `shutdown_saves_session_and_quits` falhou em "a sessão de fila não foi gravada" contra um stub que só saía.

## I2 — X da barra de título

- `TitleBar::on_close_window` → `Shell::request_close` (antes `close_compact`), usado pelo X das duas janelas. O compacto não tem `TitleBar`; o X dele já seguia a regra.
- `tray::Handle` ganhou um `effect` injetável (a janela de teste não minimiza: `unimplemented!`).
- Vermelho: `titlebar_close_follows_tray_rule` falhou com "window not found" (o kit removia a janela).

## I3 — flake: a causa é outra, além da apontada

- O primeiro tique do `interval` é imediato e o `select!` o sorteava contra as mensagens. Listen processada → flush podia enviar e **apagar** a fila antes de o teste olhar.
- Sonda temporária (workers ocupados, 40 voltas): código original 20/40 sem ver o arquivo; só com o Ping da revisão 12/40; Ping + flush inicial antes do laço 0/40. A sonda não foi commitada.
- Correção: flush inicial antes do laço (mudança de produção pequena: a ordem deixa de ser sorteada) e `Msg::Ping` só de teste.
- **`cargo test -p tidalgpui` 20× seguidas: `quit_flushes_pending` ok 20/20; suíte 186 ok, 2 ignorados, nas 20.**

## Menores

- M1: o log do MPRIS leva só `Command::name()`.
- M2: **desvio do pedido.** Um `play-uri` por id faria a segunda instância tocar só o último (cada `play-uri` substitui a fila). Há um verbo novo, `play-tracks <id,…>`, para 2+ ids; com 1 id segue `play-uri`. As duas execuções leem os ids por `handoff::play_ids_from_args`. Vermelho: `second_instance_play_list_reaches_player_whole`.
- M3: mantive o `release_name`, limitado a 500 ms (assim o resume seguinte acha o nome livre). O `join` fica limitado por consequência. Vermelho: `reserve_drop_returns_on_a_stuck_bus` (daemon do barramento privado em `SIGSTOP`).
- M4: `docs/testing/f5-macos-windows.md`. Registra que macOS/Windows não têm áudio nenhum, nem foram compilados nesta fase.

## Verificação

- `cargo test -p tidalgpui -p desktop-platform -p audio-out`: 186 + 29 + 34 ok (5 ignorados).
- `cargo clippy` nos três, `--all-targets -D warnings`: 0.
- `scripts/check.sh`: 0 (rodado com o doc ainda fora do commit; nada de código mudou depois).
- `nix build .#default -L`: 0.
- `timeout 8 ./result/bin/tidalgpui`: 124.
- Ao vivo no KDE: `systemd-inhibit --list` mostra `TidalGPUI … shutdown … delay`; `kill -TERM` → saída 0 em 0,14 s, arquivo da fila com o horário da saída, sem processo restante.

## Concerns

1. `PrepareForShutdown` real (desligar/reiniciar) não foi exercitado.
2. Logout do KDE não foi exercitado: o salvamento depende de o SIGTERM chegar antes de o compositor derrubar a conexão Wayland.
3. Com o handler registrado, SIGTERM não mata mais o processo sozinho: UI travada só sai com SIGKILL.
4. Desligamento cancelado depois do `PrepareForShutdown(true)`: o app já terá saído (é o comportamento pedido).
5. `docs/sdd/` da F5 segue sem arquivar (citado na M4 da revisão, fora deste pedido).
