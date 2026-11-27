# Task 2 (F4) — `engine`: shuffle, dedupe, recentes e autoplay — Report

**Status:** COMPLETE — commits `4d33d23` (`feat(engine): shuffle com memória de recentes`) e `928427d` (`feat(engine): autoplay por estação`) direto na main, base `9995b40`.

## 1. O que foi implementado

O lado probabilístico da fila, portado linha a linha do `labs/TidalFast/src/tidal_engine/{dedupe.rs,recent.rs}` + as partes de shuffle do `queue.rs` (recon §1), para os nossos tipos (`Track { id, title, artist, duration_secs, isrc, artist_ids }`).

### Produces (nomes vinculantes, todos presentes)

**`crates/engine/src/dedupe.rs` (novo, 173 linhas):**
- `Dedupe { ids, isrcs, versions }` — `admit(&Track) -> bool`: uma gravação por vez — por id; senão ISRC; senão título normalizado + primeiro artista com duração a menos de `SAME_LENGTH_MS = 2_000` (queue.md §67-71). A chave de versão (`normalised`: palavras minúsculas, etiquetas `(…)`/`[…]` `explicit|clean|edited|… version` fora) é guardada TAMBÉM para faixas com ISRC, para uma versão sem ISRC casar com a que tem.
- Adaptação documentada: a janela vale sobre `duration_secs` (a nossa faixa guarda segundos; o TidalFast compara ms). `isrc_key` põe ISRCs em maiúsculas nas comparações (aqui e no `Recent`) — o TidalFast confia no upstream; nós normalizamos na borda.

**`crates/engine/src/recent.rs` (novo, 298 linhas):**
- `PER_CONTEXT = 200`, `ALL = 200`, `AUTOPLAY_WINDOW = 100`, `CONTEXTS = 40`, `DEBOUNCE = 3 s`.
- `Recent::at(path)` / `Recent::default()` (só RAM): `note(context, track)` (por contexto ≤ 200, cada faixa uma vez, ≤ 40 contextos MRU; total ≤ 200; debounced 3 s em thread própria — **nada de I/O no caminho do áudio**), `in_context(context, count) -> Avoid`, `overall(count) -> Avoid`, `flush()` (fim de sessão).
- Arquivo `recent_plays.json`: `Entry { u: id, i: isrc }` — **ids+ISRCs só**; lido UMA vez (na primeira necessidade — o começo do app é o primeiro load); danificado/ausente → memória nova; gravado atomicamente (`.part` + `rename`, porta do `write_atomically`); falha de gravação é melhor-esforço (nunca derruba a RAM; o engine segue sem `log` — escolha documentada).
- `Avoid { ids, isrcs }` com `hit(&Track)` — duas buscas em hash.

**`crates/engine/src/queue.rs` (módulo, +737/+158 nas duas fatias):**
- `seen: Dedupe` real (o stub por id da T1 saiu); campos novos: `autoplay`, `avoid`, `recent_from`, `next_round: Option<Vec<usize>>`, `recent: Recent`.
- `play_order(first)`: sem shuffle = identidade (duplicatas mantidas — §39-41); com shuffle = cada gravação uma vez, `first` lidera, recentes por último (entre si embaralhadas), janela `min(PER_CONTEXT, ceil(n/2)).max(1)`.
- `extend_context`: Fisher-Yates **inside-out** — cada faixa nova toma lugar aleatório entre as NÃO tocadas (uniforme preservado, trabalho = tamanho da página), dedupe por gravação através das junções, recentes na região do fim (`recent_from` anda junto); estação não recebe página; `next_round` descartado.
- `prepare_round`/`reshuffled`: `NO_REPEAT_WINDOW = 50` (≤ metade) — a rodada nova é feita quando a última faixa desta começa (o que pré-carrega é o que toca); `advance`/`peek`/`view` consistentes (peek==advance pinnado; o painel lista a rodada que VAI tocar).
- `advance` na volta embaralhada: troca pela rodada preparada (ou `reshuffled`), `recent_from` recalculado; `previous`/`set_shuffle`/`set_repeat`/`skip_context`/`place` chamam `prepare_round` (e `skip_context` ajusta `recent_from`; a volta conta depois das demais, exceto com rodada preparada).
- Autoplay: `continue_with(tracks, station: Option<String>, blocked) -> bool` — a estação vira o `context_uri`, `autoplay = true`, ordem reta, `pos = None` (fila manual continua na frente — r. 2); `autoplay_fresh(tracks, blocked)` exclui as últimas 100 globais, bloqueadas (r. 13), duplicadas (dedupe) e a atual; `seed()`/`seed_back(n)` (a última alcançada, ou n antes, para o retry do app); `is_autoplay()`; `place` recusa estação; `begin` nota no contexto só quem veio do contexto não-estação.
- `remember_in(PathBuf)`/`flush_recent()`/`ahead()`.

