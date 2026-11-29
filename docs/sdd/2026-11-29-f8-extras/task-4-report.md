# Task 4 — relatório (F8: My Activity)

## Status
Feito. Commit `74f674c feat(app): My Activity` no main.
`cargo test -p tidalgpui-library -p tidalgpui` → library 30, app 438 (3 ignorados);
`scripts/check.sh` → 0 (fmt, clippy `-D warnings`, workspace; tidal 236); `nix build .#default -L` → 0;
fumaça isolada → 124.

## Endpoints novos (a referência prova que existem)
O TidalFast (`src/api/tidal/activity.rs`) usa dois endpoints v2 privados, agora em `crates/tidal`:
`activity_timeline()` (GET `v2/my-activity/timeline`) e `activity_top_artists(mês)`
(GET `v2/my-activity/top-artists?year=&month=`), com `locale=en-US`. Fixtures
`activity_*.json` montadas à mão sobre os modelos e testes do TidalFast (não são captura de
conta; anotado no THIRD-PARTY.md). O resto da página é local (`LibraryHandle::stats`, F6);
`crates/library` não mudou.

## O que entrou
- `crates/model`: `ActivityMonth`, `ActivityArtist`, `ActivityReport`, `ActivityDisclaimer`.
- `crates/app`: `Route::{MyActivity, TopArtists}`, item "My Activity" no menu da conta;
  `activity.rs` (estado por conta e dia, com geração; leitura local tem geração própria);
  página com os cards (líderes do mês / mês anterior), "Updated once a day", nota TIDAL RISING e
  a seção local (tempo, streams, sequências, barras por hora, fileira de cards F3 dos artistas,
  linhas das faixas); "Your Top Artists" (abas por mês, destaque, ranking com menu, nota +
  "Learn more", Share). Chaves i18n novas em `en.po` e `pt-BR.po`. Cores novas como tokens.

## Vermelho antes
- tidal, contra stubs que devolviam vazio: `activity_timeline_lists_months_newest_first`,
  `activity_top_artists_reads_the_month`,
  `activity_report_falls_back_to_the_card_and_keeps_only_web_links` → 3 falhas por asserção.
- app, com as rotas desenhando um `div` vazio e sem item de menu:
  `activity_page_shows_tops` ("não chegou: account-my-activity"),
  `streak_counts_consecutive_days` ("não chegou: activity-streak-current = 3 days, ..."),
  `top_artists_page_follows_the_month` ("não chegou: activity-previous-sentence"),
  `activity_offline_keeps_local_numbers` ("não chegou: activity-local-empty").
  A conta da sequência já existia na library (F6): o vermelho é da tela.
- `answers_asked_before_the_account_or_day_changed_are_dropped`: rodado sem a conferência de
  geração → falhou (resposta velha entrou); depois verde.
- Sem vermelho antes: `tabs_select_past_months_and_retry_asks_again`,
  `days_left_follow_the_calendar`.
- Ajustes nos testes depois da implementação: aba escolhida conferida pelo elemento de sublinhado
  (antes um sufixo ", selected" no rótulo) e janela de teste mais alta para o clique alcançar os
  cards.

## Desvios e limites
- Share copia a **frase** do destaque (aviso "Summary copied"), não a imagem: o GPUI só fotografa
  a janela com `test-support`. Sem a pílula Share dentro do destaque (fica o botão do topo).
- Sequências, barras por hora, artistas do mês e seus títulos não estão no inventário: textos
  novos. "Tidalfast" virou "TidalGPUI".
- Visual simplificado: cards com 540 de altura fixa, degradê no lugar dos fachos de luz, sem
  espaçamento entre letras, sem anel de foco nos cards/linhas.
- Faixa local: o clique toca a faixa (o TidalFast abre a URI); sem menu de contexto.
- Entrada só pelo menu da conta (não há página de perfil com a pílula).
- Relatórios do TIDAL só em memória (um dia por conta); offline mostra o erro com "Try again" e
  recarrega quando a rede volta.
- Sem conta real nem conferência visual: o formato dos endpoints não foi visto ao vivo e a fumaça
  para no login.
