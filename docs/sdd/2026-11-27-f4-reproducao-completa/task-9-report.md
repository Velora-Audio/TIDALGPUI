# Task 9 (F4) — `app`: persistência da sessão de fila — Report

**Status:** COMPLETE — commit `98a73a8` (`feat(app): sessão de fila persistida`) direto na main, base `113c151` (dois commits de ledger docs de outra sessão entraram no meio — `5cc338f`, `976aa1b` — sem conflito: disjuntos).

## 1. O que foi implementado

Regra 9 no app: o que fecha o app fica em disco **por conta** e volta pausado no começo seguinte; nada toca até o Play; a faixa salva que o TIDAL não tem mais cede à próxima do contexto; rede fora segura na posição (política F2/T3 do motor — nada a fazer, documentado); logout apaga.

### Produces (nomes vinculantes, todos presentes)

**`crates/app/src/queue_session.rs` (novo):**
- `Saved { snapshot: EngineSnapshot, volume: f32, now_playing_open: bool }` — o envelope de dados, serde.
- O arquivo da conta: `state/queue/<hex(id)>.json` no envelope do cache de conta (`Cache<T>` = `{version, account_id, data}`, `account_cache::VERSION`) — `account_cache::hex_account_id` virou `pub(crate)` e é REUSADO (o mesmo nome de arquivo que o cache de conta).
- `read` confere versão + dono no envelope (a sessão de outra conta é `None`); `write` é atômico (`desktop_platform::fs::write_atomic`, mkdir do pai); `purge` apaga (ausente = trabalho feito).

**`crates/app/src/player.rs` (+350/−8) — a orquestração inteira:**
- **Salvar no quit**: `on_app_quit` → `save_queue_session()` — o retrato do motor (`EngineHandle::snapshot()` — o `#[allow(dead_code)]` da Task 3 achou o caller) + o volume + o now playing, gravado SINCRONO no quit (a thread do motor está viva durante o hook; a escrita é ~1 ms).
- **Debounce de 3 s**: todo evento do motor (`apply`) → `schedule_queue_save` — a tarefa do timer (3 s, executor do GPUI) substitui a anterior, que é CANCELADA no drop: uma gravação por janela de silêncio, nunca por evento. `QUEUE_SAVE_DEBOUNCE` = 3 s, `pub(crate)` (os testes avançam o relógio).
- **Restaurar depois do SignedIn**: `session_changed` na TROCA de conta → `restore_queue_session`: lê o arquivo da conta, o volume salvo volta antes do retrato (`SetVolume`), a barra mostra a faixa salva PAUSADA na posição (`PlayerState::Playing { paused: true, position_secs: salva }` + meta p/ título/artista) e manda `Command::Restore`. **O app NÃO toca nada no restore** — o motor restaura parado (contrato da T3); o Play retoma da posição salva.
- **O contexto volta com `Place`**: o uri `list:<ids>` do retrato é refeito do catálogo (`fetch_context` — os ids em ordem, a faixa que 404a fica FORA) e chega como `Command::Place { tracks, at: None }` — o `restored_context` do motor reconstitui a ordem exata em volta da faixa da barra (`follow_order`).
- **Faixa salva morta → a próxima do contexto** (`remap_snapshot`): a ordem salva remapeia para o contexto VIVO (linha antiga → índice novo = vivas antes dela); a faixa da barra morta cede à PRÓXIMA viva da ordem salva, pausada no começo (a posição da morta não a acompanha); a viva fica com a posição. O retrato remapeado volta como `Restore` ANTES do `Place` (a Task-3 apontou exatamente esta ordenação: "a Task 9 que ordenar Place antes de decretar").
- **Rede fora segura** (nada a fazer — documentado): o resolve transitório (Network/5xx/429) holda a faixa na posição com backoff; e, na RESTAURAÇÃO, o `fetch_context` que não traz NADA (offline) deixa o retrato como o `Restore` o pôs.
- **Janela da restauração no resolve** (`TidalResolver.restoring: Arc<AtomicBool>`): do `Restore` até o `Place` (ou a falha do fetch), uma recusa DEFINITIVA do catálogo (404) vira `Transient` — o motor SEGURA a faixa em vez de pular para uma fila sem contexto; o retry (2 s) decide com o contexto no lugar. Sem isso, a faixa morta decré o pulo DENTRO do processamento do `Restore` (o resolve é síncromo na thread do motor, antes de qualquer `Place` enfileirado) e a sessão morria em `QueueEnded`.
- Sem dir de state (testes antigos): nada é gravado nem restaurado — o campo existe, os caminhos caem fora cedo.

