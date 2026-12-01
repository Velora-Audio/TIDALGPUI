# R5 — Texto/estilo (auditoria v1)

Recon somente-leitura. Base: worktree `feat/auditoria-v1` (462 commits).
Referências lidas: `labs/TidalFast`, `THIRD-PARTY.md`, `.po` em `crates/app/assets/i18n/`,
`gpui-component-0.11.0` e `gpui-0.2.2`/`cosmic-text-0.19.0` no registry do Cargo.

## Contagens globais (âncora)

- Menções a TidalFast em código/docs/THIRD-PARTY: **842** (`grep -rni tidalfast`).
- Refs de ticket `(Tnn)`: **242**. Arquivo campeão: `crates/app/src/player.rs` (52).
- Commits citando tidalfast: **15 de 462** (não reescrever).
- `Button::new`: **126** sites; com `rounded_full`: maioria, mas ~15 sem raio (viram 6 px do tema).

---

### A1 — AI slop no código

- Pedido do autor: "Vasculhe o código atrás de texto autoexplicativo com cara de AI slop. Seja crítico."
- Estado atual: o código abusa de três famílias de comentário-ruído, concentradas nos arquivos
  campeões de comentário (`crates/app/src/player.rs`: 1163 linhas de comentário em 5723;
  `crates/engine/src/player.rs`: 712 em 3013; `crates/engine/src/queue.rs`: 430 em 2428).
  - **Refs de ticket/onda/fase** (242× `(Tnn)`): `crates/app/src/player.rs:143`
    `(T44) O teto de resoluções de fundo da fase 2… — r7 §3 H1/C5`;
    `crates/app/src/player.rs:918,1147` `(T41) r7 §1 etapa 1: o clique ancora o relógio…` (18× só `(T41)`);
    `crates/engine/src/player.rs:396,644,661,760,764` (5× `(T43)` num raio de 400 linhas);
    `crates/app/src/shell/mod.rs:6,196,203,205,213,216,218,220` (`(T7)`, `(T12)`, `(T9)`, `(T8)`…);
    `crates/app/src/settings.rs:263,281,287,331,845,850,865` (7× `(T46)`);
    `crates/app/src/pages/store.rs:63,229,253,416,443` (`(T22)`, `(T5)`, `(T24)`…).
  - **Narração de processo/paridade**: `crates/app/src/play_report.rs:2`
    `fazem (paridade TidalFast, recon §6)`; `crates/app/src/settings.rs:109`
    `Padrão LIGADO (paridade com o TidalFast — ruling da fase)`;
    `crates/app/src/settings.rs:1330` `O play report nasce LIGADO (ruling da fase, paridade TidalFast)`;
    `crates/engine/src/queue.rs:345` `(porta do follow_order do TidalFast…)` + `:1989`
    `(versão enxuta dos testes chi-quadrado do TidalFast: 20 posições → limiar 60…)`.
  - **Doc-em-cada-constante repetindo o nome**: `crates/app/src/shell/pages/cards.rs:49-71`
    (8 consts `CARD_WIDTH`, `CARD_GAP`, `CARD_MIN_WIDTH`… cada uma com `///` que repete
    identificador + valor); mesmo padrão em `crates/app/src/theme/tokens.rs`,
    `crates/app/src/shell/pages/track_table.rs:125-145`, `crates/app/src/shell/quality_pill.rs:44-50`.
  - **Aberturas genéricas** (25×): `crates/app/src/downloads.rs:1289,1657`
    (`Guarda o arquivo…`); `crates/engine/src/cache.rs:239,529`; resto espalhado
    (`audio-out`, `desktop-platform`, `library`, `tray`).
  - **NÃO é slop (manter)**: `♪` literal em `crates/app/src/shell/now_playing.rs:1769,1866`
    e `crates/tidal/src/lyrics.rs:45,118` (placeholder visível de pausa instrumental);
    `✓` em `crates/app/src/shell/audio_output.rs:347` (texto de UI); cabeçalhos
    `Semeado de…` nos `.po` (1 linha de proveniência por arquivo).
