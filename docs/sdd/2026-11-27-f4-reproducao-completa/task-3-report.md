# Task 3 (F4) — `engine`: sessão de fila e integridade — Report

**Status:** COMPLETE — commit `da4a0d3` (`feat(engine): sessão da fila com restauração`) direto na main, base `f4df1a7` (com os commits da T4 da outra agent — `dd657b6`, `5ec49a5` — entrando no meio; nenhum conflito, caixas disjuntas).

## 1. O que foi implementado

Regra 9 inteira no motor (o núcleo em memória de queue.md §158-169) + a janela de carregamento do §21-44 (começar a linha clicada antes do resto do contexto ser lido) + o alinhamento da fila com a política de hold do F2 (inacessível NÃO pula, §92-104/recon `failed`→`wait_for_network`).

### Produces (nomes vinculantes, todos presentes)

**`crates/engine/src/queue.rs` (+202/−9):**
- `pub fn follow_order(&mut self, order: &[usize], played: &[usize])` — porta do recon 377-415 com ÍNDICES no lugar das uris (uma duplicata é o seu índice — a ocorrência certa; um índice que o contexto novo não tem mais cai fora, como um uri desconhecido): as tocadas voltam ANTES da que toca (não replayam), o que a lista `order` diz que ainda vem segue atrás na ordem salva, o que nenhuma lista nomeia entra no fim; `pos` vira `|played|`, `recent_from = order.len()`, `next_round` descartado, `prepare_round`. Guardas como o original: sem shuffle, sem salvação ou sem a que toca liderando (`pos == Some(0)`).
- Accessores p/ a sessão: `order()`, `pos()`, `queued() -> Vec<Track>` (as verdadeiras, duplicatas mantidas — o `view` da UI filtra bloqueadas, r. 13), `is_partial()` (§21-44).
- Setters do restaurar: `set_context_uri(Option<String>)` ("Playing from" nomeia desde o Restore, antes do contexto chegar), `set_autoplay(bool)` (a sessão de rádio volta como estação), `resume_current(Track, Origin)` (a faixa da barra SEM contá-la como tocada de novo — ela retoma, não RE-joga; carrega a origem: fila manual na barra volta como fila manual).
- `Track`/`Origin`/`RepeatMode` ganham `Serialize/Deserialize` (entram no `queue.json` da Task 9).
- **Mudança documentada:** o reset `autoplay = false` SAiu de `Queue::load` e foi para o handler do `Command::Load` (o load novo da barra não é continuação de estação; o contexto de uma SESSÃO DE RÁDIO restaurada volta COM o autoplay — de outra forma a nota do load sujaria a memória por contexto da estação, um wart que o `context_loaded` do TidalFast tem).

**`crates/engine/src/player.rs` (+506/−55):**
- `pub struct EngineSnapshot { context_uri: String, order: Vec<usize>, pos: Option<usize>, queued: Vec<Track>, current: Option<(Track, Origin)>, shuffle: bool, repeat: RepeatMode, position_secs: Option<f64> }` (serde; `order` = a ordem EXATA de tocar inteira — as tocadas ANTES da que toca em `pos`). **O contexto NÃO mora no snapshot** (a lei fixa os campos): o app o busca de novo e entrega com `Place` — contrato documentado no doc do comando.
- `EngineHandle::snapshot() -> EngineSnapshot` — request-reply por `Msg::Snapshot` (a thread do motor sempre serve comandos: pausada estaciona em `recv`, tocando drena entre blocos); `position_secs` sai da palavra atômica. Pânica com mensagem clara se a thread morreu; nunca chamar de dentro dela.
- `Command::Restore(EngineSnapshot)` — a barra volta PAUSADA na posição salva (nada toca no começo do app), a fila manual com duplicatas (r. 2), shuffle/repeat, o nome do contexto desde já; `tidal:station:` infere o autoplay; rede fora segura a faixa (o resolve transitório holda PARADO na posição — o `Held` aparece na barra restaurada, regra 9: "fica no item tocando, na posição dele"). Um play que venha depois vence: `load`/`stop` derrubam o pendente (§104).
- `Command::Place { tracks, at }` — o contexto CHEGA: da sessão restaurada (carrega na LINHA salva `order[pos]` — a ocorrência certa; `follow_order` reconstitui a ordem exata em volta; a faixa da barra reassume via `resume_current`, nem um contexto mudado a troca) ou do load cedo (§21-44 abaixo). `at` ignorado na restauração (a linha salva vale); sem janela nem sessão, um resto atrasado não muda nada.
- **Janela de carga (§21-44):** um `Load` de UMA faixa com começo NOMEADO (`Start::Track`) marca `partial` (T1) e abre `LoadingWindow { steps, waiting }` — "the engine's partial window is `Start::Track` with `partial`" da lei. Next/Previous enquanto o contexto vem: o 1º passo não pode andar (a fila é a faixa só) → `wait_for_context` (silêncio: a faixa carregando sai, o stream fecha — a anterior NUNCA volta); os seguintes empilham (`step_while_loading`). Play/Space decide o alvo: a intenção viaja no `status` (o alvo nasce pausado/parcado). O FIM NATURAL da faixa carregando espera o contexto (vira passo +1; sem autoplay, sem `QueueEnded`) e o `Finished` dela ainda dispara na fronteira ouvida — desvio consciente do `stop_sink` do recon (melhor p/ play report da T5 e gapless). A exaustão da pré-carga também não pede rádio durante a janela (guarda no `maybe_preload`, recon 2246).
- `step_from(queue, blocked, from, steps)` — porta do `step` do recon (2671-2686): a fila manual primeiro (r. 3), Previous para na borda, `None` sai pelo fim → rádio.
- **A intenção de tocar viaja** (`begin_track_at(track, base_secs, play)` + `adopt_slot(slot, play)` + `advance_play`/`prev_track`): de um motor PAUSADO, o próximo também nasce pausado (paridade TidalFast: `start_track` com `self.playing`; necessária p/ a decisão do Play/Space e a barra restaurada). Comportamento novo: Next/Prev pausado continuam pausados.
- `PositionShared::set_secs` — a barra mostra a posição salva SEM som ainda (relógio de milissegundos na palavra; o primeiro PCM troca pela taxa de verdade). `Seek` sem taxa conhecida (restaurada parada) também mostra o alvo.

