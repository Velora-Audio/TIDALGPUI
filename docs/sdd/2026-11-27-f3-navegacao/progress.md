> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# SDD ledger — plan: docs/superpowers/plans/2026-11-27-f3-navegacao.md

Spec: docs/superpowers/specs/2026-11-26-tidalgpui-design.md (roadmap linha F3)
Levantamento: /tmp/opencode/f3-recon-navigation.md
Rulings: known_item não portado (Track já completo); capa custom → F4; sticky bar barata entra senão F7; feed → F8; blocked → F4; uploads/home_feeds → F8 (aba oculta); biblioteca F6.

## Pre-flight

| Par/Tarefa | Produz → consome | Achado | Ruling |
|---|---|---|---|
| T1→T2..T6,T8,T11 | WindowedList, Shelf, Video | ok | — |
| T2→T10 | home, page_shelves | shelves → model ok | — |
| T7→T9..T12 | Router/Route | ok | deep-link sem rede |
| T8→T10 | cache de conta | purge no logout via observação da Session | ok |
| T9 | Settings novo campo sidebar_visible | serde default — retrocompatível | ok |
| T11 | Player::play_ids (F2) | faixa morta já pula (F2 fix) | ok |
| T12 vídeos | sem play (F8) | cards sem botão | ok |
| deps novas | nenhuma | conferido | ok |

## Tarefas
- Task 1: complete (e5b912a..60b9191, review clean) — BOM (DeepSeek Flash, 1ª). 13 testes no model. Carry-forward T8: refresh substitui o WindowedList inteiro (geração nova), nunca re-absorve no velho.
- T2 dispatched: base 2e2aba3, mistral/mistral-large-4 (N3). Home v2+v1, page_shelves.
- T7 dispatched em paralelo (crate app): base 2e2aba3, mistral/zai-glm-5-3-flash (N2). Router + deep links.
- Tidal tasks sequenciais por crate: T2 → T3 → T4 → T5 → T6. App: T7 → T8 (com carry-forward: refresh = WindowedList novo por geração).
- Task 2: complete (2e2aba3..9f3c1d9, review clean no núcleo) — BOM COM LACUNA do PLANO: CardMark definido na T1 sem casa; badges descartados. Micro-fix despachado (DeepSeek, model+tidal): ShelfCard { item, marks }. Fix vira parte do veredito da T2.
- Notas T2 aceitas: view_all_v2.json sintético (documentado); timeOffset fora; promos com path sem entidade (tela resolve).
- Task 7: complete (2e2aba3..20cb7e3, review clean) — BOM (GLM Flash, 1ª). 8 testes do router; encode/parse/teclas. Carry-forwards: search deep-link (percent-decode) → T12; tecla global vs campo focado → nota T9.
- T8 dispatched em paralelo (crate app): base 9354f0a, mistral/zai-glm-5-3 (N4). Store de páginas + account_cache. Carry-forward T1: refresh = WindowedList novo. Em voo junto com o fix das marcas (model+tidal).
- Task 2 + fix marcas: complete (2e2aba3..c178c1e) — BOM (Mistral Large 4 + fix DeepSeek). 111 testes no tidal; ShelfCard { item, marks } fecha a lacuna do plano. Consumidores futuros (T10) já usam a forma nova.
- Task 3: complete (cb77e46..f0b1d92) — BOM (GLM Flash, 1ª). 125 testes no tidal. Rulings: chips T12 = Albums/Singles&EPs/Compilations (AppearsOn = alias, API v1 não tem 4º valor); artist_followers extra aceito (T12 usa); bio texto puro ok; separação fina Compilations vs AppearsOn via v2 view-all = opcional futura.
- Task 4: complete (c072ced..1da5d8f) — BOM (GLM Flash, 1ª). 134 testes no tidal. check.sh pendente do WIP da T8 (app) — fecha na verificação final. Créditos por faixa (items/credits) adiados, documentado.
- Task 5: complete (6097a99..af7d4ad) — BOM (GLM Flash, 1ª). 142 testes no tidal; busca v2 + sugestões; blank não requisita.
- T8 DONE 7a3187b f5ea535 (57 testes no app; geração/janelas/cache por conta/purge cirúrgico). Review (Opus): furo p/ as telas — página que falha fica Loading eterno, sem aviso nem retry. Fix round 1 → mesmo implementer: Loadable::Failed + refetch na revisita. Depois do fix: T10 (Home) pode despachar; T9 (sidebar) espera a T6 pousar (user_playlists).
- Task 6: complete (7e39605..ff97963) — BOM (Mistral Large 4, 1ª). 154 testes no tidal. Notas: recently-played com sinônimos tolerantes (payload não verificável no repo, stub no TidalFast — fumaça ao vivo dirá); favorites/ids descarta uuids (ok nesta fase).
- T8 fix round 1: d9ea396 ok (Loadable::Failed + refetch; invariante de geração pinado). Task 8: complete (9354f0a..d9ea396) — BOM (GLM 5.3, 1 fix). 59 testes no app; workspace 291.
- T9 dispatched: base dabe0e0, mistral/mistral-large-4 (N3). Sidebar viva + topbar com sugestões. T10 (Home) na sequência (mesmo crate).
- Task 9: complete (dabe0e0..ab4df56) — BOM (Mistral Large 4, 1ª). 63 testes no app; cache-first na sidebar; debounce exato de 1 requisição; Alt+setas verificado com foco no campo. Notas: overlay 'tocando' adiado (polish F4); sugestão de faixa → rota Search.
- Task 10: complete (875df34..ebf42d8) — BOM (Mistral Large 4, 1ª). 65 testes no app; RF5 pinado (cache pinta, viva vence, velha descartada); offline blank. Seções Recentes/Top faixas/Top artistas da Home → T11 (dono da track_table). Staff Picks = subconjunto editorial (vibes não exposto; aceito).
- Task 11: complete (e14d883..f03287e) — BOM (Mistral Large 4, 1ª). 70 testes no app. BUG REAL da T1 pego pelo teste de scroll fundo: merge_into descartava janelas contíguas pós-prefixo (re-pedido infinito >200 faixas) — corrigido com 2 testes de regressão no model.
- Task 12: complete (2f4a440..b0c8130) — BOM (GLM 5.3, 1ª). 78 testes no app; every_route_renders_a_view varre todas as rotas. Notas: Top artists da Home = artistas seguidos (v1 não tem endpoint; renomeável); discografia sem janelas de cards nesta fase; Play == Play top tracks (ruling).
- Revisão final de épico F3 (revisor fresco, mistral-large-4): 2 IMPORTANT + 8 MINOR. IMPORTANT verificados: (1) vazamento ENTRE CONTAS em memória (seções da Home e grids da Coleção não resetam no logout/login — cache em disco ok); (2) rolagem NÃO restaurada no voltar (encode existe, ninguém usa). Fix round → implementer da T8 (GLM 5.3): 1+7 (estado por conta), 2 (scroll por encode), 3-6 (tamanhos de imagem 403, query no log, duplicatas), 8-9 (leituras de disco fora da UI, allows). MINOR 10 (avisos PT na UI EN) → F7 i18n.
