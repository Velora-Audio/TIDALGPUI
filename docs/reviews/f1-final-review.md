> Origem: `/tmp/opencode/f1-final-review.md` — sessão `ses_de6e9a132ffeXOkoje0yXYPY8P` "Recriar TidalFast em GPUI-KIT com Rust" (orquestrador), escrito em 2026-11-26. Cópia integral; o original permanece em /tmp (volátil).
> Revisão final (épico) do fechamento da fase F1 (conta e catálogo), contra o plano `../superpowers/plans/2026-11-26-f1-conta-catalogo.md` e o ledger.

# F1 — revisão final cruzada ("Conta e catálogo")

Escopo: `git diff a6d5e72..HEAD` (cb12874 → 5613507), lido estaticamente contra
`docs/superpowers/specs/2026-11-26-tidalgpui-design.md`,
`docs/superpowers/plans/2026-11-26-f1-conta-catalogo.md` e `docs/superpowers/ledger.md`.

## Veredito por área

| Área | Veredito |
|---|---|
| 1. Disciplina de segredos (whole phase) | **OK** — ver nota abaixo |
| 2. Contrato de UI otimista / guardas de geração | **findings** — 1 IMPORTANT (TOCTOU no cofre) |
| 3. Conformidade de arquitetura | **OK** com 1 MINOR (I/O de disco na thread da UI no startup) |
| 4. Consistência entre módulos | **OK** |
| 5. Qualidade dos testes (Review Focus) | **OK** — os 5 cenários têm testes reais que falhariam na regressão |
| 6. Leftovers | **findings** — 2 MINOR (allow Morto, write_private morto) |
| 7. Docs vs código | **findings** — 1 MINOR (plano desatualizado sobre `has_more`) |

### Segredos — detalhes conferidos
`TidalGrant`, `TokenResponse`, `TokenUser`, `PkceLogin` (verifier privado),
`DeviceCode` (device_code privado), `ClientConfig`, `ClientIds`, `Settings`,
`ProxyConfig`, `Session`, `StoredGrant`, `FlowCtx`, `Outcome`, `MemoryStore`,
`ScriptedResponse`, `RecordedRequest` — todos sem `Debug` derivado ou com `Debug`
manual que esconde o valor (`"<set>"`, `finish_non_exhaustive`, só nomes de
cabeçalho/`body_len`). Erros (`AuthError`, `ApiError`, `SecretError`) carregam só
classificações e mensagens fixas; todo `reqwest::Error` passa por
`without_url()` (auth/mod.rs:43, auth/device.rs:98, http.rs:108,133, api.rs:105,122);
o log da API emite só método + caminho sem query + status + ms (api.rs:127-130).
Testes negativas existem (`client_config_debug_hides_ids`,
`device_start_omits_secret` + assert no Debug, `debug_hides_bodies_header_values_and_query`,
`proxy_debug_hides_the_password`, `debug_hides_client_secret`,
`error_messages_carry_no_secrets`). Nenhum vazamento encontrado.

### Testes — cobertura dos Review Focus do plano
1. rajada de 401 → `a_burst_of_401s_costs_one_refresh` (api.rs:526, 1 POST /token, 10×200) ✓
2. 429 em série → `rate_limit_waits_retry_after_then_gives_up` + `retry_after_has_a_thirty_second_cap` + `a_cooldown_armed_by_one_request_is_waited_by_the_others` ✓
3. refresh `invalid_grant` / ocupado → `refresh_invalid_grant_is_rejected`, `refresh_busy_keeps_grant`, `restore_rejected_grant_signs_out_and_deletes` ✓
4. cofre indisponível → `sign_in_without_keyring_keeps_session_in_memory` (notice `VAULT_SAVE_NOTICE`, nada em arquivo) ✓
5. resposta tardia após cancel → `late_sign_in_after_cancel_is_dropped` (estado fica `SignedOut`, cofre vazio, nenhum GET) ✓ — mas cobre só o lado da entidade; o lado do cofre tem o TOCTOU do finding 1

Nenhum teste "sempre verdadeiro" encontrado; fixtures conferem com os DTOs
(campos concretas assertions em track/album/playlist/mix/search/account).