- Causa raiz / lacuna: comentários foram escritos como diário de construção
  (ticket + onda + etapa + "como o TidalFast"), não como documentação do estado final;
  quem lê precisa filtrar história para achar invariantes.
- Referência: TidalFast usa `extra_letter_spacing` pontual no egui
  (`labs/TidalFast/src/ui/album_credits.rs:209`, `src/ui/collection.rs:763,787,855`,
  `src/ui/menus.rs:260`) sem narrar ticket/onda no código.
- Mudança proposta:
  - Remover em todos os crates: `(Tnn)`, `(regra n)`, `r7 §n`, `etapa n`, `Onda/Fase/T41/FIX-GAP`,
    `paridade/ruling da fase`, `como/do/no TidalFast`, `porta do/da`, caminhos `labs/TidalFast/…`
    e `src/…rs` do TidalFast fora do topo de arquivo.
  - Manter (regra de corte): **(a)** invariantes não óbvios do código
    (ex. `crates/engine/src/queue.rs:1989` limiares 60/50 — manter números, cortar
    "versão enxuta … do TidalFast"); **(b)** porquês de API (404/400, campo singular/plural);
    **(c)** segurança (tokens, auth, `Retry-After`); **(d)** UMA linha de proveniência no topo
    de arquivo efetivamente portado (ex. `crates/app/src/blocks.rs:17-19`,
    `crates/app/src/lyrics.rs:3-5`, `crates/app/src/shell/login.rs:6-8` — manter 1 linha, sem lista de estados).
  - Ordem de ataque (mais slop primeiro): `app/player.rs` → `engine/player.rs` →
    `engine/queue.rs` → `app/player/tests.rs` + `engine/player_tests.rs` → `settings.rs` →
    `pages/store.rs` → `shell/mod.rs` → `shell/pages/cards.rs` → `play_report.rs` → `session.rs`.
- Teste que prova: `cargo test -p tidalgpui-app -p tidalgpui-engine` verde após limpeza pura
  (nenhum teste deve mudar de resultado; falha = apagou doc usada por `//!` em teste ou quebrou
  `include_str!`); mais greps de vedação `grep -rn "(T[0-9]" crates/` e
  `grep -rni "tidalfast\|paridade\|ruling da fase\|etapa [0-9]" crates/ --include='*.rs'` zerados
  (exceto topos de proveniência listados).
- Tamanho: M   ·  Arquivos tocados: ~40 (lista no Mapa; campeões acima + `library.rs`, `session.rs`,
  `playlists.rs`, `shell/pages/*.rs`, `engine/{cache,queue,source,limiter,dedupe}.rs`)
- Dúvida para o autor: topos de proveniência de 1 linha nos ~6 arquivos portados — manter
  (recomendado, custo zero, sustenta o crédito MIT) ou remover tudo e concentrar em `THIRD-PARTY.md`?

### A2 — Menções a TidalFast: crédito obrigatório vs atribuição indevida

- Pedido do autor: "O TidalFast não é meu… o código ou commit menciona (pode só corrigir)."
- Estado atual: **842 menções** em `crates/` + `docs/` + `THIRD-PARTY.md`. Por arquivo
  (top): `shell/pages/cards.rs` 18, `tidal/catalog.rs` 17, `tidal/collection.rs` 16,
  `THIRD-PARTY.md` 8, `shell/pages/hero.rs` 8, `shell/login.rs` 7, `settings.rs` 7,
  `app/player.rs` 6, `engine/player.rs` 5, `shell/now_playing.rs` 5, `engine/queue.rs` 4,
  `engine/crossfade.rs` 4. Nomes de teste com `tidalfast`:
  `shell/pages/settings/tests.rs:42` `settings_frame_matches_tidalfast`,
  `:99` `settings_sections_follow_tidalfast`, `:1114` `downloads_and_about_sections_follow_tidalfast`.
  String de UI visível: `messages.rs:199` `ABOUT_CREDIT` → `"Behavior based on TidalFast"`,
  renderizada em `shell/pages/settings/about.rs:104` e no índice de busca
  `shell/pages/settings/mod.rs:542`; existe em `en.po:2937-2938` e `pt-BR.po:2939-2940`
  ("Comportamento baseado no TidalFast"), ausente nos outros 13 idiomas (caem no inglês).
  Docs que vão ao usuário: `release-notes.md` tem **0** menções; `docs/README.md:12,30,35-38`
  cita TidalFast mas é índice de docs de engenharia, não doc embarcada — manter.
  Cabeçalhos `Semeado de…do TidalFast` nos 15 `.po` (`pt-BR.po:1-3`, `de-DE.po:1-4`, …) são
  comentários, não strings — manter (proveniência, 1–4 linhas).
