> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 11 (F3 Navegação) — Relatório

**Commits:** `e9ec4e8` — `feat(app): página de álbum` (6 arquivos, +1705/−20) e `f03287e` — `feat(app): página de playlist` (5 arquivos, +897/−23), ambos em `main`, atômicos e compilando sozinhos.

## Implementado

- **`crates/app/src/shell/pages/track_table.rs` (novo)** — a tabela compartilhada, entidade `TrackTable` (`Render`):
  - Colunas: **#** (ou **capa 80** nos itens de playlist/seções da Home), **título + versão + tag explícita** (`square-e`), **artista** (cada nome abre `Route::Artist`), **duração m:ss**, menu **`…`** (Popover): Play / Go to album (só no contexto de playlist/Home) / Go to artist / **Copy link** (`https://tidal.com/browse/track/<id>` via `cx.write_to_clipboard(ClipboardItem::new_string(..))` — o clipboard do gpui existe e foi usado).
  - **Tocar da página:** duplo clique na linha (ou Play no menu) chama `TrackTable::play_from(index)` → `Player::play_ids` com os **ids carregados da linha clicada até o fim do que está carregado** (a janela em voo não entra na fila — escolha documentada no código). Faixa morta pula com Notice no player (Review Focus 1, motor da F2); a página só chama `play_ids`.
  - **Ícone de tocando** (`audio-lines`, accent) no lugar do número quando `Player` está `Playing`/`Loading` com o id da linha.
  - **Scroll fundo virtualizado:** no layout `Virtual` a tabela é `v_virtual_list` sobre o `WindowedList` da rota no `Pages`; a cada quadro a visão visível (+100 linhas de prefetch) chama `request_windows_for_range` → `Pages::request_window` por bloco de 100 (espelha o `WINDOW` do store). Linhas de janelas desconhecidas renderizam placeholder da mesma altura. Layout `Compact` (linhas simples no fluxo) serve as seções da Home e as recomendações.
- **`crates/app/src/shell/pages/album.rs` (novo)** — `AlbumView` despachada em `Route::Album`: herói (capa 320, título `PAGE_TITLE`, byline de artistas com link, meta "N tracks · H:MM:SS"), actions com **pill Play** (play a partir da 1ª linha), seções **Review** (texto) e **Credits** (lista `Credit`) buscadas por rota via T4 (`album_review`/`album_credits`, geração própria), tabela virtualizada. **Shuffle não entrou** — o motor não tem shuffle e não foi falsificado (nota no código). Estados Loading/Failed(+offline)/Ready como na Home.
- **`crates/app/src/shell/pages/playlist.rs` (novo)** — `PlaylistView` em `Route::Playlist`: mesmo herói (capa quadrada 320, criador, descrição), Play, tabela com capa e `album_links`, e a seção **Recommended** (T4 `playlist_recommendations`, janela 100, geração própria) na mesma tabela em forma compacta.
- **`crates/app/src/shell/mod.rs`** — shell dona de `AlbumView`/`PlaylistView`; `content_area` despacha `Home`/`Album`/`Playlist` (T12 continua placeholder).
- **Home (adiado do T10, no 2º commit):** seções finais **Recently played** (`recently_played(20)`, só itens de faixa) e **Top tracks** (`user_top_tracks`) no fim do feed, na `track_table` compacta, pedidas uma vez no `SignedIn` atrás de geração. **Top artists pulado** com nota no código (grade de cards de artista → T12, reusa a grade da coleção).
- **`crates/model/src/windowed.rs`** — **bug real do T1 corrigido** (ver abaixo).

## TDD (evidência)

- `dead_track_in_page_skips_not_freezes` (janela real com `Shell`, rede só no `TestServer`): álbum com faixa 1 morta (404 no catálogo) + faixa 2 viva; `play_from(0)` pela tabela → `Player` mostra `Notice("1 track couldn't be played…")` (sem URL/token), `/v1/tracks/1` pedido 1 vez, e **a página segue renderizada** (`album-row-0/1` na janela, página `Ready` no `Pages`). PASS.
- `deep_scroll_loads_windows_without_gaps` (entidades `Pages` + `TrackTable`, scroll simulado via `request_windows_for_range`): visão 0..20, 150..170, 160..175 (repetida) → janelas `offset=100` e `offset=200` pedidas **exatamente uma vez cada** (em voo cobre), `offset=0` só pela carga da página; após absorb, `windows().len() == 1` e `item_at(0..300)` todo `Some` (sem buraco); scroll 250..270/280..300 não pede de novo (3 GETs no total). PASS.
- **O teste de scroll fundo FALHOU primeiro e revelou um bug do `WindowedList` (T1):** `merge_into` comparava `from > items.len()` (posição da nova dentro da antiga vs tamanho da nova) — uma janela nova começando exatamente no fim de uma janela **já fundida** (ex.: [0,200) + [200,300)) era descartada, e com absorb descartando, o `window_at` voltava a pedir `offset=200` para sempre (scroll fundo em playlists >200 faixas nunca enchia e re-pedia sem parar — Review Focus 2). Corrigido para `from >= other_len` (contíguas anexam) e `skip = (other_len - from).min(items.len())` (sobreposição mantém só o rabo novo), com dois testes de regressão em `model`: `window_absorbs_after_merged_prefix` e `window_absorb_overlap_keeps_only_the_new_tail` (ambos vermelho antes, verde depois; os 7 testes originais do T1 seguem verdes).
- `playlist_page_renders_items_and_recommendations` (janela real): herói + `playlist-row-0/1` + `playlist-recs-section` + `playlist-recs-row-0/1` visíveis; tabela com 2 itens. PASS.
- `home_final_sections_render` (janela real): `home-recently-section`/`home-recently-row-0` e `home-top-section`/`home-top-row-0` no fim do feed. PASS.
- `nix develop -c cargo test -p tidalgpui` → **70 passed, 0 failed**; `tidalgpui-model` → 16 passed.

