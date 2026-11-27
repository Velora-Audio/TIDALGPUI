# Task 11 (F4) — `app`: now playing com abas — Report

**Status:** COMPLETE (main, base `1605a2f`; commits `3e6ba29` e `f9871c6`).

**Commits:**
- `3e6ba29` `feat(app): now playing com abas` — tela, abas, Similar/Credits/Lyrics, cards, sugestões, créditos com links, cliente HTTP das imagens e o fundo estático pré-renderizado.
- `f9871c6` `feat(app): fundo animado do now playing` — giro 360°/min, costa de 30° na pausa, escala 1.18→1.26 e fade de .65 s na troca de capa.

## 1. O que foi implementado

### Tela (`crates/app/src/shell/now_playing.rs`, novo)

- Overlay de janela inteira, **montado pela `Shell` só com `Player::now_playing_open()`** e entrando com slide de `.4 s` (ease-out cúbico) e opacidade. Fica antes da player bar na ordem dos filhos: o fundo cobre a coluna/sidebar, a barra continua no pé e o painel da fila segue por cima.
- **Geometria portada do `place()` do TidalFast**: 720 sozinha num view de 2000×1107, 682 em x≈243 com a coluna da aba em x 1016–1756, 572 em x≈259 no view de 1787; `NO_COVER_BELOW = 160` (a capa some e a aba começa 58 px dentro). Teste `cover_placement_matches_tidals_measured_rects` pina as quatro medidas.
- **Capa grande** 640 px com a sombra `0 16px 32px rgba(0,0,0,.3)` (`box_shadow` do kit). O TIDAL inclina a capa sob o ponteiro; o GPUI 0.3.14 não tem transformação afim em `img`/`div`, então o tilt virou um **parallax de até 6 px** no `on_mouse_move` (documentado no módulo).
- **Abas** `Similar tracks` / `Credits` / `Lyrics`: pílulas de 30 px, 14/20 w600, a aberta branca com texto `#101010`. A Lyrics só existe quando a faixa tem palavras (ou enquanto a busca está a caminho/falhou, para poder explicar). Instrumental → 2 abas. A aba escolhida que deixa de existir cai em Similar.
- **Fechar** pelo botão de topo (`np-close`), que fecha pelo `Player` (a sessão de fila persiste; regra 9), e **pill Blur/Color** (`np-background-toggle`) que alterna e grava `player_background` nas configurações.
- **Player bar**: a capa de 52 px (`now-playing-open`) abre/fecha o now playing; o menu `...` já tinha "Don't play this" (T10) e a pílula de qualidade segue intocada.

### Similar

- "Mixes & Radio": cards de **Artist Radio** (primeiro artista da faixa) e **Track Radio**, 134×134, clique → `Route::Radio(RadioSeed::Artist|Track)`. `Route::Radio` foi criado nesta task (o T12 o consome); a `Shell` mostra uma página "Radio" provisória com `seed.encode()` até a T12.
- "Suggested tracks" = `track_radio(faixa, 10)`; linha com capa 44, título/artistas, clique toca do item em diante via `Player::play_ids`, botão `+` enfileira via `Player::queue_track` (`Command::AddToQueue`) e não propaga o clique para a linha.
- Estados de carregamento/falha/vazio com ids de teste (`np-similar-loading` etc.).

### Credits

- `track_credits(faixa)` (T4) agrupado por papel preservando a ordem do TIDAL; papel em branco 14 w700 e nomes em cinza; **contribuidor com id vira link** para `Route::Artist` (accent). Para isso o `model::Credit` ganhou `artist_id: Option<ArtistId>` (o DTO já recebia `includeContributors` e agora lê o `id`).
- `Released` sai do ano de `album.release_date` e `Label` da linha `copyright` do álbum (o "year/label do track" do TidalFast usa `releaseDate` + `copyright`); o álbum é buscado em paralelo. `model::Album` ganhou `copyright: Option<String>` (serde default; fixtures atualizadas).

