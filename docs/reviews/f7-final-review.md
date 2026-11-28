# F7 — revisão final fresca (revisor não escreveu o código; só leitura, sem build/teste)

Data: 2026-11-28. Base: `git diff 14b58db..HEAD` (7 commits de código + ledger).
Lidos: plano F7, 6 relatórios (T0–T4 + fix), ledger (linhas F7), inventário
`d-conta.md` §10–34, `ui-gate-checklist.md`, skills gpui-kit
(SKILL.md + coding-guides) e gpui-kit-design-guides (SKILL.md).

## Veredito por área

1. **EQ audível + bypass bit-perfect** — OK. Cadeia no `player.rs:2425-2449`:
   anel → volume → crossfade → EQ → limiter → saída; EQ só processa quando
   `is_active()` (`eq.rs:130-132`: ligado E não-flat), `limiter_needed`
   (`player.rs:75-76`) só com crossfade+volume≠1 ou fading, volume 1.0 =
   passthrough. Testes `eq_flat_is_bit_exact`, `eq_boost_clamped_by_limiter`,
   `hardware_volume_leaves_samples_untouched`. Ruling "EQ antes do limiter"
   cumprido. Observação (não-achado): o crossfade fica entre volume e EQ,
   diferente do TidalFast (EQ → volume → limiter); com volume em software o
   fade é equalizado junto — aceitável, sem teste que o proíba.
2. **Filtro/bloqueios imediatos + rollback** — OK. `set_content_filter`
   (`settings.rs:378`), `Player::set_content_filter` + `block_era`
   (`player.rs`), `Blocks` otimista com restore, `LibraryResolver` agora
   filtra antes do manifesto (custo: 1 GET por resolução com filtro
   restritivo — documentado), era/stale guards na página (`blocked.rs:136-164`)
   e `WeakEntity::update`. Testes cobrem os 10 casos do relatório T3.
3. **i18n sem hardcoded** — OK com ressalvas. Teste
   `no_hardcoded_ui_strings_in_new_screens` varre `shell/` + 12 módulos
   (`i18n/tests.rs:228-241`) com `looks_like_copy` + `ALLOWED`; 479 chaves
   en+pt-BR, 14 locales semeados (284 cada). Ressalvas: (a) a11y labels do EQ
   (`equalizer.rs:196,226`: `format!("{name} ±0.5 dB")`) e `gain_text`
   passam no filtro mas ficam em inglês; (b) `ALLOWED` contém "Delete", "Esc"
   etc. — ok; (c) números/unidades não localizados (assumido, T4-R4).
4. **Layout estreito <900px** — OK com ressalvas. `is_narrow`
   (`shell/mod.rs:123-124`, `NARROW_WIDTH 900` em `tokens.rs:289`), rail 72px
   (`sidebar.rs:836`), mínimo 800 (`tokens.rs:284`), teste
   `narrow_layout_keeps_queue_reachable` (rail, sem sobreposição, painel da
   fila abre com página ≥340px, Ctrl+B não grava). Ressalvas: 900–~1000 com
   fila aberta + sidebar expandida → página 214–310px (T1-R3, sem overlap mas
   apertado); Home/Search/Collection/Downloads/History/Save-for-Later não
   revistos um a um no estreito (T1-R2).
5. **Volume de hardware só com mixer** — OK. `mixer_governs` por nome
   (`alsa_hw.rs:390-396`: hdmi/displayport/iec958/s-pdif/spdif → software),
   recusa do mixer → software, zero sem chave de mudo → software, status
   honesto (`audio_output.rs:184-222`: bit-perfect só sem blockers).
   `prepare_quit` pausa e espera (drena + repõe); `Drop` repõe (`alsa_hw.rs:659`).
   Ressalva assumida: `kill -9`/crash com mixer abaixado (T0-R2).

## Achados

### IMPORTANT

