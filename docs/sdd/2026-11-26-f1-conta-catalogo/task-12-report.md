> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 12 — Tela de login e conta no topo: relatório

**Status:** DONE
**Commits:** `c47e717` `feat(app): tela de login` · `1e0084b` `feat(app): conta no top bar com logout` (ambos em `main`, cada um compila e passa os 27 testes sozinho — verificado em worktree no commit 1).

## Implementado

- **`crates/app/src/shell/login.rs`** (novo): `LoginView` (view GPUI com `Entity<Session>` + `Entity<InputState>` para o fluxo PKCE, observando a sessão). Coluna centrada de 320 (`v_flex().size_full().items_center().justify_center()`), título em `HEADING_30`, aviso (`Session::notice()`) em `BODY`/`TEXT_20` acima dos botões. Estados do `AuthState`:
  - `SignedOut` → pílula branca `primary()` "Log in" (id `login-device`, 48px, `rounded_full`) → `sign_in_device`; secundário "Log in with Max (hi-res)" (`login-pkce`) → `sign_in_pkce`.
  - `AwaitingDevice` → heading "Waiting for you to approve in your browser", código grande (40/48 w700), endereço de verificação (`PARAGRAPH_20`) e "Cancel" → `cancel`.
  - `AwaitingRedirect` → heading "Paste the address from your browser", `Input` do gpui-kit (`login-redirect-input`, placeholder com a URL modelo), "Continue" (`login-continue`, desabilitado enquanto vazio) → lê o valor do `InputState` e chama `submit_redirect`, "Cancel", e o link "Didn't open? Open the sign-in page again" (`login-reopen`, variant `link`) que chama `cx.open_url(&url)` com a URL guardada no próprio `AuthState::AwaitingRedirect { url }` — **nenhuma método novo foi preciso em `session.rs`** para reabrir a página.
  - `Connecting` → `Spinner` + "Connecting to TIDAL…"; `Restoring` → spinner.
- **`shell/mod.rs`**: `Shell::new(session: Entity<Session>, window, cx)` cria a `LoginView`, guarda a `Subscription` de `cx.observe(&session, |_, _, cx| cx.notify())`; fora de `SignedIn` a área de conteúdo renderiza `login_area` (login centralizado), no `SignedIn` o `content_area` placeholder — sidebar, top bar e player bar continuam nos dois casos.
- **`main.rs`**: `SessionGlobal` removido; a entidade `Session` (com `restore` antes de abrir a janela) é entregue ao `Shell::new` dentro do `open_window`.
- **`session.rs`**: `#![allow(dead_code)]` global removido. Adições mínimas, todas explicadas: (1) `#[allow(dead_code)]` pontual em `Session::api()` — é a API do catálogo da próxima fase e ainda não tem chamador neste bin; (2) `#[cfg(test)] pub(crate) mod tests;` e helpers `pub(crate)` em `session/tests.rs` (`local_server`, `endpoints`, `new_session`, `until`, constantes) para o teste da login view reutilizar o servidor local sem duplicar código. Nada mais mudou.
- **`shell/top_bar.rs`** (commit 2): `TopBar::new(session)`; no `SignedIn` o avatar é um `Button` ghost 32x32 circular com tooltip = nome, filho = `img(user.picture.url(100, 100))` com `rounded_full()` + `ObjectFit::Cover`, ou a inicial maiúscula do nome sobre `image_placeholder`; o clique abre um `Popover` (`account-menu`) com um único item "Log out" (`log-out`) que chama `Session::sign_out`. Fora do `SignedIn`, o placeholder circular antigo.

## TDD (evidence)

- **RED:** teste `shell::login::tests::continue_submits_pasted_address` escrito antes da view (stub que renderiza `div()` vazio). Falhou com `missing ElementId Name("login-redirect-input") … Registered paths: <none>` — exatamente o esperado.
- **GREEN:** após implementar, `cargo test -p tidalgpui` → 27 passed, incluindo o teste: abre janela de teste com a `LoginView`, `sign_in_pkce`, `window.click("login-redirect-input")`, `window.input(REDIRECT)` (simulação real de texto via test-support do gpui-kit — **não** foi preciso cair no fallback manual), `window.click("login-continue")`, e afirma que o POST no `/oauth2/token` do servidor local traz `code=abc-123` no corpo — ou seja, o texto digitado chegou ao `submit_redirect`. Keystrokes reais no `Input` funcionaram; nenhuma limitação a documentar.