- Causa raiz / lacuna: dois tipos misturados — (i) código/strings/fixtures **efetivamente
  portados** (crédito MIT devido, concentrar em `THIRD-PARTY.md`); (ii) **dado/comportamento
  da API do TIDAL** descrito como "do TidalFast" (atribuição indevida — o dado é do TIDAL).
- Referência: o próprio `THIRD-PARTY.md` já separa bem ("Código e dados de referência › TidalFast (MIT)");
  o problema está nos ~800 comentários espalhados, não no arquivo de licenças.
- Mudança proposta:
  - **Manter + concentrar em `THIRD-PARTY.md` (crédito MIT obrigatório)**:
    `shell/login.rs:6-8` (estrutura da tela), `lyrics.rs:3` (sinais de ranking + cache),
    `blocks.rs:17` (artist_blocks/content_filter), `shell/audio_output.rs:6`,
    `shell/item_menu.rs:6` (ordem/condições `menus.rs:1582-1795`), `shell/keys.rs:1` (tabela),
    `shell/now_playing.rs:4` (geometria), `shell/dialogs.rs:1`, frases `pt-BR.po` + lista de
    idiomas (`THIRD-PARTY.md` já cobre), fixtures copiadas de
    `labs/TidalFast/src/api/tidal/fixtures/` (`tidal/catalog.rs:483,491,500,504,524`,
    `tidal/collection.rs:745,748`) e `engine/tests/fixtures/NOTICE.md` (`he-aac.mp4`).
  - **Corrigir (atribuição indevida, reescrever como fato da API)**:
    `tidal/catalog.rs:15` ("como o TidalFast pede"), `:299` ("o `get_optional` do TidalFast"),
    `:466-524` ("o TidalFast não tem fixture de…"), `tidal/collection.rs:34,49,274,415,656`
    ("como o TidalFast pede/viu…"), `tidal/activity.rs:3`, `tidal/config.rs:4`,
    `tidal/download.rs:20`, `tidal/events.rs:249`, `tidal/lyrics.rs`, `tidal/playlist_edit.rs`,
    `tidal/dto/*.rs` (6 arquivos), `model/catalog.rs` (3×), `app/settings.rs:109,1330`
    ("paridade com o TidalFast — ruling"), `app/play_report.rs:2`, `engine/queue.rs:200,345`,
    `engine/player.rs:1311`, mais ~600 ocorrências em `app/shell` e `app/pages`
    ("como no TidalFast", "`SYMBOL` do TidalFast", "ordem do TidalFast").
    Renomear os 3 testes `*_tidalfast` para `*_settings_frame` etc.
  - **String de UI**: trocar `ABOUT_CREDIT` (`messages.rs:199`, `en.po:2937`, `pt-BR.po:2939`)
    para fato sem marca ("Interface inspirada no cliente de referência" + link/nome neutro —
    ver dúvida). Testes que leem `aria_label`/texto: `about.rs:104`, `mod.rs:542` continuam passando.
  - **Commits**: 15 em 462 (`git log --oneline | grep -ic tidalfast` → 15) — **não reescrever**.
