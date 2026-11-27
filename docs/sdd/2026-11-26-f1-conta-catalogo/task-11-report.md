> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 11 — Runtime e sessão no app (N4)

**Status:** DONE
**Commits:** `342639c feat(app): runtime tokio para a rede` · `ff77a17 feat(app): sessão TIDAL com restauração e cofre`

## Implementado

### `crates/app/src/runtime.rs` (commit 1)
- `static RUNTIME: LazyLock<Runtime>` — multi-thread, **2 workers**, `thread_name("tidalgpui-runtime")`, `enable_all` (o `TestServer` usa timer e IO).
- `pub fn runtime() -> &'static Runtime` e `pub fn spawn<F>(fut) -> JoinHandle<F::Output>` (`F: Future + Send + 'static`, saída `Send + 'static`).
- Dois testes próprios: o `JoinHandle` devolve o resultado; dois workers simultâneos com o nome de thread esperado.

### `crates/app/src/session.rs` + `crates/app/src/session/tests.rs` (commit 2)
- `AuthState { Restoring, SignedOut{notice}, AwaitingDevice{user_code,verification_uri}, AwaitingRedirect{url}, Connecting, SignedIn{user} }` — `PartialEq`; `Debug` manual que **esconde a URL do PKCE** (leva client id e desafio).
- `SessionDeps { store: Arc<dyn SecretStore>, settings, endpoints, user_agent }`; `Session::new(deps, cx)` monta o cliente HTTP com `settings.http_config` — proxy inválido ⇒ sem cliente (nunca conexão direta) e o estado inicial já nasce com o aviso.
- Métodos: `state()`, `notice()` (aviso vigente: no `SignedOut` é o do estado; no `SignedIn`, o do cofre que falhou), `api() -> Option<Arc<TidalApi>>`, `restore`, `sign_in_device`, `sign_in_pkce` (`cx.open_url`), `submit_redirect`, `cancel`, `sign_out`.
- **Ponte** (padrão de `GPUI-KIT/website/docs/task.md`): cada operação larga o futuro no `runtime::spawn`, o `cx.spawn` da UI aguarda o `JoinHandle` e aplica o resultado via `WeakEntity::update` + `cx.notify`. Nada de GPUI dentro do runtime.
- **Guarda de gerações**: `begin()` incrementa `generation` na entidade e num espelho `Arc<AtomicU64>` visível ao runtime. `settle(era, …)` descarta resultado de geração antiga (nunca reabre sessão, nunca desfaz cancelamento/logout). Toda mutação do cofre (gravar/apagar) no lado tokio verifica o espelho antes — um fluxo atrasado não grava nem apaga nada depois de cancelar/sair. `begin()` também cancela a sonda do device code pelo `watch`.
- **Cofre**: chave `"tidal-grant"`, envelope `{"version":1,"grant":…}` (`StoredGrant`). Toda operação de cofre roda em `tokio::task::spawn_blocking` (pode bloquear 30 s; nunca na thread do runtime à espera de resposta). Falha ao gravar no login ⇒ segue `SignedIn` com `notice` = "Não foi possível guardar o login no cofre do sistema; ele vale até fechar o app"; a persistência do refresh (closure `PersistGrant`) grava via `spawn_blocking` e informa a UI por canal `mpsc` (uma task da entidade drena: `Saved` limpa o aviso, `Failed` o põe) — falha vira aviso, nunca pânico. Nada vai para arquivo.
- **Sequência após o grant**: grava no cofre (logins novos; restauração não regrava o que já veio de lá), `session()` quando falta país, `me()`, então `SignedIn { user }`. `SignInExpired` ⇒ apaga do cofre e `SignedOut`; rede fora ⇒ `SignedOut { notice: "Sem conexão com o TIDAL" }` **mantendo** o grant no cofre; outros erros ⇒ `SignedOut` com a mensagem legível do `ApiError`.
- `sign_out`: `SignedOut` otimista na hora; no runtime, `logout` (Bearer com o token vivo, esforço melhor) e apagamento do cofre, ambos generation-guarded.
- **`main.rs`**: `env_logger` (filtro padrão `warn`, `RUST_LOG` detalha; GPUI-KIT não fornece logger da fachada `log` — usa `tracing`), `AppDirs::for_app("com","tidalgpui","TidalGPUI")`, `Settings::load`, entidade `Session`, `restore` **antes** de abrir a janela, sessão mantida viva num global GPUI (`SessionGlobal`) até a Task 12 entregá-la ao `Shell`. Nenhuma UI construída.
- **`settings.rs`**: `#![allow(dead_code)]` removido (carry-forward da Task 10); sobraram `#[allow(dead_code)]` pontuais e comentados em `save` (tela de configurações futura) e `client_ids` (chamado só pelo login ainda não alcançável do `main`; some quando a Task 12 ligar a tela). `runtime.rs` também trocou o allow de módulo por um pontual em `runtime()` (usado pelos testes).