## Verificação (todos via `nix develop -c …`)

- `cargo test -p tidalgpui` → **27 passed, 0 failed** (no HEAD e no commit 1 isolado em worktree).
- `scripts/check.sh` (fmt --check + clippy `--workspace --all-targets -- -D warnings` + test --workspace) → **exit 0**.
- `nix build .#default -L` → **exit 0**.
- Fumaça: `nix develop -c bash -c 'timeout 8 cargo run -p tidalgpui; echo $?'` → **124**; `timeout 20 ./result/bin/tidalgpui` → **124**.

## Arquivos

- Criado: `crates/app/src/shell/login.rs`
- Modificados: `crates/app/src/shell/mod.rs`, `crates/app/src/shell/top_bar.rs`, `crates/app/src/main.rs`, `crates/app/src/session.rs`, `crates/app/src/session/tests.rs`

## Portado do TidalFast vs. novo

- **Portado (estrutura, não o código egui):** estado único de heading que muda por fluxo (`Log in to TidalGPUI` / "Waiting for you to approve in your browser" / "Paste the address from your browser"), código do device em 40px bold, pílula branca 48px "Log in", botão secundário hi-res, input single-line com placeholder de URL + "Continue" desabilitado vazio + "Cancel" + link "Didn't open? Open the sign-in page again", spinner + "Connecting to TIDAL…" no connecting, aviso acima dos botões, coluna central ~320-340.
- **Novo:** mapeamento para `AuthState` do `Session` (T11) em vez do `AuthStatus` do egui; `Input`/`InputState`, `Button` (variants `primary`/`secondary`/`ghost`/`link`), `Spinner`, `Popover` do gpui-kit; `img()` + `ObjectFit::Cover` para a foto; tokens `HEADING_30`/`BODY`/`PARAGRAPH_20` + paleta `cx.tidal()`; wiring `Shell` ↔ `Entity<Session>` com `cx.observe`; teste de comportamento dirigido por janela de teste.
- **Diferenças intencionais:** coluna 320 (TidalFast usa 340); `Cancel` só nos fluxos em andamento (device/redirect), não no `SignedOut` (o brief lista Cancel só nesses estados); sem fade-in/motion nem proxy settings (fases outras).

## Self-review

- Strings de UI em inglês, exatamente como o brief/plan (o app é em inglês como o TidalFast).
- Nenhum log/Debug de tokens, grants, client ids ou query strings — o teste só afirma `body.contains("code=abc-123")` (o código de autorização, não um segredo de cliente); `AuthState::AwaitingRedirect` continua sem URL no `Debug`.
- A URL de reabertura sai de `AuthState::AwaitingRedirect { url }` (já pública), então `session.rs` não ganhou método novo para isso.
- `notice()` é consumido pela login view; `api()` ficou com allow pontual (único item ainda sem chamador fora dos testes).
- Clippy `-D warnings` limpo no HEAD; no commit 1 isolado o único aviso seria `sign_out` sem chamador (usado só no commit 2) — o commit 1 compila e passa todos os testes; o check.sh completo roda antes do último commit, como combinado.

## Concerns / pendências

- O menu do avatar tem um item só ("Log out") nesta fase, como pedido; popover posicionado pelo `Popover` padrão do kit (ancorado no avatar).
- A foto do usuário carrega de `resources.tidal.com` em rede real (sem cache próprio ainda — o `img()` usa o cache global de imagens do gpui).
- Verificação visual ao vivo (login real no navegador, restauração ao reabrir, logout voltando à tela de login) fica para a fumaça ao vivo do épico F1 — não coberta por testes automatizados de rede real contra o TIDAL.