## Verificação

- `nix develop -c scripts/check.sh` → **exit 0** (fmt --check + clippy workspace `--all-targets -D warnings` + test workspace todo verde).
- `nix build .#default -L` → **exit 0**.
- Fumaça: `nix develop -c timeout 8 ./result/bin/tidalgpui` → **exit 124** (app no ar até o timeout), **0 panics** no log.

## Arquivos

- `crates/app/src/shell/pages/track_table.rs` (novo: tabela + 2 testes), `album.rs` (novo: página + teste), `playlist.rs` (novo: página + teste), `pages/mod.rs`, `shell/mod.rs` (dispatch + donas das views), `shell/pages/home.rs` (seções finais + teste; `cover_image` ficou `pub(crate)` para a tabela reusar).
- `crates/model/src/windowed.rs` (fix do `merge_into` + 2 testes de regressão).

## Self-review

- Geração por página: as views não disparam fetch de página (só o `ensure_loaded` da shell); os extras (review/credits/recomendações/seções da Home) têm geração própria e são pedidos uma vez por rota/conta.
- Janelas: o disparo é da tabela (render → `request_windows_for_range`), o store garante janela única vez em voo e a resposta só entra na geração que pediu; o bug do merge era de dados (perda de janela), não de pedidos — agora coberto por teste.
- Capas só nos tamanhos válidos (320 herói, 80 linha); sem URL de stream em log/Debug (nada novo loga; Copy link usa URL pública `tidal.com/browse/track/<id>`, sem token).
- Strings de UI em inglês; ids de teste só com `test_support()`.
- `on_double_click` precisa vir antes do `test_support()` (o `Observed` não é stateful) — anotado no código.

## Portado vs novo

- **Portado (estrutura/decisão do TidalFast, reescrito em GPUI-KIT):** hero cover 320 + byline com links + meta contagem/duração, actions row com pill Play, tabela com #/capa/título/artista/duração/menu …, reviews e créditos do álbum, recomendações no fim da playlist, scroll fundo por janelas de 100 sobre a lista paginada. **Não portado:** sticky bar compacta (decisão da fase: F7/F4), shuffle (motor não tem), filtro da playlist, Luna/plugin DOM.
- **Novo (nosso):** `v_virtual_list` sobre o `WindowedList` como tabela virtualizada (no TidalFast era a `PagedList` + `LoadWindow` do egui); play-from-row = ids carregados da linha ao fim do carregado; layout da página com a tabela rolando sozinha (herói fixo) — no desktop o herói rola junto; as seções extras ficam acima da tabela por causa disso.

## Concerns / desvios

- **Layout:** como a tabela virtualizada é quem rola a página (herói e ações fixos), Review/Credits (álbum) e Recommended (playlist) renderizam **acima** da tabela, não abaixo — noted no código. Se quisermos o herói rolando junto, a tabela precisa compartilhar o scroll handle da página (padrão `with_scroll_handle` do kit) — avaliação para T12+.
- **Play pill = "play all" do carregado:** com a lista janelada, "all" é o que já está carregado (1ª janela de 100 + o que o scroll fundo já trouxe); não busca a playlist inteira antes de tocar — consistente com a lei de tocar da página sem travar.
- **Shuffle pulado de propósito** (motor sem shuffle; não falsificado).
- **Bug do T1 corrigido nesta tarefa** (`windowed.rs`): merge de janelas contíguas após prefixo fundido descartava dados e causaria re-pedidos infinitos no scroll fundo — impacto real em playlists >200 faixas; corrigido com testes de regressão.
- **Top artists da Home pulado** (anotado no código): grade de cards de artista fica para o T12 com a grade da coleção.
- **Copy link** usa o clipboard do gpui (`ClipboardItem::new_string`) — disponível; nenhum fallback necessário.