- Teste que prova: `about_shows_logo_version_credit_and_buttons`
  (`shell/pages/settings/tests.rs:1386`) atualizado p/ novo texto + verde;
  `grep -rni tidalfast crates/ THIRD-PARTY.md` retornando só a allowlist
  (topos de proveniência + `THIRD-PARTY.md` + headers `.po` + `NOTICE.md`);
  `cargo test -p tidalgpui-tidal -p tidalgpui-model` verde (fixtures intactas).
- Tamanho: M   ·  Arquivos tocados: `THIRD-PARTY.md`, `messages.rs`, `en.po`, `pt-BR.po`,
  `shell/pages/settings/about.rs`, `shell/pages/settings/tests.rs`, `shell/login.rs`,
  `lyrics.rs` (app), `blocks.rs`, `tidal/{activity,catalog,collection,config,download,events,lyrics,playlist_edit}.rs`,
  `tidal/dto/*.rs` (5), `model/catalog.rs`, `settings.rs`, `play_report.rs`,
  `engine/{player,queue}.rs`, `shell/pages/cards.rs`, `hero.rs`, demais `shell/pages/*.rs`
- Dúvida para o autor: o substituto do `ABOUT_CREDIT` — (a) remover a linha do Sobre
  (recomendado: menos superfície), ou (b) manter linha neutra sem citar TidalFast?
  E `pt-BR.po:1-3` ("Onde o TidalFast… tem o mesmo msgid vale a frase") — manter como está?

### A3 — Espaçamento de maiúsculas

- Pedido do autor: "Aumentar levemente espaçamento dos caracteres em UPPERCASE."
- Estado atual: maiúsculas são postas à mão (`.to_uppercase()`) em 10 pontos —
  `shell/pages/hero.rs:82` (`hero_meta_text`), `shell/pages/cards.rs:606`,
  `shell/pages/activity.rs:949`, `shell/pages/track_table.rs:1860,1881`,
  `shell/pages/uploads.rs:316`, `shell/top_bar.rs:1120`, `shell/pages/playlist.rs:385`,
  `shell/keys.rs:341`, `tidal/dto/pages.rs:386` — guiadas pelo flag `uppercase: bool`
  de `theme/tokens.rs:213-220` (`TextStyle`). O `letter_spacing` está **armazenado mas
  nunca aplicado**: `with_text_style` (`shell/mod.rs:145-152`) só repassa
  `size`/`line_height`/`weight` ("o tracking não existe no gpui"). Valores atuais:
  `CAPITAL_DEMI` 1.2 (`tokens.rs:297`), `HEADING_5` 0.6 (`:290`), `PAGE_TITLE` −0.32 (`:304`),
  cópias locais `cards.rs:431` (1.2), `hero.rs:118` (1.2), `track_table.rs:134` (0.6),
  `quality_pill.rs:49` (0.96). GPUI 0.2.2 não expõe tracking (`styled.rs:404,424,644`
  só têm `font_weight`/`text_size`/`line_height`; nada em `text_system.rs`);
  o `cosmic-text 0.19` subjacente suporta (`attrs.rs:371` `letter_spacing`), mas sem fio público.
- Causa raiz / lacuna: espelharam os `extra_letter_spacing` do egui do TidalFast
  (`labs/TidalFast/src/ui/album_credits.rs:209` = 1.2, `src/ui/collection.rs:763,787` = 1.2,
  `:855` = 0.96, `src/ui/menus.rs:260` = 0.5) em tokens mortos — mexer no número hoje é no-op visual.
- Referência: TidalFast aplica de verdade via `extra_letter_spacing` do egui (linhas acima);
  aqui não há equivalente GPUI.
- Mudança proposta (só `theme/tokens.rs` + 5 cópias locais): `CAPITAL_DEMI` 1.2 → **1.5**,
  `HEADING_5` 0.6 → **0.8**, `PILL_LABEL` (`quality_pill.rs:49`) 0.96 → **1.1**,
  manter `PAGE_TITLE` −0.32; espelhar em `cards.rs:431`, `hero.rs:118`, `track_table.rs:134`.
  Registrar no comentário do token que é spec futura (GPUI sem tracking). Sem tentativa de
  espaçamento manual (juntar com hair-space quebra acessibilidade/shaping).