### Lyrics

- `TidalApi::lyrics(faixa)` (T4) com o estado da busca; `None`, instrumental ou lista vazia esconde a aba. O conteúdo desta task é **estático**: todas as linhas na ordem, linha vazia como `♪`, centralizado e rolável. **A T12 troca por linhas sincronizadas com a posição/cache LRCLIB**; a estrutura (aba, estados, ids) já está pronta.

### Geração / dados

- Toda busca da tela é guardada por uma `generation` da faixa: trocar de faixa incrementa a geração, limpa `track`/álbum/letras/créditos/rádio/fundo e descarta qualquer resposta velha (track, letras, créditos, álbum, rádio e capa). `stale_lyrics_answer_dropped` pina o caso de letras com resposta atrasada de 120 ms.
- A faixa completa vem de `api.track(id)`, o que dá artistas, álbum e capa; a API pode chegar depois (login): `track_pending` reabre a busca quando a sessão fica de pé.
- Um erro no `api.track` mostra `np-track-failed`; sem faixa, `np-empty` ("Nothing playing").

### Fundo (`crates/app/src/shell/now_playing/backdrop.rs`, novo)

**Abordagem escolhida (e por quê):** o GPUI 0.3.14 **não tem filtro de imagem** no estilo (nada de `blur()`/`saturate()`) e **não tem transformação afim para `img`/`div`** (só `svg()` tem `with_transformation`). A capa 256 px é baixada e decodificada no runtime, desfocada com `image::imageops::blur` (raio 28, o `blur(28px)` do TIDAL), saturada 1.3 e transformada numa **tira de 120 quadros de 128 px em passos de 3°** (a rotação amostra a fonte com zoom de cobertura 1/√2, então o quadro nunca mostra borda). O render escolhe o quadro pelo ângulo; escala é o tamanho do elemento; fade é opacidade. A tira é gerada **fora da thread da UI** (`tokio::task::spawn_blocking`) e as texturas velhas são devolvidas ao atlas com `cx.drop_image` quando saem de cena.

- **Giro**: 360°/min (6°/s) enquanto `PlayerState::Playing { paused: false }`; a tela só pede frames (`window.request_animation_frame`) enquanto está montada e algo se move, a 30 fps. `reduce_motion` desliga o giro.
- **Costa da pausa**: +30° em 1.5 s ease-out cúbico, calculado do instante da pausa (e retomado de onde parou se o Play voltar no meio).
- **Escala**: 1.18 pausado → 1.26 tocando com `Transition` de 200 ms do GPUI Base; o tamanho base é o quadrado 160vmax da referência.
- **Troca de capa**: a tira anterior fica por baixo e a nova entra com `Animation` de 650 ms (fade); depois a anterior é liberada.
- **Opção COLOR**: cor média da capa desfocada, clareada até 0.55 de brilho sem trocar o matiz e com 15% de branco; ambos os modos sob os scrims verticais (topo/pé) e a vinheta — o GPUI não tem gradiente radial, então a vinheta é uma sombra interna de 240 px.
- **Capa ausente**: degradê na cor padrão; nada de rede em testes sem capa.

### Cliente HTTP das imagens (correção necessária encontrada)

O app nunca instalou um `HttpClient` no GPUI: toda `img()` remota falhava com `No HttpClient available` (capa do now playing, da barra, cards). Adicionei `crates/app/src/http.rs` (reqwest → `gpui_kit::http_client::HttpClient`, body em memória; o executor do GPUI não é tokio, então o pedido roda em `runtime::spawn`) e `cx.set_http_client(...)` no `main`. Isso conserta as capas de todas as telas, não só a desta task.

### De-flake de teste pré-existente

`queue_session::tests::missing_saved_track_skips_to_context_next` estourava no `nix build` **também no HEAD sem estas mudanças** (comprovei com stash: mesmo `condition timed out`/80 s). O `until` de 8 s com polling de 10 ms não sobrevive à suíte inteira no sandbox. Troquei a espera por `until(30 s)` (a condição vira em milissegundos no caso normal). Foi a única alteração fora do escopo funcional da task.

