# Task 7 — F5 Sistema: autostart XDG + energia (inibição de sono e orçamento)

**Status:** concluída. Commits `6b5b06a feat(platform): autostart XDG` e `fa22ac9 feat(app): energia com inibição e oclusão`, direto no `main`. Árvore limpa; nada despachado a subagentes.

## O que foi feito

### Commit 1 — `feat(platform): autostart XDG` (6b5b06a)

- **`crates/desktop-platform/src/autostart.rs`** (novo, `#[cfg(target_os = "linux")]`, como o `scheme.rs`): porta do `labs/TidalFast/src/autostart.rs` com renome para tidalgpui.
  - `~/.config/autostart/tidalgpui.desktop` — resolvido por `directories::BaseDirs::config_dir()` + `/autostart` (mesma resolução `$XDG_CONFIG_HOME`→`$HOME/.config` da referência; o diretório *do app* não serve — a especificação XDG autostart manda em `~/.config/autostart`). `OVERRIDE_ENV = TIDALGPUI_AUTOSTART_TEST` sobrepõe a pasta para os testes.
  - `Exec` reusa `scheme::exec_quote` (agora `pub(crate)`) — aspas + escapes `` " ` $ \ `` + `%`→`%%` — **sem duplicar**; `scheme::program()` e `scheme::unwrap_nix_wrapper` viraram `pub(crate)` e são reusados (`$APPIMAGE` → `current_exe` → desembrulho do wrapper do Nix).
  - Gravação atômica via `crate::fs::write_atomic` (tmp+fsync+rename) e **compare-before-write** (conteúdo igual não reescreve).
  - `sync(enabled, minimized, profile)` aplicada no início do app (ligada: atualiza a entrada, seguindo o executável; desligada: remove a órfã) + API `enable/disable/is_enabled/supported`. `supported()` = `false` sob `FLATPAK_ID`; perfil alternativo (`profile` não vazio) nunca registra. A entrada carrega `--minimized`. macOS/Windows: roteiro (módulo `cfg(linux)`, igual ao `scheme.rs` — zero código morto).
- **`crates/app/src/settings.rs`**: `Settings.autostart: bool` com `#[serde(default)]` = `false` (arquivos antigos imunes), `Debug` inclui o campo.
- **`crates/app/src/main.rs`**: `autostart::sync(settings.autostart, true, "")` no início (depois do load das settings, dentro do closure do GPUI, com `#[cfg(target_os = "linux")]` como o `scheme::register`).

### Commit 2 — `feat(app): energia com inibição e oclusão` (fa22ac9)

- **zbus no grafo** (ruling do orquestrador respeitada): `zbus = "5"` como dependência de workspace, usada só no alvo Linux do `desktop-platform`. **Puro Rust** (`async-io` + `blocking-api`, nada de libdbus): o Cargo.lock ganhou **uma linha** (a entrada `zbus 5.19.0` no `desktop-platform` — o crate já estava no lock via gpui/oo7/ashpd/atspi) e o **flake não ganhou biblioteca nenhuma** (o `dbus` que lá está é a libdbus do keyring, pré-existente).
- **`crates/desktop-platform/src/power.rs`** (novo, sem GPUI/TIDAL):
  - `Budget::{Normal,Saver,Background}` + `Conditions{saver,display_off,locked,on_battery}` + `budget(conditions, window_shown, focused)` — a regra da referência: ninguém vendo (janela oculta/ocluída), tela apagada ou sessão travada → `Background`; poupador ou sem foco → `Saver`; bateria sozinha → `Normal`.
  - Inibição logind: `Power` com `Activity` = fd de `org.freedesktop.login1.Manager.Inhibit("sleep", "TidalGPUI", <reason>, "delay")` (drop do fd solta a trava; zbus blocking API, conexão própria por tomada — o app pede pouco); `set_playback_active` toma/solta conforme toca/pausa; recusa (sem barramento) só registra.
  - Suspende em duas fases: `suspending() -> Ack` → o app grava a sessão e confirma (`Ack::done()`) → `suspend_done(ack, saved)` solta o inibidor. `Ack` tem `is_done`/`wait(teto)` (Mutex+Condvar); sem confirmação, o teto do `delay` do logind (5 s por padrão) solta o sistema por fora — o sistema nunca fica preso ao app. `resumed()` retoma o inibidor se a reprodução ainda pede.
  - `spawn_suspend_listener(callback)`: thread própria assina `PrepareForSleep` e entrega `Event::{Suspending,Resumed}`; sem barramento de sistema (CI/contêiner) → `Err` e o app segue sem avisos.
  - IOKit (App Nap) e Windows: roteiro (no-op `NoInhibitor` fora do Linux).
