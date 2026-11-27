# Task 10 (F4) — `app`: painel de fila — Report

**Status:** COMPLETE — main, base `1f91a37` (docs de outra sessão entraram no meio; sem conflito).

**Commits:**
- `8d378b2` `feat(engine): pular e remover linhas da fila` (seam do motor, verde sozinho)
- `ffb9460` `feat(app): painel de fila` (painel + History + barra, verde sozinho)

## 1. O que foi implementado

### Painel (`crates/app/src/shell/queue_panel.rs`, novo)

- Flutuante 334 px, 8 px da borda direita, raio 12, **opaco** (`QUEUE_PANEL = #171717ff` na paleta), de 4 px sob a top bar (56) a 20 px acima da player bar (88). A página recua `PAGE_RESERVE = 350` quando aberto (334 + 8 + vão de 8): nada fica coberto.
- Cabeçalho "Play queue" + X (fecha). O botão Queue da barra alterna; `Shell` observa o painel para reservar a coluna.
- **UMA** área de rolagem, na ordem: History (mais antigo primeiro, mais novo por último, opacidade 0.55) → "Playing from" + Clear (só com faixa tocando; sem contexto nomeável o cabeçalho aparece quando há o que limpar) → linha tocando (título no accent) → "Playing next" + lixeira → "Next up from <contexto>" (ou "Next up" numa lista `list:`). Linhas de 60 px, capa 44 px, raio 2.
- **QueueFollow**: ao abrir e a cada troca de faixa, `scroll_to_top_of_item` ancora "Playing from" no topo; a roda solta no evento (`on_scroll`) e um offset diferente do ancorado (barra de rolagem) também solta, até reabrir.
- **Clique numa linha de Next up**: pula PARA ela (regra 5); o segundo clique de um duplo é ignorado por janela de 400 ms (`PanelInteractions::next_up_clicked`), inclusive quando a linha já saiu e outra subiu.
- **X**: remove UMA ocorrência visível — *Playing next* ou *Next up* (regra 11). As ocorrências contam só o que o painel mostra (bloqueadas já omitidas pelo `QueueView`).
- **Arraste**: só linhas de *Playing next* são arrastáveis e só a seção é alvo; *Next up* nunca recebe drop. Soltar no fim (tira de 10 px) põe por último. Uma faixa vinda de fora (`QueueDrag { from: None }`) é aceita pelo botão Queue da barra quando *Playing next* está vazio (regra 10); não há fonte de arraste nas páginas nesta fase, só o alvo está pronto.
- **Clear/lixeira**: `Command::ClearQueue` — só a fila manual (regras 6/7).
- **"Playing from"/Next up nomeiam o contexto** e "Playing from" é link quando o URI vira rota (`tidal:album:`, `:playlist:`, `:mix:`, `:artist:`, `tidal:collection`/`*:collection` → Liked Songs). `list:` e `tidal:station:` são texto apenas ("Radio" na estação), como o brief manda.
- **History**: app-side no `Player` (`QueueHistory`), ≤100, mais antigo primeiro, persistido no envelope da sessão de fila (`Saved.history`, `#[serde(default)]` para arquivos da T9). A faixa que sai entra na troca; um Previous/History click que chega numa faixa do History corta a lista nela (sem duplicar); um contexto novo (todo `Load` de `play_ids` nesta fase) zera. Clicar uma linha do History recua a posição do MESMO contexto e o Next up segue a partir dela (`Command::ReplayHistory`), com `back` para a ocorrência certa de duplicatas.
- **Save as a playlist**: NÃO implementado — `create_playlist` não existe no crate `tidal` (só a edição de playlist existente, T8). O brief manda pular e anotar; nenhum endpoint sem teste foi adicionado. O cabeçalho fica com título + X.

### Seam do motor (commit `8d378b2`)

- `Queue::skip_to_next_up(id, occurrence, blocked)`: regra 5; drena as linhas acima, a clicada vira a tocando e as de baixo ficam; linhas da volta do Repeat all também pulam (a rodada nova começa na clicada e dá a volta inteira).
- `Queue::replay_history(id, back)`: recua `pos` para a ocorrência pedida do contexto e o Next up volta a ser o que vem depois dela.
- `Queue::remove_queued(id, occurrence, blocked)`: X de *Playing next*, uma ocorrência visível.
- `Queue::remove_next_up(...)`: X de *Next up*, ocorrência visível (bloqueadas não deslocam a contagem); `Command::RemoveFromQueue` passou a usá-lo.
- `Queue::reorder_queued(from, to, blocked)`: regra 10, índices visíveis, `to` = espaço antes da linha depois da saída; `to == from` e `to == from + 1` não movem.
- `Command::{RemoveQueued, ReorderQueued, SkipToNextUp, ReplayHistory}` e handlers no player (a intenção de play/pausa viaja; durante o load cedo o clique espera o contexto, documentado).

### Player bar

- O botão Queue ficou sempre habilitado, alterna o painel, fica no accent quando aberto e é o alvo de drop (`QueueDrag` externo) com *Playing next* vazio; `player_bar.rs` ganhou `Entity<QueuePanel>`.

## 2. TDD / evidência

**Testes binding (todos `#[gpui_kit::test]`, fila do motor real sem áudio / eventos de fila à mão):**