- Teste que prova: novo `caps_tracking_orders_with_size` em `theme/tests.rs` —
  `CAPITAL_DEMI.letter_spacing > HEADING_5.letter_spacing > 0.0` e
  `PAGE_TITLE.letter_spacing < 0.0` (trava a intenção, não o pixel); prova visual fica
  pendente até o GPUI expor tracking (declarar no relatório, não simular).
- Tamanho: P   ·  Arquivos tocados: `theme/tokens.rs`, `theme/tests.rs`,
  `shell/pages/{cards,hero,track_table}.rs`, `shell/quality_pill.rs`, `shell/pages/uploads.rs:68`
- Dúvida para o autor: prefere os +0.2–0.3 propostos ou arredondar para 1.5/0.8/1.1 como acima?
  (qualquer valor é spec até o GPUI suportar).

### A4 — Botões em pill

- Pedido do autor: "Botões formato de pill."
- Estado atual: o `Button` do gpui-kit usa `ButtonRounded::Medium` por padrão
  (`button.rs:268` em `gpui-component-0.11.0`) = `theme().radius` ≈ **6–7 px**
  (`theme/schema.rs:68`: default 6; exemplo `:1204`: 7). O app é inconsistente:
  `rounded_full()` em login (6×: `shell/login.rs:267,289,344,356,414,458`), diálogos
  (`shell/dialogs.rs:1018,1035`), now-playing, cards, top_bar, vídeo — mas **sem raio**
  (caem nos 6 px) em `shell/pages/settings/about.rs:48,53,61`,
  `shell/pages/equalizer.rs:186,256,289,323`, `settings/{audio,playback,downloads,advanced}.rs`,
  `shell/pages/artist.rs` (5×), `shell/pages/radio.rs` (4×), `whats_new.rs` (5×, 1 com full).
  E a `quality_pill` (`shell/quality_pill.rs:~80`) usa `rounded(px(radius::SMALL))` = **8 px**,
  não pill. Raios avulsos em divs clicáveis: `rounded(px(2.0))` 20×, `12.0` 9×, `8.0` 3×,
  `4.0` 3×, `16.0` 1×, `9.0`/`6.0` 1× cada. Token `radius::FULL = 1000.0` existe
  (`theme/tokens.rs:191`) mas sem nome de intenção.
- Causa raiz / lacuna: sem token "pill" nem regra, cada tela escolheu seu raio;
  o default do kit (6 px) vaza onde ninguém chamou `rounded_full()`.
- Referência: n/a (TidalFast é egui; decisão é do design local).
- Mudança proposta: em `theme/tokens.rs` (`mod radius`, `:185-197`) adicionar
  `pub const PILL: f32 = FULL;` (+ doc "botões e chips clicáveis"); trocar todos os
  `Button::new` sem raio para `.rounded(px(radius::PILL))` (≈15 sites nos arquivos acima)
  e `quality_pill.rs:~80` `radius::SMALL` → `radius::PILL`; converter raios avulsos de
  elementos clicáveis (`2.0/4.0/6.0/8.0/9.0/12.0/16.0`) para o token onde o elemento for
  botão/chip (manter em superfícies: cards 16, modais 20, cover 2).
- Teste que prova: `cargo test -p tidalgpui-app shell::` verde (nenhum teste de UI quebra —
  raio não entra em árvore de teste) + greps de vedação: `Button::new` sem `rounded(`
  nas linhas seguintes zerado; `rounded(px(radius::SMALL))` em `quality_pill.rs` ausente.
- Tamanho: M   ·  Arquivos tocados: `theme/tokens.rs`, `shell/quality_pill.rs`,
  `shell/login.rs`, `shell/dialogs.rs`, `shell/pages/settings/{about,playback,downloads,audio,advanced}.rs`,
  `shell/pages/{equalizer,artist,radio,whats_new,header,collection,uploads,cards}.rs`