## Findings

### IMPORTANT

**1. Escrita/apagamento no cofre não é atômico com o guarda de geração (TOCTOU) — resposta atrasada pode ressuscitar a sessão no cofre.**
- `crates/app/src/session.rs:705-717` (`persist_closure`: confere `live == era` e *depois* faz `spawn_blocking(store.save)`), `:610-615` (`establish`: confere `is_current()` e depois `vault_save`), `:528-531` (`sign_out`: confere `live == era` e depois `vault_delete`), `:595-597` e `:655-658` (deletes no restore/erro).
- Por quê importa: o check de geração acontece **fora** de qualquer serialização com a mutação do cofre. Um refresh cujo `persist` passa no check e está no meio do `spawn_blocking` (keyring leva até 30 s) quando o usuário dá `sign_out` pode gravar o grant **depois** do `vault_delete` do sign_out — o próximo launch restaura sozinho uma sessão da qual o usuário fez logout. O mesmo vale para `cancel` durante o `vault_save` inicial de um login (janela entre o check em `:611` e o fim do save): o grant de um login cancelado fica no cofre. Isso viola o Review Focus 5 ("resposta atrasada nunca pode mutar o cofre") no lado do vault — o teste `late_sign_in_after_cancel_is_dropped` cobre só o lado da entidade porque o MemoryStore grava instantaneamente.
- Correção sugerida: serializar todas as mutações do cofre (save do persist, save do establish, delete do sign_out/restore/erro) num único `tokio::sync::Mutex` e reler `live_generation` **dentro** da seção crítica, imediatamente antes do save/delete.

### MINOR

**2. `write_private` é código morto e `settings.json` (que pode ter `tidal_client_secret`) é gravado com `write_atomic` (permissão do umask, ex. 0644).**
- `crates/desktop-platform/src/fs.rs:18` (só definida e testada; grep não acha chamador) vs `crates/app/src/settings.rs:154-159` (`Settings::save` → `write_atomic`).
- Por quê importa: a fase inteira é sobre disciplina de segredos; o arquivo de configurações guarda a credencial do cliente TIDAL quando o usuário a define, e `write_private` (0o600) foi criada exatamente para isso na T1.
- Correção: `Settings::save` chama `write_private` no lugar de `write_atomic`.

**3. `#[allow(dead_code)]` obsoleto em `Settings::client_ids` + comentário falso.**
- `crates/app/src/settings.rs:164-166`: o comentário fala de um `#![allow(dead_code)]` em `session.rs` que não existe, e diz que a função "ainda não tem chamador" — mas `session.rs:303,410,448` chama `settings.client_ids()` nos três fluxos de login.
- Correção: remover o `#[allow(dead_code)]` e o comentário.

**4. I/O de disco bloqueante na thread da UI no startup.**
- `crates/app/src/main.rs:46` chama `Settings::load` (que faz `fs::read`, settings.rs:120) dentro do closure da aplicação, na thread da UI — anti-objetivo do design ("trabalho bloqueante na thread da UI"); os outros acessos a disco/cofre na fase foram corretamente para `spawn_blocking` (session.rs:717,736,766,779).
- Impacto baixo (arquivo pequeno, antes de abrir a janela), por isso MINOR.
- Correção: carregar as configurações antes de `application().run(...)` ou via `runtime().spawn(...).await` dentro de um `cx.spawn` inicial.

**5. Drift plano vs código: `has_more` no plano ainda é por contagem de itens.**
- `docs/superpowers/plans/2026-11-26-f1-conta-catalogo.md:95` diz `offset + items.len() < total`; o código (após o fix 56144da, endossado no ledger T8) usa a janela `offset + limit < total` (`crates/model/src/page.rs:27-29`), Deliberadamente — vídeo filtrado não pode fazer a paginação pular páginas.
- Correção: atualizar a linha do plano (ou anotar a emenda T8) para não deixar o critério de aceitação contradizendo o código.

## Veredito final

**F1 precisa de correções: finding 1 (TOCTOU cofre × geração em session.rs) antes de fechar o épico; findings 2–5 são MINOR para a próxima fase.**