1. `panel_click_next_up_skips_once` — 1º clique produz `SkipToNextUp`; 2º em 150 ms é `None`; fora da janela vale; a fila de verdade drena as de cima e mantém as de baixo.
2. `drag_reorders_playing_next_only` — drop em Next up recusado, reorder válido em Playing next, borda de baixo não move; o motor reordena e o Next up fica intacto.
3. `clear_removes_only_manual` — Clear esvazia Playing next e mantém o contexto (`next_up = [2,3]`, tocando = 1).
4. `history_click_replays_that_context` — History [1,2], clique na linha 1 corta a lista, `Queue::replay_history` volta ao contexto na faixa 1 e `next_up = [2,3,4]`; a tocando que saiu não reentra.
5. `queue_follow_holds_playing_from_until_user_scrolls` — segue aberto/nas trocas, o scroll solta, reabrir re-ancora.
6. `remove_from_queue_leaves_one_occurrence` — duas cópias na fila manual: o X deixa uma; no contexto repetido (`1,2,1,3`) o X tira só a ocorrência pedida.

Extras: `playing_from_links_only_to_real_routes` (list:/station: sem rota; álbum/playlist/mix/liked com rota), `next_up_wrap_rows_are_clickable`, `queue_button_opens_and_closes_panel` (janela real: botão abre, X fecha, linha enfileirada aparece com o X) e `session_keeps_the_queue_history` (envelope).

**RED → GREEN/mutations (a implementação foi fechada junto do teste; o vermelho que guiou):**
- Primeira execução dos testes do engine: falha de compilação no próprio teste (`Advance::expect`) e, depois, falha de comportamento real no wrap (`[3,2]` vs `[3,1,2]`) — a rotação da rodada foi corrigida.
- Mutação: removido o guarda de duplo clique → `panel_click_next_up_skips_once` **FAILED**; restaurado.
- Mutação: removido `tracks.truncate(index)` do clique do History → `history_click_replays_that_context` **FAILED**; restaurado.

## 3. Verificação

- `nix develop -c bash scripts/check.sh` → **exit 0** (fmt, clippy workspace `-D warnings`, testes: app **133**, engine **117+4**, tidal 193 etc.; 0 falhas). Numa execução intermediária o `play_report::tests::quit_flushes_pending` (timing, alheio a esta task) falhou uma vez; isolado e na execução final passou.
- `nix build .#default -L` → **exit 0** (o checkPhase do derivation rodou os testes de novo: 132/0 naquele ponto; +1 depois).
- Fumaça `timeout 8 ./result/bin/tidalgpui` → **124** (o app vive os 8 s; erros de asset/HTTP do ambiente headless são pré-existentes).

## 4. Arquivos

- **Novos:** `crates/app/src/shell/queue_panel.rs`, `crates/app/src/shell/queue_panel/tests.rs`.
- **Motor:** `crates/engine/src/queue.rs` (4 métodos + 6 testes), `crates/engine/src/player.rs` (4 comandos/handlers).
- **App:** `crates/app/src/player.rs` (`QueueView`/`QueueHistory`, comandos do painel, persistência), `queue_session.rs` (+`history`), `queue_session/tests.rs`, `shell/mod.rs` (entidade, reserva, render), `shell/player_bar.rs` (Queue alterna + drop), `shell/tests.rs` (janela real), `theme/{palette,tokens}.rs` (fundo opaco).

## 5. Auto-revisão / concerns

1. **Save as playlist fora** — sem `create_playlist` no crate `tidal`; não inventei endpoint. O botão entra quando a criação existir/testar.
2. **Nomes de contexto genéricos** ("Playlist", "Album", "Mix", "Liked Songs", "Radio"): o `QueueView` só carrega o URI; título real exigiria o `Pages`/nome no view. O link para a rota funciona; o texto é o fallback honesto.
3. **History zera em todo `play_ids`** porque as páginas ainda nomeiam contextos como `list:<ids>`: a regra "uma linha de uma view filtrada/ordenada não é contexto novo" não é distinguível até as páginas passarem o contexto real (F6). Documentado no código.
4. **"Playing from" oculto em `list:` sem Clear** segue o TidalFast (`from_heading`); "Next up" fica sem "from". Com contexto de página (álbum/playlist) a linha aparece e linka.
5. **`prev` marca `history.back` antes do comando**: se o motor só recomeça a faixa (>3 s), não há `QueueChanged` e a flag fica até o próximo evento, quando é consumida sem efeito; um avanço natural dentro dessa janela poderia cortar o History numa faixa repetida — caso raro, sem teste dedicado.
6. **Arraste de fora**: só o alvo (botão Queue com Playing next vazio) existe; as linhas das páginas ainda não são fontes de `QueueDrag` nesta fase.
7. **Ordem visual do painel**: History fica acima de "Playing from" no conteúdo; a abertura rola até "Playing from" (QueueFollow), como o TidalFast. Sem histórico, o topo é a própria linha "Playing from".
8. **Persistência do History**: acrescentada ao `Saved` com `#[serde(default)]`; arquivos da T9 continuam legíveis. O teste cobre o envelope; a restauração no `Player` é direta (`history.restore`).