**`crates/engine/src/player.rs`:**
- **Costura do dir de state (escolha documentada no doc comment de `start_engine`):** `start_engine(factory, fetch, resolver, on_event, state_dir: Option<PathBuf>)` — um `Option<PathBuf>` em vez de um trait `RecentStore`: a memória é um detalhe do engine (o `Recent` já cuida do debounce, da gravação atômica e da thread própria), o app só diz ONDE ela mora; `None` nos testes = só RAM, sem arquivo nem thread. O `Engine::new` faz `queue.remember_in(dir.join("recent_plays.json"))`; o **shutdown** grava a memória sem esperar o debounce.
- `Event::NeedAutoplay { seed: Track }` + `Command::ContinueWith { tracks, station_uri: Option<String> }` (o `Option` segue o `continue_with` do TidalFast — `None` mantém o contexto que exauriu).
- `ask_autoplay()`: pedido **uma vez por exaustão** (`need_autoplay_asked`, reset ao começar faixa nova): a **pré-carga pergunta ANTES do fim** (`maybe_preload` via `peek`) para a resposta entrar gapless; o fim de fato (`advance_play`/`on_ring_drained`) não repete. Sem semente (nada tocou), só encerra como antes.
- `ContinueWith`: com a faixa que exauriu ainda tocando, a estação só entra na ordem (o fim natural pega a primeira — a pré-carga mira nela); com a fila já encerrada, `advance_play` religa do Idle.

**`crates/app` (mínimo, documentado):** `Player::new` ganha `state_dir: Option<PathBuf>` (main.rs passa `dirs.state` do desktop-platform; `with_parts` dos testes passa `None`); `Event::NeedAutoplay` chega ao `apply` e é **ignorado por ora**, com comentário citando a ligação que falta (`tracks/{id}/radio` — crate `tidal`, Task 4 — e o `Command::ContinueWith` com as faixas da estação). Sem resposta, a fila encerra exatamente como na F2 — sem regressão.

### Regra → pino

| queue.md | Teste | Onde |
|---|---|---|
| §67-71 (uma gravação por vez) | **shuffle_plays_each_once** | queue.rs (id dup + ISRC dup + explicit/clean numa rodada inteira) |
| §67-71 (páginas juntas dedupem) | **isrc_dedupe_across_merges** | queue.rs (8 sementes, 30 gravações em 3 páginas) |
| §69-70 (explicit/clean = uma) | **explicit_clean_same_recording** | queue.rs (+ `dedupe::the_same_recording_comes_once` unitário) |
| §74-75 (recentes no fim; não abrem) | **new_shuffle_avoids_recent** | queue.rs ((a) cauda da ordem, (b) 50 embaralhados sem abrir repetida, (c) páginas mantêm a cauda) |
| §71-73 (memória entre execuções) | **recent_persists_across_instances** + **plays_survive_a_restart_and_are_capped** | queue.rs / recent.rs (formato do arquivo: só `u`/`i`) |
| §75-76 (volta ≤50/≤metade; peek==advance) | **repeat_all_fresh_window** | queue.rs (12 sementes × 120 faixas) |
| §75-76 (contexto pequeno) | **small_context_never_repeats_immediately** | queue.rs (n = 2, 3, 6; 60 passos) |
| uniformidade (recon 1335-1383) | **shuffle_uniformity** | queue.rs (chi²: primeira/última posição 20×3000, limiar 60; página 19×3800, limiar 50) |
| rodada preparada no painel | **shuffled_round_wrap_lists_and_plays_the_next_round** | queue.rs (extra; porta do 1119) |
| §76-77 (autoplay filtra) | **autoplay_filters_blocked_and_recent** | queue.rs (últimas 100, bloqueadas por faixa E artista, duplicadas, a atual) |
| §76-77 (estação vira contexto) | **continue_with_becomes_station_context** | queue.rs (troca, autoplay=true, r. 2 na frente, `None` mantém, nada fresco não muda) |
| §76-77 (motor pede/consome) | **exhaustion_asks_autoplay_and_the_station_continues** + **continue_with_after_the_queue_ended_restarts_playback** + **state_dir_remember_recent_plays** | player_tests.rs (pedido único, gapless sem QueueEnded no meio; resposta atrasada religa do Idle; costura do dir de state) |