## 2. Evidência de TDD (RED → GREEN)

- **Passo 1 (testes primeiro):** os 5 vinculantes escritos contra a superfície nova (`queue_session::file/read/write/purge`, `Player::with_parts_in`, `QUEUE_SAVE_DEBOUNCE`) — o módulo de I/O compilou de cara (o envelope é o do F3) e os testes de INTEGRAÇÃO (player + sessão + servidor local + dir temporário) foram os que viraram vermelho de verdade: o `missing_saved_track_skips_to_context_next` falhou 2× no caminho — primeiro no setup (o `fs::write` direto sem o mkdir do pai → virou `queue_session::write`), depois no COMPORTAMENTO (a faixa morta decré o pulo antes do `Place` → `QueueEnded`; os scripts do playbackinfo das vivas faltavam) — o vermelho achou exatamente a lacuna que a Task-3 deixou anotada e o `remap_snapshot` + a janela do resolve nasceram dela.
- **GREEN:** 5/5 no `cargo test -p tidalgpui queue_session`; a suíte do app inteira: **123 ok** (118 antes + 5).
- **Estabilidade:** 5 execuções consecutivas de `-p tidalgpui` verde (0 flakes).

## 3. Regra → pino (nomes vinculantes em negrito)

| Lei | Teste | Onde |
|---|---|---|
| r. 9 — fecha o app, a fila fica; restaura PAUSADA na posição salva; ordem exata; o Play retoma da posição; começar o app NÃO toca nada | **quit_and_restore_paused_at_position** | queue_session/tests (A→B: play → pause em >0.3 s → quit → o arquivo existe → player novo: paused, id, posição ±0.5 s, 0 frames; o Play retoma ≥ posição salva) |
| r. 9 — a faixa salva que o TIDAL não tem mais é pulada para a próxima do contexto; nada toca na restauração | **missing_saved_track_skips_to_context_next** | queue_session/tests (o snapshot à mão nomina X morto + Y/Z vivos; a barra cai em Y pausada, 0 frames, o Play toca) |
| r. 9 — logout apaga a sessão de fila | **signout_clears_queue_session** | queue_session/tests (o arquivo some depois do `sign_out`; o playback para) |
| r. 9 — debounce: uma gravação por janela de silêncio, não por evento | **save_debounced_after_track_change** | queue_session/tests (relógio falso: metade da janela → NADA no disco; a janela fecha → 1 gravação com o retrato do fim) |
| r. 9 — per-conta: o arquivo de A nunca volta para B | **per_account_files_do_not_leak** | queue_session/tests (o envelope confere o dono; arquivos distintos por id; o purge só derruba o da conta) |

## 4. Verificação

- `nix develop -c cargo test -p tidalgpui` → **ok: 123; 0 falhas** (5× consecutivas).
- `nix develop -c bash scripts/check.sh` → **exit 0** (fmt --all --check; clippy --workspace --all-targets -D warnings; cargo test --workspace inteiro — 14 suítes, 0 falhas).
- Fumaça `timeout 8 nix develop -c cargo run -p tidalgpui` → **124** (o app vive os 8 s; os 241 ERROR no log são o gpui asset-cache sem HTTP client do ambiente, pré-existentes).