**Falha (o alinhamento da lei):** resolve `FetchError::Transient` → hold na MESMA faixa (a fila NÃO avança por cima; backoff 2 s dobrando, teto 15 s; posição mantida), `Permanent` → `Skipped` + avanço (blocked-like) — os dois caminhos pelo player, pinned.

## 2. Evidência de TDD (RED → GREEN)

- **Passo 1 (testes primeiro):** os 7 vinculantes escritos ANTES da implementação contra a superfície de tipos com corpos `todo!()` citando a regra (o padrão da T1/T2). RED real em runtime: **11 falhou / 76 ok** (`cargo test -p tidalgpui-engine`) — todos os novos nos `todo!()` ("regra 9: a barra volta pausada…", "§21-44 + regra 9: o contexto em volta…", "regra 9 + §67-77: reconstitui a ordem…") + um vermelho COMPORTAMENTAL honesto: `loading_song_end_waits_for_context` falhou na asserção "a exaustão não pede rádio enquanto o contexto vem" (o motor antigo pedia) — a §21-44 viva.
- **GREEN:** corpos implementados → 87/87 (+4 doc). Bugs do CAMINHO achados pelo vermelho/verde e corrigidos:
  - corrida `Held`→`QueueChanged`: o retrato com a faixa segurada vem DEPOIS do `Held` — `wait_for_view` no lugar de `last_view` (1 flake em paralelo);
  - spin do teste contra o relógio falso: avançar o backoff SEM esperar o `Held` seguinte tirava a thread do motor do ar — o padrão advance→`wait_for` da T1 é o correto (documentado no teste);
  - a pré-carga consome erros roteirizados do resolver EM SILÊNCIO (o peek resolve a próxima) — o teste de inacessível acompanha as tentativas que sobraram em vez de fixá-las (asserta consecutivas + ≥2, fila segurada em TODAS).
- **Estabilidade:** 22 execuções consecutivas verdes do `-p tidalgpui-engine -p tidalgpui` após as correções; `--test-threads=1` também verde (87).

## 3. Regra → pino (nomes vinculantes em negrito)

| Lei | Teste | Onde |
|---|---|---|
| r. 9 — restaura pausada na posição, ordem exata, fila manual c/ duplicatas; app não toca no início; retoma da posição | **restore_resumes_paused_with_exact_order** | player_tests (A/B: snapshot → Restore → Place → vista idêntica → Resume ≥ posição salva) |
| r. 9 — tocadas não replayam (follow_order, recon 377-415) | **played_not_replayed_after_restore** | queue.rs (tocadas antes em ordem, por vir na ordem salva, exaustão sem replay, Previous alcança) |
| r. 9 — play depois do Restore vence (§104) | **restore_then_play_takes_precedence** | player_tests (Place atrasado não muda nada; o novo contexto segue) |
| §21-44 — Next durante a carga aplica quando o contexto chega; anterior nunca re-toca; sem autoplay | **next_while_loading_applies_when_known** | player_tests |
| §34-44 — Play/Space decide a faixa carregando | play_during_load_decides_the_loading_song | player_tests (Pause na janela → alvo nasce pausado; Resume entrega) |
| §21-44 — o fim da faixa carregando espera o contexto | loading_song_end_waits_for_context | player_tests (sem NeedAutoplay/QueueEnded; passo do fim) |
| §21-44 — passos que se cancelam: a própria de novo | cancelled_steps_replay_the_loading_song | player_tests |
| r. 9 — inacessível NÃO pula (resolve Transient: fila fica, Held, posição, a PRÓPRIA volta) | **unreachable_holds_position_not_skips** | player_tests (vista segura em todas as tentativas; backoff; nada `Skipped`) |
| recusa definitiva pula pelo avanço (blocked-like) | **permanent_resolve_failure_skips_to_next** | player_tests (`Skipped` + fila anda por cima + só as boas tocam) |
| r. 9 — origem viaja (fila manual na barra) | restore_brings_back_a_queued_bar_song | player_tests (`current=(9, Queued)`; Previous alcança a do contexto antes) |
| r. 9 — autoplay levado (sessão de rádio = estação) | station_session_restores_as_autoplay | player_tests (`recent_plays.json` sem a estação em `contexts` — o flag valeu no load) |

