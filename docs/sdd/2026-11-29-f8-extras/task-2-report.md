# Task 2 — relatório (F8: Explore, Feed e badge)

## Status
Feito. Commit atômico `6224ed7 feat(app): Explore e Feed` no main.
`scripts/check.sh` → 0 (fmt, clippy `-D warnings`, testes do workspace: app 420 ok / 3 ignorados,
tidal 222 ok, engine 154 ok, 0 falhas); `nix build .#default -L` → 0; fumaça isolada → 124.

## O que entrou
- `crates/model`: `Feed`/`FeedEntry`/`FeedItem`/`ReleaseKind`; `ShelfLayout::{Pills, Links}` e
  `ShelfItem::PageLink`.
- `crates/tidal`: `feed()` (GET `v2/feed/activities`), `feed_unseen()` (`limit=9`, só os `stats`),
  `mark_feed_seen()` (PUT `v2/feed/activities/seen`). A API tem marcador de não lido, então não há
  comparação local de ids. Módulos `PAGE_LINKS_CLOUD`/`PAGE_LINKS` deixaram de ser pulados.
- `crates/app`: `Route::{Explore, Feed}`; `feed.rs` (`FeedStore`: badge, visto, dívida do aviso,
  disco por conta em `cache/feed/`, purgado no logout; guarda por geração de conta e de "visto");
  página do Feed; módulos do Explore (pílulas com setas, grade com ícone, cards, tabela de 5 linhas)
  também nas páginas de gênero abertas por ele; sidebar e rail com Explore/Feed, contador e ponto.
  Chaves i18n novas em `en.po` e `pt-BR.po`. `jiff` (já no workspace) no app; nota no THIRD-PARTY.md.

## Vermelho antes
- tidal, contra stubs: `feed_maps_releases_and_mixes_and_skips_the_rest`,
  `feed_unseen_reads_only_the_stats_of_the_first_rows`, `mark_feed_seen_puts_the_account` e
  `page_links_become_pill_rows_and_icon_grids` → 4 falhas por asserção.
- app, com rotas vazias: `explore_renders_sections` ("não chegou: nav-explore"),
  `feed_badge_clears_on_open` ("não chegou: nav-feed-count"), `feed_offline_shows_last_read`
  ("não chegou: feed-row-2"), `feed_seen_offline_is_told_when_back_online` (idem badge). Este último
  foi reescrito depois (parte de um Feed gravado em disco, para o badge só zerar com linhas à vista)
  e não foi rodado vermelho na forma nova.
- `explore_pills_page_when_they_overflow`: escrito depois da implementação; vermelho confirmado com
  as setas desligadas e, religadas, pegou um bug real (o clique na seta abria a pílula debaixo dela;
  corrigido com `occlude`). 5 testes de ponta a ponta estáveis em 6 execuções seguidas.
- Sem vermelho antes (escritos junto do código): `months_group_as_this_last_and_older`,
  `links_wear_tidal_s_icons`, `module_pages_sit_under_explore_and_view_all_pages_do_not` e as
  asserções de Feed acrescentadas a `cache_is_scoped_to_account`.

## Limites e decisões
- Tempo relativo = grupos "This month" / "Last month" / "Older" (inventário §49); não há "há N dias"
  por linha, pois o inventário não tem essa string.
- O badge zera quando as linhas estão à vista (resposta viva ou cache). Offline sem cache ele fica.
- Consulta do badge ao entrar, ao voltar a rede e a cada 5 min; não pausa com a janela escondida.
- Fora do inventário ainda: prateleiras de vídeo usam os cards quadrados da F3 (não 16:9); páginas
  "View all" seguem em fileira (não grade); o Explore não tem cache offline; esqueleto é o da shelf.
- Sidebar: Explore e Feed entre Music e Search.
- Fumaça: XDG (inclusive `XDG_RUNTIME_DIR`, logo slot próprio), HOME temporários, `WAYLAND_DISPLAY`
  absoluto e D-Bus inexistente (cofre real intocado). Só a tela de login: Explore/Feed não foram
  conferidos visualmente.