## 2. TDD / evidência

Testes binding em `crates/app/src/shell/now_playing/tests.rs` (`#[gpui_kit::test]`, servidor HTTP local + janela real):

1. `now_playing_tabs_render_per_track` — letra sincronizada carregada → 3 abas e `np-lyrics-line-0`; instrumental → só Similar/Credits; sessão sem API → aba Lyrics com `np-lyrics-loading` e `DataState::Loading`.
2. `stale_lyrics_answer_dropped` — faixa A pede letra com 120 ms de atraso; faixa B assume antes; a resposta de B entra ("New words") e a de A, ao chegar, é descartada. **Red real:** a primeira execução falhou porque o player idle zerava `track_id` no `sync_player`; a separação `player_track` ↔ `track_id` corrigiu.
3. `similar_cards_navigate_to_radio` — `track_radio` carrega; clicar `np-radio-track` → `Route::Radio(RadioSeed::Track(7))`, `np-radio-artist` → `...Artist(8847)`; `+` da sugestão enfileira no player (espera o `QueueChanged`).
4. `credits_link_artists` — créditos agrupados; `np-credit-artist-8847-main-artist` clicado → `Route::Artist(8847)`; `np-credit-released` e `np-credit-label` presentes (ano 2013 e copyright do álbum).
5. `cover_placement_matches_tidals_measured_rects` — as medidas do TidalFast.
6. `backdrop::tests::{prepare_builds_a_full_turn_of_frames_with_a_bright_tint, invalid_bytes_are_not_a_backdrop, rotation_keeps_the_frame_filled}` — tira completa, tinta clareada e quadro sempre opaco/quadrado.

**Red→green:** as primeiras execuções dos testes de UI falharam de verdade: (a) `stale_lyrics_answer_dropped` com `lyrics Loading id=None` (o `sync_player` do player idle zerava a faixa de teste) e (b) `np-lyrics-loading` "não apareceu" porque os textos internos não tinham `.test_support()` (o `try_find` do kit só encontra elementos registrados). Corrigidos os dois, os 5 testes da UI + 3 do fundo passam em ~0.4 s.

## 3. Verificação final

- `nix develop -c scripts/check.sh` → **exit 0** (fmt, clippy workspace `--all-targets -D warnings`, testes workspace; app **142 passed / 0 failed**, tidal **193/0**, engine **117+4/0**, model/library/audio-out/desktop-platform verdes, doc-tests 0).
- `nix build .#default -L` → **exit 0** (checkPhase inclui a suíte: app 142/0; o build final foi cacheado e saiu 0).
- Fumaça `timeout 8 ./result/bin/tidalgpui` → **124** (viveu os 8 s; `grep "No HttpClient available"` = 0 depois do cliente novo).
- `cargo clippy -p tidalgpui --all-targets -- -D warnings` → exit 0; `cargo fmt --all --check` → exit 0.

## 4. Arquivos

Novos:
- `crates/app/src/shell/now_playing.rs` (tela, abas, painéis, estados, geração, animação)
- `crates/app/src/shell/now_playing/backdrop.rs` (download/decode/blur/saturação/tira/rotação)
- `crates/app/src/shell/now_playing/tests.rs` (8 testes)
- `crates/app/src/http.rs` (cliente GPUI das imagens)
- `.superpowers/sdd/2026-11-27-f4-reproducao-completa/task-11-report.md` (este relatório, ignorado pelo git)