## 2. Evidência de TDD (RED → GREEN, duas fatias = dois commits verdes)

- **Fatia 1 (shuffle/dedupe/recentes):** `dedupe.rs`/`recent.rs` criados com a superfície de tipos e corpos `todo!()` citando as regras (o padrão da T1); `queue.rs` ganhou os 10 testes vinculantes da fatia (fila mantida como na T1: sem partição de recentes, sem intercalar, sem rodadas). RED real em runtime: `cargo test -p tidalgpui-engine` → **49 falhos / 22 ok** (panics `not yet implemented` nos stubs propagando pelo motor + asserções de partição/intercalar/rodada falhando).
  - **GREEN:** corpos implementados → 71/71. Ajustes de TESTE no caminho (não de semântica): os testes portados precisam de `set_shuffle(true)` ANTES do `load` (o `load` do TidalFast recebe `shuffle` como parâmetro; o nosso não — o modo é `Command::Shuffle`), o que a primeira versão dos testes esqueceu em 3 pontos (uniformidade, (a)/(b) do recentes, instâncias do restart) — falhas honestas do RED apontando erro meu de porta, não da implementação.
- **Fatia 2 (autoplay):** `continue_with`/`autoplay_fresh`/`seed`/`seed_back` como stubs `todo!()` + a ligação completa do player (`Event::NeedAutoplay`, `Command::ContinueWith`, `ask_autoplay`) + 4 testes novos. RED: **25 falhos / 51 ok** — inclusive testes antigos do motor (`queue_end_releases_output`, etc.) passando pelo novo caminho `ask_autoplay → seed()` ainda stub — provando que a ligação nova está viva.
  - **GREEN:** 76/76.
- Verificação final: `nix develop -c cargo test -p tidalgpui-engine -p tidalgpui` → **76+4 (engine), 82 (app); 0 falhas**; `nix develop -c bash scripts/check.sh` → **exit 0** (fmt, clippy `-D warnings` com `--all-targets`, `cargo test --workspace` inteiro verde — 14× `test result: ok`, 0 `FAILED`). Suite engine+app executada 6× consecutivamente verde (os testes de chi-quadrado e os de tempo do motor não tremem).

## 3. Arquivos

- Criados: `crates/engine/src/{dedupe.rs,recent.rs}`.
- Modificados (fatia 1): `crates/engine/src/queue.rs`, `player.rs`, `player_tests.rs`, `lib.rs`, `Cargo.toml` (serde/serde_json — já do workspace — e tempfile dev), `crates/app/src/{player.rs,main.rs}` (costura do dir de state), `Cargo.lock`.
- Modificados (fatia 2): `crates/engine/src/{queue.rs,player.rs,player_tests.rs}`, `crates/app/src/player.rs` (braço `NeedAutoplay` documentado).
- Commits: `4d33d23` (10 arquivos, +1267/−64), `928427d` (4 arquivos, +318/−2). Nenhuma dependência nova no workspace — apenas ligação das que existem (serde/serde_json/tempfile).