- **`crates/app/src/power.rs`** (novo): o fio — `power::attach(cx, &player) -> PowerHandle` guardado pela `Shell` (campo `_power`, como o `Handoff`): observador do player sincroniza o inibidor com `is_playing()`; a thread do logind empurra eventos por `async_channel`; a tarefa do primeiro plano consome e, no `Suspending`, grava a sessão de fila (T9 — `Player::save_queue_session`, agora `pub(crate)`) e confirma o ack, soltando o inibidor depois; o resume retoma. **A gravação roda fora do empréstimo do `Power`**: o update do player pode disparar efeitos dentro do update (flush do GPUI roda os nossos observadores), e um `borrow_mut` aninhado entraria em pânico — por isso as duas fases.
- **`crates/app/src/main.rs`**: `--minimized` → `window.minimize_window()` no abrir. **Documentado:** a bandeja (T4) ainda não existe; esconder de vez deixaria a janela inalcançável, então hoje minimizada (o usuário ainda a alcança pelo painel de tarefas). Quando a T4 existir, o close esconde e o `show: false` do `WindowOptions` (que o GPUI expõe) toma o lugar do minimize.
- **Oclusão (`covered → Background` no desenho)**: o GPUI 0.2.2 **não expõe** evento de janela oculta/ocluída — o `PlatformWindow` dele não tem `set_visible`/occluded (só `is_maximized`, `minimize`, `on_active_status_change`, e `show: bool` só na criação). A regra pura está implementada e testada; ligá-la ao desenho ficou **follow-up documentado** (na doc de `power.rs` e no relato abaixo), como o orquestrador autorizou.

## Testes (os 4 nomes vinculantes, todos escritos e rodados em vermelho antes da implementação)

| Teste | Onde | Prova |
|---|---|---|
| `autostart_entry_written_atomically_and_idempotent` | `autostart.rs` | escreve a entrada com `Exec="…" --minimized`, sem temporários; com o diretório **só de leitura**, o sync repetido passa (compare-before-write — tentar escrever daria EACCES); mudar a flag refaz; `disable` remove (2×), perfil não registra, `is_enabled` acompanha |
| `autostart_unsupported_on_flatpak` | `autostart.rs` | `FLATPAK_ID` → `supported()==false`; sem ele → `true` (mutex serializa os testes que mexem em env) |
| `power_budget_follows_occlusion` | `power.rs` | oculta/display_off/locked → `Background`; saver/sem foco → `Saver`; bateria sozinha → `Normal` |
| `suspend_saves_session_and_acks` | `power.rs` | dublê do logind conta inibidores: tocando segura; na suspensão o inibidor segue seguro DURANTE a gravação (o arquivo da "sessão" sai antes), `ack.done()` + `suspend_done` soltam; `resumed()` retoma; pausado não retoma. Extras: `the_ack_waits_for_done` (o `wait` do Ack), `a_refused_inhibitor_never_holds` (sem logind, sem pânico) |

Ciclo honesto: os **4 testes de power rodaram em vermelho** (stubs `todo!()`, rodada `cargo test -p desktop-platform power` → 4 failed) antes da implementação; os **2 de autostart** foram escritos junto com a porta da referência (a prova do compare-before-write é determinística — diretório 0500 — e não dependeu de um ciclo vermelho separado).

## Verificação

- `nix develop -c cargo test -p desktop-platform -p tidalgpui` → **0** (27 + 164; suíte inteira do workspace: **534 passed, 0 failed**).
- `cargo clippy --workspace --all-targets -- -D warnings` → **0**; `scripts/check.sh` (fmt+clippy+test) → **0**.
- `nix build .#default -L` → **0**.
- Smoke: `timeout 8 ./result/bin/tidalgpui; echo $?` → **124** (com display — o app subiu e ficou vivo; avisos de fontes/update-desktop-database ausentes no sandbox, não fatais).

## Preocupações / follow-ups

1. **Oclusão sem fio** (autorizado pelo orquestrador): GPUI 0.2.2 não entrega `Occluded` nem esconder/mostrar janela pós-criação — a regra `Budget::Background` está testada; o fio no desenho espera o GPUI expor o evento (ou a bandeja+`show:false` da T4 cobrirem o caso "escondida").
2. **`--minimized` = minimize, não hide**, enquanto a T4 não existe (documentado no `main.rs`).
3. **Flake pré-existente**: `play_report::tests::quit_flushes_pending` falhou 1× na suíte paralela e passou nas 3 rodadas seguintes (isolada e completa) — não é desta task (temporização do reporter sob carga), mas vale olhar no fechamento da fase.
4. **`Ack::wait`** não é usado pelo fio do app (a confirmação chega na mesma janela de escalonamento); existe porque é o contrato da referência e está testado — se ninguém o usar até o fechamento da fase, considerar removê-lo.
5. Conexão nova do logind por tomada de inibidor (simples; transições tocar/pausar são raras) — se o review quiser, dá para compartilhar uma conexão.