## TDD

- **RED** (`cargo test -p tidalgpui session` contra o esqueleto com a API completa e corpos vazios): `0 passed; 9 failed` — timeouts de `cx.condition` (restore/logins nunca resolviam), `opened_url` vazio, `/token` nunca chamado. Registrado na sessão antes da implementação.
- **GREEN**: `10 passed; 0 failed` após a implementação (incluindo um ajuste no próprio teste: esperar a requisição do `/token` sair antes de cancelar, para a resposta atrasada existir de verdade; e `cancel()` passou a **não** derrubar a ponte — o descarte precisa acontecer pelo guarda de gerações, não por queda de task).
- Testes (todos `#[gpui_kit::test]` async, `MemoryStore`/store que sempre falha, `TestServer` com as quatro bases apontadas a ele, ponte pelo runtime real, `allow_parking` no executor para a UI esperar rede de verdade):
  `restore_with_valid_grant_signs_in` · `restore_without_grant_is_signed_out` · `restore_rejected_grant_signs_out_and_deletes` · `restore_offline_keeps_the_grant_in_the_vault` · `pkce_redirect_signs_in_and_saves_grant` · `sign_in_without_keyring_keeps_session_in_memory` · `late_sign_in_after_cancel_is_dropped` · `sign_out_deletes_grant_and_calls_logout` · `device_code_signs_in_after_approval` · `device_cancel_stops_the_poll`.

## Verificação

- `nix develop -c scripts/check.sh` → **0** (fmt + clippy `--all-targets -D warnings` + testes de todo o workspace).
- `nix develop -c cargo test -p tidalgpui` → 26 passaram (16 pré-existentes + 2 runtime + 10 sessão... conferindo: 16 + 10 = 26; os 2 de runtime já contavam nos 16 do commit 1).
- Commit 1 sozinho: testado verde (16 testes, clippy e fmt limpos) antes do commit.
- Fumaço headless: `nix develop -c timeout 8 ./target/debug/tidalgpui` → **124** (janela rodou os 8 s, sem pânico nem saída antecipada; avisos de fonte/wgpu são os ruídos normais do ambiente).

## Arquivos

- Criados: `crates/app/src/runtime.rs`, `crates/app/src/session.rs`, `crates/app/src/session/tests.rs`.
- Modificados: `crates/app/src/main.rs`, `crates/app/src/settings.rs`, `crates/app/Cargo.toml` (+`tokio`, `reqwest` [tipo do cliente], `env_logger`; dev `tidalgpui-tidal` com `test-support`), `Cargo.toml` (+`env_logger` no workspace), `Cargo.lock`.
- Nada fora de `crates/app` (exceto `Cargo.toml`/`Cargo.lock` para as deps).

## Auto-revisão