Modificados:
- `crates/app/src/shell/mod.rs` (entidade, toggle pelo player, rota Radio provisória, ordem do overlay)
- `crates/app/src/shell/player_bar.rs` (capa clicável `now-playing-open`)
- `crates/app/src/player.rs` (`now_playing_open`/`toggle_now_playing`, restauração do estado)
- `crates/app/src/settings.rs` (`PlayerBackground{Blur|Color}` com `#[serde(default)]`, cycle + testes)
- `crates/app/src/router.rs` (+testes) e `crates/app/src/pages/store.rs` (`Route::Radio`/`RadioSeed`, sem página ainda)
- `crates/model/src/catalog.rs` (`Credit.artist_id`, `Album.copyright`)
- `crates/tidal/src/dto/catalog.rs`, `catalog.rs`, `collection.rs` (parse/ids/fixtures)
- `crates/app/src/queue_session/tests.rs` (de-flake do `until`)
- `Cargo.toml`, `crates/app/Cargo.toml`, `Cargo.lock` (`image` no app; `anyhow` direto, já no lock; sem crate nova na árvore)
- `crates/app/src/main.rs` (instala o `AppHttpClient`)

## 5. Auto-revisão

- **Geração**: todas as respostas conferem `generation` **e** `track_id` antes de escrever; a troca de faixa limpa tudo e incrementa a geração. O teste de letra atrasada cobre o caminho mais provável.
- **Abas**: a Lyrics some com instrumental/None; se a aba aberta sumir, o render cai em Similar. A aba durante Loading/Failed é intencional (referência: "or while fetching/failed").
- **Fundo**: sem requests de rede nos testes (capas ausentes); o `prepare` é puro e testado. A tira é liberada do atlas ao trocar/terminar o fade, então não vaza 120 texturas por faixa.
- **IDs de UI**: papéis diferentes do mesmo artista usam `np-credit-artist-{id}-{role-slug}` (o Daft Punk aparece como Main Artist e Producer na fixture real; id repetido no mesmo frame é evitável). Linhas/cards/abas têm ids estáveis e `test_support` quando os testes os buscam.
- **Persistência**: abrir/fechar o now playing agenda o save da sessão de fila; a restauração volta com `now_playing_open` salvo.
- **Players**: o clique em Add-to-queue não propaga para a linha; o clique da sugestão toca da linha em diante.
- **Contexto**: a tela não toca nada sozinha; só navega/toca por clique (e a restauração do player segue como era).

## 6. Concernos / limites conhecidos

1. **Tilt** da capa é parallax (GPUI sem transformação afim em `img`/`div`); a sombra e a geometria estão fiéis.
2. **Rotação** é uma tira de 120 quadros (3°): a 6°/s o quadro muda a cada ~0,5 s; o desfoque de 28 px esconde o passo, mas não é a interpolação contínua do Chromium. A escala e o fade são contínuos.
3. **Vinheta radial** é uma sombra interna (GPUI não tem gradiente radial); os scrims verticais são lineares.
4. **Lyrics** estáticas nesta task; a T12 troca a renderização e adiciona LRCLIB/sync/click-to-seek. A aba e os estados já estão prontos.
5. **`Route::Radio`** existe e navega; a página real é da T12 (placeholder "Radio" + `seed.encode()`).
6. **Credits/Label**: "Label" usa a linha `copyright` do álbum (como o `release_and_label` do TidalFast); o v1 não expõe um campo `recordLabel` separado nas fixtures. Artistas de crédito sem `id` (ou sem `includeContributors`) ficam texto, não link.
7. **Cards de rádio** usam ícone `radio` + gradiente (não há arte de estação no modelo); o TIDAL mostra capas — a T12 pode trazer a arte da estação.
8. **Cliente HTTP de imagens** foi uma correção além do arquivo da task: sem ele nenhuma capa do app carregava. Ele ignora o corpo de requests (as imagens usam GET vazio) e não aplica o proxy das configurações; as chamadas da API continuam no `tidal` com proxy/token próprios.
9. O **de-flake** do `queue_session` (30 s) foi necessário porque o `nix build` do HEAD já falhava nesse teste; não é regressão desta task.
10. O **smoke** headless não exercita visualmente o now playing (sem login/faixa na sessão de dev); a fumaça prova que o app sobe e vive 8 s, e os testes de janela real cobrem abas/cliques/navegação.