O pino T1 `resolver_permanent_skips_to_next` ficou (doc-nota apontando para o nome vinculante T3); o T1 `resolver_transient_holds_the_load` idem — os novos são os vinculantes com as afirmações de FILA (posição segurada).

## 4. Verificação

- `nix develop -c cargo test -p tidalgpui-engine -p tidalgpui` → **ok: 87 + 4 (engine), 82 (app); 0 falhas.**
- `nix develop -c bash scripts/check.sh` → **exit 0** (fmt --all --check; clippy --workspace --all-targets -D warnings; cargo test --workspace inteiro verde) — rodado também NA ÁRVORE COMBINADA com os commits da T4 da outra agent (tidal/model/app-isrc): 16 + 170 + 82 + 87 + 4, 0 falhas.
- 22 execuções da suíte engine+app sem flakes.

## 5. Arquivos

- Modificados: `crates/engine/src/queue.rs`, `crates/engine/src/player.rs`, `crates/engine/src/player_tests.rs`. **`crates/app` NÃO precisou de nada** (comandos novos são aditivos; `start_engine` não mudou de assinatura) — o `fix(app):` do passo 5 não se aplica; commit único `feat(engine):`.

## 6. Auto-revisão (decisões que revisar com olhos frescos)

1. **`Command::Place` é o contrato novo** (não estava na lista de interfaces do plano): a sessão restaurada e o load cedo PRECISAM de um comando "o contexto chegou" — `queue.place` existia sem caller (T1 anotou) e o snapshot da lei não carrega contexto. `at` (linha clicada) serve à janela; a restauração deriva a linha do próprio snapshot (`order[pos]`).
2. **Janela = load nomeado de 1 faixa** (a lei): um single de verdade tocado por `Start::Track` também abre a janela — o app completa com `Place` (até o single). Hoje inalcançável: o app só manda `Start::Beginning` (contexto completo). A regra e o custo estão no doc do `Command::Load`; a ligação chega com T9/T10/T12.
3. **O fim natural na janela mantém o stream + o `Finished`** (o recon faz `stop_sink`): a fronteira ouvida dispara e o alvo reaproveita a saída (gapless). Se a T5 (play report) quiser o stop, ele vem — testado.
4. **Autoplay inferido do uri `tidal:station:`** (a lei não dá campo): a sessão de rádio volta como estação; pinned pelo efeito na memória (estação fora de `contexts`). Se um dia um contexto não-estação quiser autoplay, o campo entra no snapshot.
5. **Restore com resolve PERMANENTE antes do `Place`** (a faixa salva não existe mais e o contexto ainda não veio): `Skipped` → avanço → sem contexto → semente → `NeedAutoplay` + `QueueEnded`. O "pula para a próxima do contexto" da r. 9 precisa do contexto — a Task 9 que ordenar `Place` antes de decretar. Edge documentado no doc de `Command::Restore`.
6. **`snapshot()` bloqueia** até a thread responder (e pânica se ela morreu): o caminho da Task 9 é o quit — ok. Alternativa futura: publicar o retrato em toda mutação.
7. **`used.get(index)…unwrap_or(true)` em `take_saved`**: dupla guarda (índice fora do contexto mudado) — `slot_of` já implica válido; fica barato.
8. Next/Prev de um motor pausado agora mantêm o alvo pausado (paridade TidalFast) — mudança de comportamento da F2 documentada no doc de `advance_play`; nenhum teste antigo pinava o contrário.

## 7. Preocupações

- A pré-carga resolve a próxima faixa silenciosamente (peek) e come erros roteirizados — o teste de inacessível documentou; nada de produção afetado.
- O `follow_order` guarda `pos == Some(0)` como o recon: uma sessão embaralhada com NADA tocado (`pos == 0`, hint vazio) reconstrói com um shuffle NOVO — paridade do original, anotado.
- O `EngineSnapshot.order` aponta índices do contexto COMO O MOTOR VIU: se a playlist mudou entre sessões, `follow_order` degrada (os índices caem onde caírem — sem pânico, sem replay) e `restored_context` mantém a faixa da barra; "a faixa que o TIDAL não tem mais é pulada" fica para o fluxo da Task 9 (que tem o contexto novo em mãos).