- Segredos: `Session` sem `Debug` (carrega o access token do logout); `Outcome`/`FlowCtx`/`StoredGrant` sem `Debug`; `AuthState::Debug` esconde a URL do PKCE; nenhum log cita token, grant, client id, header ou query — mensagens de erro são as `Display` do crate `tidal`, já garantidas sem segredos. Testes nunca ecoam a URL nem o JSON do cofre (comparam valores decodificados; assert da URL usa mensagem fixa).
- `crashed()` (tarefa tokio que morreu) não ecoa o pânico — aviso genérico.
- `cancel()` hoje **mantém** a ponte viva até o fim do fluxo: o resultado atrasado chega e é descartado pelo guarda — é isso que o teste exercita. Se a Task 12 preferir derrubar a task ao trocar de fluxo, o guarda cobre dos dois jeitos (e a sonda do device continua cancelada pelo `watch`).
- A persistência do refresh e a gravação do login novo são generation-guarded também: um refresh atrasado não ressuscita login no cofre depois de um logout, e um logout atrasado não apaga o grant de um login novo iniciado por cima.

## O guarda de gerações em cada Review Focus

1. **Rajada de 401 (um refresh só)**: é do `Tokens`/pipeline (T6), não de uma operação do usuário — o guarda não participa; o refresh resultante persiste no cofre via closure (spawn_blocking + canal de aviso).
2. **429 em série**: idem T6 (`RateLimited` no pipeline). Se aparecer durante login/restauração, vira `SignedOut` com mensagem legível; o grant novo gravado antes fica no cofre (recuperável no próximo início).
3. **Refresh `invalid_grant` ao abrir**: `restore` (geração N) recebe `SignInExpired` ⇒ apaga o cofre **se a geração N ainda for a atual** e vai `SignedOut`. **429/rede fora ao abrir**: `Network` ⇒ `SignedOut { notice: "Sem conexão com o TIDAL" }` e o grant **continua** no cofre (testado em `restore_offline_keeps_the_grant_in_the_vault`; o apagamento nunca acontece nesse caminho). Um `restore` atrasado apagando "tarde demais" não existe: se outra operação abriu geração nova, o espelho atômico barra o apagamento (o cofre passa a pertencer ao fluxo novo).
4. **Cofre indisponível**: o login segue `SignedIn` com o aviso (testado com store que sempre falha); o refresh seguinte tenta o cofre de novo e o canal atualiza o aviso (`Saved` limpa, `Failed` repõe). Nada em arquivo, sem pânico.
5. **Resposta depois de cancelar/sair**: `cancel`/`sign_out` (ou qualquer operação nova) incrementa a geração na entidade e no espelho; a resposta atrasada chega pela ponte ainda viva, `settle` vê geração antiga e **descarta** — nunca reabre sessão. Antes disso, o lado tokio já abortou o fluxo no primeiro toque no cofre (`Abandoned`): nada é gravado. Testado em `late_sign_in_after_cancel_is_dropped` (o `/token` é chamado com atraso de 300 ms, o cancelamento vem antes da resposta; ao responder: estado `SignedOut`, cofre vazio, nenhum `me()`), e a sonda do device morre pelo `watch` (`device_cancel_stops_the_poll`).

## Preocupações

- **`#![allow(dead_code)]` migrou** para `session.rs` (nota: "a tela de login (Task 12) chama state/sign_in_*/cancel") — no bin, sem UI, só `new`/`restore` são alcançáveis do `main`. Remover na Task 12; os allows pontuais de `settings.rs` (`save`, `client_ids`) têm o mesmo destino.
- `main` mantém a sessão num global GPUI (`SessionGlobal`) porque o `Shell` ainda não a recebe (isso é a Task 12); a mudança de assinatura de `Shell::new` fica para lá.
- Esperas dos testes: `cx.condition` para estados; `until` (ticks de 10 ms reais) para servidor/cofre; o teste da resposta atrasada espera 600 ms fixos depois de confirmar que o `/token` saiu (atraso do servidor 300 ms) — folga de 300 ms sob carga normal; os testes de device dependem do `interval: 1` do roteiro do servidor. Suíte de sessão inteira ~1,5 s.
- O `notice()` de `SignedOut` lê o aviso do próprio estado; o aviso de cofre do `SignedIn` vive no campo separado (o enum é exatamente o do contrato, sem campo a mais).