- Dúvida para o autor: pill = full (1000 px, recomendado — igual ao login) ou altura/2?
  E chips não-clicáveis (filtros, selos) viram pill junto ou mantêm 8–12 px?

### A5 — Aba "Info" → "Informação" + patch salvage

- Pedido do autor: "aba Info trocar para Informação" (só confirme a chave i18n e arquivos .po).
- Estado atual: chave `ALBUM_INFO_TAB = "album.info-tab" => "Info"` (`messages.rs:534`),
  usada em `shell/pages/settings/../album_credits.rs:314`. `msgid "Info"` existe só em
  `en.po:2505-2507` (msgstr "Info") e `pt-BR.po:2507-2509` (msgstr "Info"); os outros 13
  idiomas não têm a chave e caem no inglês. Ou seja: **o pt-BR de hoje mostra "Info"**,
  vindo de `pt-BR.po:2509`.
- Causa raiz / lacuna: só falta traduzir o msgstr pt-BR.
- Referência: n/a.
- Mudança proposta: **1 linha** — `pt-BR.po:2509` msgstr `"Info"` → `"Informação"`
  (msgid/`en.po` ficam `"Info"`; padrão do projeto: msgid = inglês-fonte).
  Não tocar `messages.rs`, `album_credits.rs:314` nem outros `.po`.
- Teste que prova: novo `album_info_tab_is_informacao_em_pt_br` em `i18n/tests.rs`
  (padrão de `plural_forms_follow_the_language_shown`, `:211`) — `set_current(pt-BR)` +
  `ALBUM_INFO_TAB.text() == "Informação"`, e `set_current(en)` segue `"Info"`.
- Tamanho: P   ·  Arquivos tocados: `assets/i18n/pt-BR.po`, `src/i18n/tests.rs`
  (caminhos cheios: `crates/app/assets/i18n/pt-BR.po`, `crates/app/src/i18n/tests.rs`)
- Dúvida para o autor: `pt-PT.po` também recebe "Informação" (recomendado) ou mantém "Info"?
- **Patch salvage** (`muse-prev-cded6512cb01.patch`, 581 linhas, 19 arquivos — lido no checkout
  principal, fora da worktree): direção **correta e aproveitável**. Checagens de contexto batem
  com a worktree (`tokens.rs:34` `#1e1e1e`, `tidal/catalog.rs:15,299,1659`,
  `i18n/tests.rs:214`, `collection.rs:34,49,274,415,656`). Acertos: reescreve "como o TidalFast
  pede/faz" como fato da API, troca proveniência de fixture para "captura da API do TIDAL" e
  ajusta o parágrafo de fixtures do `THIRD-PARTY.md` sem remover o crédito MIT do código portado.
  Dois reparos antes de aplicar: **(1)** descartar os 2 arquivos novos
  `docs/superpowers/plans/2026-12-01-auditoria-limpeza.md` e `2026-12-01-auditoria-v1.md`
  (entulho de processo da sessão não revisada — plano-mestre é do orquestrador);
  **(2)** ele cobre só `crates/tidal` + `model/catalog.rs` + 2 arquivos de `app` — os ~600
  "como (no/do) TidalFast" de `crates/app/shell|pages` ficam para o dono W2 (itens A1/A2 acima).
  Com isso: aplicar (custo P).

## Mapa de arquivos