## 4. Auto-revisão

1. **peek ≠ advance num canto com bloqueios** (paridade TidalFast, assumida): com shuffle + Repeat all e TODAS as faixas após `pos` bloqueadas, `next_position` acha a volta no `order` mas `advance` reembaralha (`next_round` só existe quando `pos == len-1`) — o peek pode apontar outra faixa. O TidalFast tem a estrutura idêntica; portei sem desvio (regra da fase: a referência é a lei). Custo: 1ª faixa da volta diferente da pré-carregada nesse canto raro (bloqueios no fim de um repeat-all embaralhado).
2. **`Recent` lê o arquivo na primeira necessidade**, não literalmente "no startup" do processo (portado como está: o primeiro `load`/`note` do app É o startup) — documentado no módulo.
3. **Teste de recentes deixa fio de 3 s**: cada instância `after` de `recent_persists_across_instances` agenda o debounce; o teste acaba em ms e a thread acorda sozinha depois, podendo recriar o TempDir removido em `/tmp` (efêmero, sem efeito no repo; o TidalFast tem o mesmo padrão). Alternativa (flush por instância) quebraria a asserção de formato (o arquivo precisa conter o estado do `before`).
4. **`station_uri: Option<String>`** no `Command::ContinueWith` (o plano escreve `station_uri` se tipo) — segue o `continue_with(…, Option<String>)` do TidalFast; o app sempre manda `Some`.
5. **`set_autoplay` não existe** (o TidalFast tem, para carregar uma estação COMO contexto via LoadSpec) — nosso `Command::Load` não carrega estação; a Task 12 (página de rádio) pode precisar dele ou de `ContinueWith` no primeiro play de rádio. Ledgerar.
6. **O `Event::NeedAutoplay` não carrega `seed_back`** — o retry com sementes anteriores é política do app (que conhece o histórico); o motor expõe `seed_back` na fila para quando o app morar junto do modelo (Task 3/T12).
7. ISRC do app segue `None` até o catálogo trazer (anotado na T1); a dedupe cai em título+artista±2 s nesse meio-tempo — o motor está pronto.

## 5. Regras do queue.md: pinnadas agora vs. adiadas

- **§67-77 inteiro pinnado** (T2): uma gravação por vez (id/ISRC/título±2 s, explicit/clean), inclusive entre páginas e entre reinícios; últimas 200 por contexto / 200 no total em `recent_plays.json` (ids+ISRCs, debounce 3 s, atômico, danificado → novo); embaralhado novo não abre com recente e as põe por último; volta do Repeat all sem abrir com as últimas 50 (≤ metade); autoplay nunca traz de volta as últimas 100. Mais r. 13 no autoplay (bloqueadas de fora da estação) e r. 2 (fila manual antes da estação).
- Continuam da T1: regras 1-8/11/13 como pinnadas lá; **T3**: r. 9 (sessão/snapshot — `follow_order` é a T3), hold de rede fora não pula; **T4**: `tracks/{id}/radio` no crate `tidal` + a resposta do app ao `NeedAutoplay` (hoje ignorada, documentada); **T10/T12**: painel lendo `is_autoplay`/estação como "Playing from", página de rádio.

## 6. Preocupações

- O `NeedAutoplay` do app fica SEM resposta até a Task 4/12 — comportamento idêntico ao da F2 (fila encerra), sem regressão; o comentário no handler aponta a ligação.
- O app ainda manda `context_uri: "list:<ids>"` — a memória por contexto da T2 já funciona para esse contexto sintético (as 200 últimas de cada lista), mas só ganha valor real com contextos de verdade (playlist/álbum, tarefas posteriores da fase).
- `repeat_all_fresh_window`/`shuffle_uniformity` são estatísticos com limiares folgados (60/50, p≈1e-6) — 6 execuções verdes; uma semente ruim de `StdRng` não derruba (chi² médio de sorteio justo ~df ± √(2df)).