1. **Ajustes persistidos sem nenhum controle na UI** — `crates/app/src/settings.rs`:
   `tidal_quality:84`, `report_plays:100`, `crossfade_secs:115`,
   `player_background:118`, `autostart:124` (+ comentário em 122: "A interface
   do interruptor chega na F7" — não chegou), `audio_buffer_ms:133`,
   `release_on_pause:143`, `download_quality:161`, `download_concurrency:165`.
   A página (`shell/pages/settings.rs:462-498`) só tem conta/offline/filtros/
   bloqueados/saída/EQ/tema/idioma/pastas. Consequências: (a) **privacidade** —
   `report_plays` nasce LIGADO sem interruptor; `set_enabled`/`Enabled`/`flush`
   seguem `#[allow(dead_code)]` com comentário "próxima fase" que já é esta
   (`play_report.rs:1040-1048,1302-1326`); (b) qualidade fixa em Lossless sem
   como pedir Max/economizar dados (inventário §13); (c) crossfade/buffer/
   release/autostart só por edição manual do JSON. Por quê importa: roadmap
   promete "configurações completas" e o inventário §13–18 descreve esses
   controles. Correção: adicionar as fileiras que faltam (qualidade,
   crossfade, report, buffer, release, autostart, player background) ou
   rebaixar o roadmap explicitamente.
2. **Commit da T4 caiu no commit errado** — relatório T4: conteúdo de 72 arquivos
   de i18n foi parar em `75e4c96 docs(ledger): …`, e `feat(app): i18n com
   pt-BR` não existe; `check`/fumaça validados sobre o conteúdo, não sobre o
   commit. Só higiene de histórico (não reescrever com outra sessão ativa),
   mas a rastreabilidade F7 fica quebrada. Correção: registrar no ledger que
   `75e4c96` contém a T4 (ou cherry-pick com mensagem certa quando o main
   aquietar).

### MINOR

3. `crates/app/src/theme/tokens.rs:1` — `#![allow(dead_code)]` blanket do F0,
   adiado "p/ F7" (ledger F0) e ainda lá. Correção: remover (o macro gera os
   dois temas; o teste de literais cobre o uso) ou justificar no arquivo.
4. `crates/app/src/play_report.rs:1042,1047,1304,1323` — 4×
   `#[allow(dead_code)]` com comentário "a UI de ajustes, próxima fase": a
   fase é esta e a UI não veio (ver IMPORTANT 1). Correção: atualizar o
   comentário para "sem UI (ver F7-IMPORTANT-1)".
5. `crates/app/src/settings.rs:122` — "A interface do interruptor chega na
   F7" (autostart) não cumprido. Correção: trocar por "sem UI (adiado)".
6. `crates/app/src/shell/pages/equalizer.rs:194-239` — botões ± no teto
   (±12 dB) são no-op silencioso, sem estado `disabled` (design guide: estado
   precisa ser visível; T2-R4 assumiu). Correção: `.disabled(gain >= MAX)` /
   `.disabled(gain <= -MAX)`.
7. `crates/app/src/shell/pages/equalizer.rs:196,226` — a11y labels
   `format!("{name} -0.5 dB")` / `"+0.5 dB"` hardcoded em inglês (furam o
   espírito do teste i18n). Correção: chaves `eq.decrease-named`/`eq.increase-named`
   com placeholder `{name}`.
8. `THIRD-PARTY.md:1-2` — cita só frases pt-BR do TidalFast, mas após o fix
   os 15 catálogos derivam dele (T4-fix-R4). Correção: generalizar a linha.
9. Crossfade + volume de hardware: engine pula o mix silenciosamente
   (`player.rs:2107`, `software_volume()==1.0`) enquanto o status lista
   "crossfade on" como blocker ativo (`audio_output.rs:189`) — mensagem
   sugere mistura que não acontece. Correção: com `hardware_volume`, trocar
   o blocker por "crossfade indisponível no volume de hardware" ou documentar.
10. `crates/app/src/shell/pages/equalizer.rs:115` — ids `eq-band-{freq}`:
    duas bandas nunca repetem freq (fixas), ok; mas `band_name(ix)` (nomes
    "60 Hz"…) é estável. Sem ação — só registro de que ids são derivados de
    domínio, conforme coding guide.
11. i18n parcial nos 14 locales: `OFFERED`/`from_system_tag` só expõem en/pt-BR
    e o plural só conhece 2 formas (pl/ru/uk quebram p/ n≠1; ja/zh caem no
    inglês — T4-fix-R2). Roadmap diz "16 idiomas". Correção: ou expor com
    ressalva, ou reescrever a linha do roadmap para "16 catálogos, 2 idiomas
    oferecidos".

## Paridade (linha F7 do roadmap)

| Item | Estado | Onde |
|---|---|---|
| `ui/settings` | parcial | `shell/pages/settings.rs` — 7 seções; faltam qualidade, vídeo, normalize, crossfade, report, autoplay, gapless, buffer, release, background, zoom, bandeja/autostart (inventário §13–18) |
| `appearance` | parcial | Dark/Light por tokens + preview (`settings.rs:267-323`); sem Follow system (§17), sem zoom/titlebar/covers-animadas/metadata (§17) |
| `eq/` (apo, autoeq) | feito | `engine/src/eq.rs` — 5 bandas, preamp, 5 presets, 6 modelos starter aproximados (documentado) |
| `ui/equalizer` | parcial | `shell/pages/equalizer.rs` — bandas/presets/AutoEq/reset por conta; sem gráfico, sem modos graphic/parametric, sem preamp-auto, crossfeed, per-device, import/export (§26–32) |
| `content_filter` | feito | switches + `Route::Blocked` + página gerenciável + filtro no resolver online e local |
| `i18n` | parcial | 479 chaves en+pt-BR, troca sem restart; 14 locales semeados mas não oferecidos (MINOR 11) |
| `assets/i18n/*.po` | feito | 16 arquivos presentes |
| light theme | feito | `tokens::color::light` + macro por módulo (papel ausente não compila) + teste de literais + contraste ≥7/4,5/3 |
| narrow layout | feito c/ ressalvas | rail <900, mínimo 800, teste de sobreposição/fila; 900–1000 apertado, páginas não revistadas 1-a-1 |

## Rulings F7 — conferência

- EQ antes do limiter: cumprido (`player.rs:2432-2449`).
- Tema claro só com tokens: cumprido (varredura em `theme/tests.rs:193-248`
  cobre todo `shell/`; `media::` é token para sobre-capa; now-playing e
  compact usam `Palette::dark()` nos dois temas — decisão explícita T1).
- Copy inventada: lista T0 (A/B/C/D) + chaves novas T1 (`settings.*`,
  `sidebar.needs-room`) + T2 (`eq.*`, `equalizer.*`) + T3 (`settings.playback.*`,
  `blocked.*`) — **ok do autor pendente** (critério de saída).
- `ui/compact` sem capa/fade/heart: cumprido — `compact.rs` só ganhou i18n +
  `media`/`Palette::dark()` (diff 28 linhas, sem feature nova).
- Narrow × queue panel: cumprido em teste (página ≥340px com painel aberto a
  800/899px, sem overlap).

## Threads/segredos/restos

- `allow(dead_code)`: `tokens.rs:1` blanket (MINOR 3); `play_report.rs` 4×
  (MINOR 4); `audio-out/exclusive/mod.rs:28` KEEP da F5, fora do F7; resto com
  motivo local. Sem `allow` novo sem motivo no diff F7.
- Segredos: nenhum token/URL/caminho em log ou `Debug` no diff (grep em
  `+` de tidal/session/engine vazio); `Settings: Debug` omite segredos;
  redaction F1 intacta; URL assinada segue fora de erro/log/Debug
  (`tidal/src/download.rs:12`).
- Gerações: `player.block_era`, `blocked.rs: era`, `session.generation`
  pré-existente; EQ sem async (observe + commit síncrono). `Ack` consumido via
  `ack.done()` (`app/power.rs:163`); suspend salva fila antes do ack
  (`power.rs:91-95`).
- Mixer: `Drop` repõe (`alsa_hw.rs:659-664`); todos os 9 canais fotografados;
  `rearm()` reabre se a placa sumiu; HDMI/S/PDIF por nome + testes
  (`alsa_hw.rs:1537-1556`). `kill -9` com mixer abaixado segue sem cobertura
  (assumido T0-R2).
- Novos fluxos async (`blocked.rs:137-165` com `.detach()`): guardas
  era/conta + `WeakEntity::update` presentes; sem spawn em `render`.

## Critérios de saída

- `scripts/check.sh` → 0 e fumaça 124 em todas as tasks (relatos; sem
  re-execução aqui por escopo read-only).
- Fumaça pt-BR/en, claro/escuro, janela estreita: feita **headless e
  deslogada** (login/sidebar/busca/barra — T1 800×600 claro + 1280 escuro;
  T4 screenshots). **Nunca feita**: Ajustes/Equalizador/Bloqueados logados,
  em pt-BR + tema claro + janela estreita, com dados reais — T1-R2 e T4-R1
  seguem abertos e são o último item antes de fechar.
- Copy: nenhuma string nova pode ir ao ar sem o ok do autor (listas acima).

## F7 precisa de correções: IMPORTANT-1 (controles ausentes p/ ajustes persistidos, incl. report_plays), IMPORTANT-2 (higiene do commit T4), MINOR 3–9 e 11, ok do autor na copy, fumaça visual logada pt-BR/claro/estreita.