| Arquivo(s) | IDs |
|---|---|
| `crates/app/src/player.rs` | A1, A2 |
| `crates/app/src/settings.rs` | A1, A2 |
| `crates/app/src/play_report.rs` | A1, A2 |
| `crates/app/src/session.rs`, `crates/app/src/library.rs`, `crates/app/src/playlists.rs`, `crates/app/src/downloads.rs` | A1 |
| `crates/app/src/pages/store.rs`, `crates/app/src/pages/store/tests.rs` | A1, A2 |
| `crates/app/src/shell/mod.rs` | A1 |
| `crates/app/src/shell/login.rs` | A2, A4 |
| `crates/app/src/shell/dialogs.rs` | A2, A4 |
| `crates/app/src/shell/now_playing.rs`, `.../now_playing/tests.rs`, `.../backdrop.rs` | A1, A2, A4 |
| `crates/app/src/shell/item_menu.rs`, `track_menu.rs`, `playlist_menu.rs`, `playlist_picker.rs`, `keys.rs` + `keys/tests.rs` | A2 |
| `crates/app/src/shell/audio_output.rs`, `shell/player_bar.rs` + `player_bar/tests.rs`, `shell/queue_panel.rs`, `shell/sidebar.rs`, `shell/top_bar.rs`, `shell/compact.rs`, `shell/skeleton.rs`, `shell/toast.rs`, `shell/volume_popup.rs`, `shell/whats_new.rs` (+ `*_tests.rs`) | A2, A4 |
| `crates/app/src/shell/pages/cards.rs` | A1, A2, A3, A4 |
| `crates/app/src/shell/pages/hero.rs` | A2, A3, A4 |
| `crates/app/src/shell/pages/track_table.rs` | A1, A3, A4 |
| `crates/app/src/shell/pages/uploads.rs`, `.../activity.rs`, `.../feed.rs`, `.../header.rs`, `.../home.rs`, `.../artist.rs`, `.../album.rs`, `.../album_credits.rs`, `.../collection.rs`, `.../playlist.rs`, `.../search.rs`, `.../video.rs`, `.../radio.rs`, `.../mix.rs`, `.../profile.rs`, `.../downloads.rs`, `.../explore.rs`, `.../artist_section.rs`, `.../collection.rs`, `.../save_later.rs`, `.../history.rs`, `.../blocked/tests.rs`, `.../explore_feed_tests.rs`, `.../library_tests.rs` | A1, A2 |
| `crates/app/src/shell/pages/settings/{about,mod,common,account,playback,downloads,audio,advanced}.rs` + `settings/tests.rs` | A2 (crédito UI + renomear testes), A4 |
| `crates/app/src/shell/quality_pill.rs` | A3, A4 |
| `crates/app/src/theme/tokens.rs`, `crates/app/src/theme/tests.rs` | A1 (doc consts), A3, A4 |
| `crates/app/src/messages.rs` | A2 |
| `crates/app/src/i18n/tests.rs` | A1 (exemplo), A2 (patch), A5 (teste novo) |
| `crates/app/src/player/tests.rs`, `crates/app/src/library/tests.rs` | A1 |
| `crates/app/assets/i18n/en.po`, `pt-BR.po` (+ `pt-PT.po` se confirmado) | A2, A5 |
| `crates/app/assets/i18n/{de-DE,es,fr,it,ja,nl,pl,ru,sv,tr,uk,zh-Hans,zh-Hant}.po` | A2 (só headers, manter) |
| `crates/tidal/src/{activity,catalog,collection,config,download,events,lyrics,playlist_edit}.rs` | A1, A2 |
| `crates/tidal/src/dto/{catalog,lyrics,pages,playlist_edit,search}.rs` | A1, A2, A3 (`pages.rs:386`) |
| `crates/tidal/tests/fixtures/*.json` (prosa de proveniência nos `///` que os citam) | A2 |
| `crates/model/src/catalog.rs` | A1, A2 |
| `crates/engine/src/{player,player_tests,queue,cache,source,limiter,dedupe,download,recent,crossfade,dash}.rs` | A1, A2 |
| `crates/engine/tests/fixtures/NOTICE.md` | A2 (manter) |
| `crates/library/src/{listens,stats,recent_searches,favorites,downloads}.rs`, `crates/audio-out/src/exclusive/*.rs`, `crates/desktop-platform/src/instance.rs`, `crates/app/src/tray.rs` | A1 |
| `THIRD-PARTY.md` | A2 |
