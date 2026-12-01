# F3b — escalada (implementador anterior travou após 2 rodadas) — na integração feat/auditoria-v1

Um implementador anterior tentou estes itens; leia o relatório dele em `/home/gusmunix/Developer/TidalGPUI/source/.superpowers/sdd/2026-11-30-auditoria-v1/reports/task-F3-report.md` e a re-revisão `.../reviews/task-F3-rereview1.md`. Você é dono deles agora. A integração já contém F1–F5 mesclados.

F3b.1 [Critical] build — `cargo clippy --workspace --all-targets -- -D warnings` falha: `constant COPY_LINK is never used` (crates/app/src/messages.rs). O F3 trocou "Copiar link" por "Compartilhar" (share sheet). Correção: remover a constante e as entradas `msgctxt` correspondentes de TODOS os `crates/app/assets/i18n/*.po` se não houver mais uso; se algum uso legítimo deveria existir, religue-o. Teste: clippy verde.

F3b.2 [Critical] N2 — `shell::pages::header::tests::header_more_shows_item_menu` falha: espera "Copy link" no menu do álbum; o menu agora tem o item único "Share" (abre o share sheet). Correção: atualizar a expectativa do teste para o comportamento novo (o teste deve provar que o menu do álbum mostra "Share" e que ele abre `share-sheet`).

F3b.3 [Critical] N1 — `shell::pages::header::tests::sticky_bar_follows_measured_header` falha: o limiar da barra fixa agora desconta a altura do overlay da barra superior (`overlay_height` em `crates/app/src/shell/mod.rs`, mudança F3.3/F3.11 correta). Correção: ajustar as rolagens/limiares do teste ao cálculo novo sem afrouxar o que ele prova (a barra fixa aparece exatamente quando o cabeçalho medido some sob o overlay).

F3b.4 [Important] C4 (queixa literal do autor) — `crates/app/src/shell/quality_pill.rs` `quality_pill_button`: as medidas já estão (40/121/12); falta o CONTEÚDO: mostrar o formato real em reprodução (ex.: "24-bit 96.0kHz"; 16-bit 44.1kHz → "16-bit 44.1kHz"), caindo no rótulo do tier quando o formato não é conhecido. Descubra onde o formato vive: o motor decodifica e conhece sample rate/bit depth (procure em `crates/engine` eventos como `Started`/formato do `Opened`/decoder e em `crates/app/src/player.rs` o que chega à UI); se não chegar à UI, exponha (campo no evento/estado do player) com teste. Teste: `quality_pill_shows_stream_format`.

F3b.5 [Minor] C5 — `crates/app/src/shell/queue_panel.rs`: linhas da volta do Repeat all ("Próximas" da rodada seguinte) não devem ser arrastáveis/alvo de drop (o motor recusa); passe ao painel quantas linhas são da rodada atual (`queue_view`/`next_up` no player) e só essas ganham `on_drag`/drop. Teste com Repeat all.

F3b.6 [Minor] C1 — `crates/app/src/shell/sidebar/tests.rs` teste do fundo do flyout compara a função consigo mesma; afirme a cor efetivamente pintada no elemento `collection-flyout` (via inspeção do quad/`test_support`), igual a `player_bar_bg` com alfa 1.

## Arquivos permitidos
`crates/app/src/messages.rs`, `crates/app/assets/i18n/*.po` (só F3b.1), `crates/app/src/shell/**` (inclui `pages/header/tests.rs`), `crates/app/src/player.rs` e `crates/engine/**` só o mínimo para expor o formato do stream (F3b.4).