## Correção da revisão final

**Commits:** `158c2b1 fix(app): cofre serializado por geração` · `aa7914c fix(app): settings.json privado e limpeza`

### IMPORTANT — corrida TOCTOU cofre × geração

- **A corrida (reproduzida em RED):** a conferência de geração e a escrita não eram serializadas — `persist_closure`/`establish` conferiam `live == era` e só então largavam o `spawn_blocking` de gravação (o cofre pode demorar 30 s); um `sign_out` no meio apagava, a gravação em voo terminava DEPOIS e o grant voltava ao cofre: no próximo início o app restaurava uma sessão da qual o usuário saiu.
- **A correção:** uma ÚNICA trava (`vault_lock: Arc<tokio::sync::Mutex<()>>` na entidade, clonada em todo caminho que escreve via `FlowCtx`) serializa TODA mutação do cofre — `vault_save` (login), a gravação do refresh (`persist_closure`) e `vault_delete` (sign_out, restore-rejeitado, restore-inválido) — e a conferência da geração acontece DENTRO da trava, imediatamente antes do `spawn_blocking`, com o guarda seguro através do `.await`. Quem chega atrasado a um apagamento vê a geração nova e não escreve (`Stale`); quem chega antes, escreve e o apagamento seguinte passa por cima. Nenhuma gravação atrasada sobrevive a um logout. Leitura (`vault_load`) continua fora da trava (não cria ordem de escrita).
- **Teste `late_vault_save_after_sign_out_is_dropped`** (RED antes, GREEN depois): um cofre com portão cuja gravação trava até o teste soltar; o login PKCE dispara a gravação e ela fica em pleno voo; `sign_out` → `SignedOut` na hora; um tique deixa o fluxo do logout chegar ao cofre (sem a trava o apagamento termina EM BAIXO da gravação; com a trava ele espera na fila); o teste solta a gravação, espera ela terminar e então exige o apagamento concluído com o cofre `None` e o estado `SignedOut`. Sem a trava a asserção falhava ("a gravação atrasada não pode ressuscitar o login apagado"); com a trava, passa. Os 10 testes anteriores seguem verdes (3 execuções seguidas estáveis).
- **Verificação:** `nix develop -c scripts/check.sh` → 0; clippy `--all-targets -D warnings` limpo; fumaço headless `timeout 8` → 124.

### MINOR — settings.rs

- `Settings::save` agora grava com `desktop_platform::fs::write_private` (0600 no Unix) em vez de `write_atomic` (0644): o arquivo pode carregar `tidal_client_secret`. O `roundtrip_save_load` passou a conferir o modo `0o600` (Unix).
- Removido o `#[allow(dead_code)]` + comentário velho de `Settings::client_ids` — a tela de login da Task 12 tornou o caminho alcançável do `main` e o clippy confirmou (`-D warnings` limpo sem ele). Ficou só o allow pontual de `Settings::save`, cujo comentário ("tela de configurações em fase futura") continua válido.

### Notas

- Dois commits atômicos, cada um verde sozinho (`cargo test -p tidalgpui` e clippy limpos em cada árvore); nada tocado em `crates/tidal`/`desktop-platform`; `Settings::load` no boot permanece como o orquestrador decidiu (leitura única antes da janela).
- A struct do enum `Outcome`/`FlowCtx` ganhou o campo `lock`; `FlowCtx::is_current` foi absorvido pelas conferências dentro da trava (as checagens externas redundantes saíram — a autoridade é a de dentro).