## 5. Arquivos

- **Novos:** `crates/app/src/queue_session.rs`, `crates/app/src/queue_session/tests.rs`.
- **Modificados:** `crates/app/src/player.rs` (a orquestração + a janela do resolve + o seam `with_parts_in`), `crates/app/src/account_cache.rs` (`hex_account_id` → `pub(crate)`), `crates/app/src/main.rs` (`mod queue_session;`).

## 6. Auto-revisão (decisões que revisar com olhos frescos)

1. **A janela da restauração é um hack no resolver com contrato honesto**: durante o Restore→Place, um 404 do catálogo é mentido como `Transient` para o motor SEGURAR (o pulo sairia para uma fila vazia — a Task-3 deixou isto anotado como dever da T9). O retry decide com o contexto no lugar. Custo: até 2 s de hold numa faixa morta restaurada; se o `Place` nunca chegar (offline), o hold continua — que é a política certa offline de qualquer forma.
2. **`remap_snapshot` reescreve o retrato quando a faixa da barra morreu** (cede à próxima viva, posição 0): a posição da morta NÃO acompanha a próxima (a lei não diz para onde a posição vai; começar do zero é o honesto). O retrato remapeado vai como um SEGUNDO `Restore` antes do `Place` — o motor aceita re-Restore (as pendências antigas caem fora, doc do comando).
3. **O `save_queue_session` SINCRONO no quit** (na thread da UI): o retrato bloqueia até a thread do motor responder (ela sempre serve — T3) e a escrita é ~1 ms; o app está morrendo, então nada de tarefa em voo. O DEBOUNCED também corre na thread da UI (a tarefa do timer do executor): uma gravação por troca de faixa+3 s — se isto um dia aparecer no perfil, o caminho sai para `spawn_blocking`.
4. **`now_playing_open` existe no envelope e vale `false`** — o painel é a Task 11, que passa a alimentar o campo (e o restore dele). O envelope já está estável para ela.
5. **Contextos que não são `list:`** (playlist/álbum/estação, quando as páginas passarem a nomear) NÃO viram ids aqui: a sessão restaura parcial (a barra + a fila manual certas, a ordem espera o contexto da página — o `Place` atrasado do motor cobre).
6. **A troca de conta purga o arquivo da conta que saiu** (Some(A)→Some(B) também purga o de A): o logout do TIDAL passa por `SignedOut`, então Some→Some não acontece no fluxo normal; o purge no caso é o conservador certo (a fila é privada da conta).
7. **O `queue_save: Option<Task<()>>` depende do cancelamento no drop** do Task do GPUI (o padrão de reagenda). Verificado pelo teste de debounce (metade da janela → nada no disco).
8. **O volume do restore**: só manda `SetVolume` se difere do 1.0 de nascença (evita um comando à toa); a barra lê `self.volume`.

## 7. Preocupações

- O `snapshot()` bloqueia a thread da UI por até um bloco de áudio (a thread do motor drena entre writes) — no quit e a cada janela de debounce. Em produção ( blocos de ~100 ms) é imperceptível; se o perfil discordar, o caminho inteiro (retrato + write) desce para `spawn_blocking` sem mudar a forma.
- O `fetch_context` refaz o catálogo SEQUENCIALMENTE (um `api.track` por id, na ordem do uri — a ordem é o contrato do remapeamento). Para contextos grandes (100 faixas) são 100 pedidos na largada; o app de hoje só produz contextos da lista pedida (curta). Quando as páginas nomearem contextos grandes, o caminho passa a vir do cache de página (o F6/T10) em vez do catálogo.
- A faixa morta custa um ciclo de hold (2 s) na largada online — o preço de garantir que o pulo vê o contexto. Alternativa (o app decidir o pulo ANTES do Restore, sem cycle) exigiria mudar o contrato do motor (T3) — não vale.
