# Ledger de vereditos

| Data | Fase/Tarefa | Nível/Modelo | Tentativa | Veredito | Motivo |
|---|---|---|---|---|---|
| 2026-11-26 | F0/T1 workspace+Nix | N2 zai-glm-5-3-flash | 1 (+1 fix) | BOM | check.sh e nix build verdes; fix: nomes X11 obsoletos |
| 2026-11-26 | F0/T2 tokens TIDAL | N1 deepseek-v4-1-flash-1017 | 1 | BOM | todos os valores conferem com o plano; TDD com RED/GREEN |
| 2026-11-26 | F0/T3 fonte+ícones+tema | N3 mistral-large-4 (reserva: Antigravity desativado) | 1 (+1 fix) | BOM | tema dos tokens ok; fix: rust-embed no lugar de lista manual de ícones, Feather MIT no THIRD-PARTY; teste de fonte ignorado (NoopTextSystem) |
| 2026-11-26 | F0/T4 janela+esqueleto | N3 mistral-large-4 (reserva) | 1 (+1 fix) | BOM | seguiu o plano; fix por defeito do plano (layout web → desktop); 2 minors adiados p/ F2 |
| 2026-11-26 | F0/revisão final | Opus 5.5 (revisor) | 1 | COM CORREÇÕES | 0 crítico, 1 importante (paleta global), 6 menores |
| 2026-11-26 | F0/leva final | N3 mistral-large-4 | 1 | BOM | paleta global, prefixo tidal/ nos ícones, teste real da fonte, titlebar macOS (só por leitura) |

## Decisões do orquestrador na F0

- T1: `.superpowers/` no .gitignore (scratch fora do git).
- T3: teste de registro da fonte ignorado (NoopTextSystem); substituído na leva final por teste que lê o nome da família do TTF.
- T3: Hydrogen indisponível (conta Antigravity desativada por ToS); reserva Mistral Large 4 em N3 daqui em diante.
- T4: plano descrevia o layout do tidal.com; corrigido para o app desktop (§3, §4, §11, §15).
- Adiado p/ F2: borda da sidebar cruzando o player bar; tom do player bar mais claro que a referência.
- Adiado p/ F3: padding inferior da lista de playlists da sidebar sob o player bar.
- Adiado p/ F7: `#![allow(dead_code)]` em tokens.rs.
- Não reescrever: commits fa50c09 (flake sem Cargo.lock ainda) e e90cd1b (check.sh + THIRD-PARTY juntos).
- Pendente na F1: conferir se os pesos 500/600/700 da Hanken variável renderizam distintos; senão, instâncias estáticas.
- macOS/Windows: roteiro em docs/testing/f0-macos-windows.md, a cargo do autor.
| 2026-11-26 | F1/T1 diretórios+gravação atômica | N2 zai-glm-5-3-flash | 1 | BOM | TDD ok; temp limpo em erro |
| 2026-11-26 | F1/T2 cofre de segredos | N3 mistral-large-4 | 1 | BOM | backends por alvo, thread dedicada, verificação por releitura, teste ao vivo no KWallet |
| 2026-11-26 | F1/T3 tipos do domínio | N1 deepseek-v4-1-flash-1017 | 1 | BOM | tipos e testes conforme plano |
| 2026-11-26 | F1/T4 auth: config, grant, PKCE, refresh, test server | N3 mistral-large-4 | 1 (+1 fix) | BOM | 31 testes; fix: Debug vazava tokens/secret |
| 2026-11-26 | F1/T5 device code | N3 mistral-large-4 | 1 | BOM | 39 testes; tempo pausado; cancel/slow_down/429/expired |
| 2026-11-26 | F1/T6 tokens + pipeline HTTP | N4 zai-glm-5-3 (reserva Neon) | 1 | BOM | 66 testes; refresh único verificado 8x; cooldown 429 comum |
| 2026-11-26 | F1/T7 conta | N2 zai-glm-5-3-flash | 1 | BOM | fixtures com valores concretos; helper de teste reutilizável |
| 2026-11-26 | F1/T8 catálogo + fix paginação | N2 zai-glm-5-3-flash | 1 (+1 fix) | BOM | 88 testes; has_more pela janela do TIDAL, não pelos itens filtrados |
| 2026-11-26 | F1/T10 settings.json | N2 zai-glm-5-3-flash | 1 | BOM | 14 testes; Debug sem segredos; proxy inválido = erro, nunca direto |
| 2026-11-26 | F1/T9 busca | N2 zai-glm-5-3-flash | 1 | BOM | 91 testes; consulta em branco não faz requisição; teto 100 |
| 2026-11-26 | F1/T11 runtime + sessão | N4 zai-glm-5-3 | 1 | BOM | spawn_blocking no cofre; geração guardada nos dois lados; restauração com grant recusado apagado |
| 2026-11-26 | F1/T12 tela de login + conta no topo | N3 mistral-large-4 | 1 | BOM | janela real + teclas no teste; avatar com popover e logout |
| 2026-11-26 | F1/epic revisão final + fix TOCTOU do cofre | mistral-large-4 (revisor) + zai-glm-5-3 (fix) | 1 | BOM | 1 Important + 4 Minor: corrida cofre x geração corrigida com trava única; settings.json 0600 | 
| 2026-11-26 | F1/épico FECHADO | — | — | BOM | 12/12 tarefas; 132 testes; check.sh/nix build/smoke verdes; revisão final com 1 Important corrigido (TOCTOU cofre); fumaça ao vivo: login PKCE validado pelo autor na conta real; restauração/logout/device/pesos = checagens visuais rápidas na próxima abertura (roteiro em docs/testing/f1-macos-windows.md); KWallet ao vivo ok |
| 2026-11-27 | F2/T1 saída de áudio + fake | N2 zai-glm-5-3-flash | 1 | BOM | traits portados do Talune; Debug sem PCM |
| 2026-11-27 | F2/T4 playbackinfo + manifestos | N3 mistral-large-4 | 1 | BOM | DRM recusado antes de URL; downgrade visível; Debug sem URLs |
| 2026-11-27 | F2/T3 decode + anel de PCM | N4 zai-glm-5-3 | 1 | BOM | symphonia+rusty_aac; 24-bit→S32; trim elst/iTunSMPB/mehd; teto 256 MiB |
| 2026-11-27 | F2/T2 ALSA Linux | N3 mistral-large-4 | 1 | BOM | EPIPE→prepare; pausa libera o dispositivo; live no PipeWire |
| 2026-11-27 | F2/T5 engine do player | N4 zai-glm-5-3 | 1 | BOM | gapless sem restart da saída; pausa estaciona; segurar 2s→15s vs pular; DASH recusa ContentProtection |
| 2026-11-27 | F2/T6 ponte do player + --play | N2 zai-glm-5-3-flash | 1 (+1 fix) | BOM | geração guardada; id morto pula, não mata a fila; get_bytes sem retry |
| 2026-11-27 | F2/T7 player bar + quality pill | N3 mistral-large-4 | 1 | BOM | drag-preview testado com janela real; pill com a qualidade REAL |
| 2026-11-27 | F2/epic revisão final + fixes | mistral-large-4 (revisor) + implementers | 1 | BOM | 1 Important (Debug com URL no engine) + 8 Minor: 7 corrigidos (Debug redigido com teste de vazamento; 429 volta a ser Transient; fila velha para; posição em átomo único; DTOs sem Debug; drmData no BTS; f2-notas.md), 1 aceito por ruling (RAM de faixa inteira → F6); BTS drmData era dupla-verificado e fechado por defesa |
| 2026-11-27 | F2/épico FECHADO | — | — | BOM | 7/7 tarefas; 210 testes; check.sh/build/smoke verdes; fumaça AUTOMÁTICO com conta real: --play 77646168 tocou Lossless pelo PipeWire (CPU 13%), sessão restaurada do cofre; pendente do autor: pausa-CPU-0 no clique, troca sem lacuna, pill visual (roteiro f2-notas.md) |
| 2026-11-27 | F3/T1 janelas + shelves + video | N1 deepseek-v4-1-flash-1017 | 1 | BOM | absorb sem buraco; pending sem duplicar; conhecido-vence anotado |
| 2026-11-27 | F3/T7 roteador | N2 zai-glm-5-3-flash | 1 | BOM | cap 60; encode estável; deep-link tidal:// sem rede |
| 2026-11-27 | F3/T2 home + shelves (+fix marcas) | N3 mistral-large-4 + N1 fix | 1 (+1 fix) | BOM | v2 cursor + fallback v1; badges preservados via ShelfCard |
| 2026-11-27 | F3/T3 artista completo | N2 zai-glm-5-3-flash | 1 | BOM | dedupe 1-versão-por-título; 3 filtros reais da v1 documentados; followers extra |
| 2026-11-27 | F3/T4 extras de álbum, mix, recomendações | N2 zai-glm-5-3-flash | 1 | BOM | review/créditos/shelves/mix header/recomendações; per-track credits adiado |
| 2026-11-27 | F3/T5 busca v2 + sugestões | N2 zai-glm-5-3-flash | 1 | BOM | top hit + did-you-mean + vídeos; blank sem requisição |
| 2026-11-27 | F3/T6 coleção e listas do usuário | N3 mistral-large-4 | 1 | BOM | favoritos/ids/playlists/folders/recentes/top; sinônimos tolerantes documentados |
| 2026-11-27 | F3/T8 store de páginas + cache de conta | N4 zai-glm-5-3 | 1 (+1 fix) | BOM | geração/janelas/cache por conta/purge; Failed com retry |
| 2026-11-27 | F3/T9 sidebar viva + topbar de busca | N3 mistral-large-4 | 1 | BOM | cache-first; debounce; teclas verificadas com foco |
| 2026-11-27 | F3/T10 Home com shelves e offline | N3 mistral-large-4 | 1 | BOM | cache-first pinado; offline blank; seções finais → T11 |
| 2026-11-27 | F3/T11 álbum + playlist + track_table | N3 mistral-large-4 | 1 | BOM | tocar da posição; janelas sem gap E2E; bug T1 (merge_into) corrigido com regressão |
| 2026-11-27 | F3/T12 artista, mix, coleção, busca | N4 zai-glm-5-3 | 1 | BOM | dispatch completo com teste; percent-decode; 3 filtros reais |
| 2026-11-27 | F3/epic revisão final + fixes | mistral-large-4 (revisor) + zai-glm-5-3 (fix) | 1 | BOM | 2 IMPORTANT (vazamento entre contas em memória; rolagem não restaurada) + MINOR 3-9 corrigidos (403 de imagens, query no log, duplicatas, disco na UI, allows); MINOR 10 (avisos PT) → F7 i18n |
| 2026-11-27 | F3/épico FECHADO | — | — | BOM | 12/12 tarefas; 316 testes; check.sh/build/smoke verdes; fumaça ao vivo do autor pendente (roteiro no plano F3: navegar e tocar de cada página, Home offline, cache entre contas); bug real T1 (merge_into) pego no caminho |
| 2026-11-27 | F4/T1 fila: modelo, ordem, avanço | N4 zai-glm-5-3 | 1 | BOM | 24 pinos de regra; Resolver sob demanda; duplicata na ocorrência clicada |
| 2026-11-27 | F4/T2 shuffle + recentes + autoplay | N4 zai-glm-5-3 | 1 | BOM | uniformidade testada; estação vira contexto; recent_plays.json ids+ISRCs |
| 2026-11-27 | F4/T4 rádio, letras, créditos, isrc | N2 zai-glm-5-3-flash | 1 | BOM | LRC multi-carimbo; instrumental por ausência; isrc ligado pelo orquestrador |
| 2026-11-27 | F4/T3 sessão da fila | N4 zai-glm-5-3 | 1 | BOM | restauração exata; rede fora segura posição; Place p/ T9 |
| 2026-11-27 | F4/T8 edição de playlist com etag | N3 mistral-large-4 | 1 | BOM | 412 retry 1x; remoção posicional em chunks; capa 256 KB base64; staging seletivo |
| 2026-11-27 | F4/T5 play report | N3 mistral-large-4 | 1 | BOM | lote SQS ≤10; 30s/meia; fila em disco per-conta; token nunca logado |
| 2026-11-27 | RULING modelos | autor | — | — | Orçamento $30; só zai-glm-5-3-flash (simples c/ base) e deepseek-v4-1-flash-1017 (longas c/ código de ref); large-4 e glm-5-3 fora, inclusive revisores |
| 2026-11-27 | F4/T6a crossfade + limiter | N1 deepseek-v4-1-flash-1017 | 1 (+1 fix) | BOM | equal-power 8 pinos; fade longo vivo; limiter bit-exato |
| 2026-11-27 | F4/T6b adaptativo entre faixas | N1 deepseek-v4-1-flash-1017#max | 1 | BOM | medidor 8s; nunca acima do pedido; escada no app |
| 2026-11-27 | F4/T7 bloqueios + filtro de conteúdo | N1 deepseek-v4-1-flash-1017#max | 1 | BOM | otimista c/ restore; E/AI cinza e fora do play; mutation checks |
| 2026-11-27 | RULING backport TidalGPUI → Talune | autor | — | — | Letras (LRCLIB+cache+LRC), engine F4 (crossfade/limiter/adaptive — já TIDAL-free por design), regras de fila e o material de referência GPUI alimentarão o Talune no futuro; um dia o Svelte dele porta para GPUI. Sem ônus nos briefs: nenhum requisito extra de portabilidade — só manter specs/docs salvos; o autor colhe o código direto quando quiser |
| 2026-11-27 | F4/T9 sessão de fila persistida | N2 zai-glm-5-3-flash#max | 1 | BOM | regra 9 inteira: pausado na posição, morta pula, por conta, debounce |
| 2026-11-27 | RULING fontes do Talune | autor | — | — | Monorepo mesclado em Velora Audio/labs/monorepo-candidate/talune é o MAPA p/ ports futuros (F5+) — NÃO REVISADO pelo autor, pode ter erros que os separados não têm; repositórios separados são a fonte revisada |
| 2026-11-27 | F4/T10 painel de fila | N1 deepseek-v4-1-flash-1017#max | 1 | BOM | 6 pinos; drag só em Playing next; QueueFollow; skip uma vez |
| 2026-11-27 | F4/T11 now playing | N1 deepseek-v4-1-flash-1017#max | 1 | BOM | abas Similar/Credits/Lyrics; backdrop animado; FIX latente: cliente HTTP das imagens do GPUI |
| 2026-11-27 | F4/T12 letras sincronizadas + rádio | meta/muse-spark-1.3-contributor#xhigh | 1 | BOM | LRCLIB c/ score e cache 30d; spring w11; estação como contexto; NeedAutoplay ligado no app |

### F4 — mapa regra→teste (saída do épico)

| Lei (queue.md) | Teste (nome vinculante) | Onde |
|---|---|---|
| r.1 fila mostra a ordem | `start_consumes_the_row` | `player_tests.rs` |
| r.2 Add to queue (duplicatas) | `queued_first_and_started_leaves` | `player_tests.rs` |
| r.3 tocada sai da fila | `next_removes_top_row_immediately` | `player_tests.rs` |
| r.4 lista anda na hora | `next_removes_top_row_immediately` | `player_tests.rs` |
| r.5 pular para linha / History | `skip_to_row_drains_above_keeps_below`, `history_click_replays_that_context`, `panel_click_next_up_skips_once` | `player_tests.rs`, `queue_panel/tests.rs` |
| r.6 load mantém a manual | `load_keeps_queued_and_clear_removes_only_them`, `clear_stashes_the_songs_for_readding` | `player_tests.rs`, `queue.rs` |
| r.7 Clear só a manual | `clear_removes_only_manual`, `clear_stashes_the_songs_for_readding` | `queue_panel/tests.rs`, `queue.rs` |
| r.8 resposta atrasada só completa | `next_while_loading_applies_when_known` | `player_tests.rs` |
| r.9 sessão da fila | `restore_resumes_paused_with_exact_order`, `played_not_replayed_after_restore`, `quit_and_restore_paused_at_position`, `missing_saved_track_skips_to_context_next`, `per_account_files_do_not_leak`, `signout_clears_queue_session` | `player_tests.rs`, `queue_session/tests.rs` |
| r.10 arraste só em Playing next | `drag_reorders_playing_next_only` | `queue_panel/tests.rs` |
| r.11 remover uma ocorrência | `remove_from_queue_leaves_one_occurrence` | `queue_panel/tests.rs` |
| r.12 fila local (sem plugin) | sem pino — ruling "fila é local"; M8 registrado | — |
| r.13 bloqueios passam na vez | `unnamed_start_skips_blocked`, `blocked_are_passed_over…`, `named_start_plays_even_when_blocked`, `repeat_all_skips_blocked…`, `autoplay_filters_blocked_and_recent` | `player_tests.rs`, `queue.rs` |
| r.14 filtro de conteúdo | `explicit_filter_greys_and_skips`, `content_filter_allows_by_default…`, `restore_fetch_applies_the_content_filter` (T12 fix) | `player/tests.rs`, `blocks.rs` |
| shuffle/dedupe/recentes/autoplay | `shuffle_plays_each_once`, `isrc_dedupe_across_merges`, `explicit_clean_same_recording`, `new_shuffle_avoids_recent`, `repeat_all_fresh_window`, `continue_with_becomes_station_context`, `shuffle_uniformity` | `queue.rs` |
| 2026-11-27 | F4/epic revisão final + fixes | meta/muse-spark-1.3-contributor#xhigh (revisor) + deepseek#max (fix) | 1 | BOM | 3 IMPORTANT (teste mentiroso do sign-out; contexto real das páginas — tocar na hora na linha clicada, Playing-from nomeado, sourceType honesto; causa-raiz do flake) + M1/M2/M3/M5/M6/M9 corrigidos; M4/M7/M8 carry-forwards F5 (resolve síncrono; playbackinfo duplo p/ pill; r.12 local) |
| 2026-11-27 | F4/épico FECHADO | — | — | BOM | 12/12 tarefas + revisão final; ~510 testes; fila = 14 regras do queue.md com mapa regra→teste no ledger; fumaça do orquestrador 124; pendências do autor: fila/painel/letras/now-playing/rádio ao vivo (roteiro no plano F4) |
| 2026-11-27 | RULING modelos (Mistral fora) | autor | — | — | Provider Mistral encerrado (zai-glm-5-3-flash e deepseek-v4-1-flash fora); execução, fixes e revisões só em meta/muse-spark-1.3-contributor#xhigh |
| 2026-11-27 | F5/T1 instância única | deepseek-v4-1-flash#max | 1 | BOM | lock+socket; verbos validados na fronteira; listener só enfileira |
| 2026-11-27 | RULING modelos (Claude 1) | autor | — | — | claude1/haiku-5-5 (simples c/ base) e claude1/sonnet-5-5 (longas c/ ref) entram; Muse contributor #xhigh p/ maior peso e revisões; só a conta claude1; consumo via claude-usage |
| 2026-11-27 | RULING sobra Mistral | autor | — | — | ~US$4 restantes: uma rodada flash (F5/T7 em zai-glm-5-3-flash#max); WIP descartado se a cota acabar no meio |
| 2026-11-27 | F5/T2 opener, handoff, tidal:// | claude1/claude-sonnet-5-5 | 1 | BOM c/ ressalvas | 2ª instância entrega em ~10 ms; fix do orquestrador: Exec no wrapper Nix |
| 2026-11-27 | PENDÊNCIA lacunas de paridade F3 | autor | — | — | Fora do plano F3 e não pegos nas revisões: ui/menus (menu ... e clique direito: Add to queue, Play next, Add to playlist, Go to artist/album), ui/dialogs (criar/editar/apagar playlist + create_playlist na API, que destrava Save queue/radio), ui/keys (só ctrl-b e alt-setas), ui/sticky, ui/page_options (parcial), bidi. Decisão do autor: terminar a F5 primeiro e decidir depois (auditoria de paridade + fase de lacunas sugeridas) |
| 2026-11-27 | RULING esforço Claude | autor | — | — | claude1 Sonnet/Haiku só com low/medium/high; padrão #medium em ambos (correção do autor) |
| 2026-11-27 | F5/T7 autostart + energia | zai-glm-5-3-flash#max | 1 | BOM | XDG atômico idempotente; inibidor delay só tocando; suspend salva a fila; oclusão = regra sem fio (GPUI sem evento) |
| 2026-11-27 | F5/T3 MPRIS | claude1/claude-sonnet-5-5#medium | 1 | BOM | visto no bus real do KDE; comandos filtrados por faixa; Seeked no seek |
| 2026-11-27 | F5/T4 bandeja + exit | claude1/claude-sonnet-5-5#medium | 1 | BOM | SNI+dbusmenu em zbus visto no Plasma; fix do pânico no quit; risco de logout anotado p/ revisão final |
| 2026-11-27 | F5/T5 ALSA exclusivo + reserva | meta/muse-spark-1.3-contributor#xhigh | 1 | BOM | ao vivo no hw:0,0 com reserva tomada e devolvida ao WirePlumber; pause libera |
| 2026-11-27 | F5/T6 seletor de saída + status | claude1/claude-sonnet-5-5#medium | 1 | BOM c/ ressalvas | status bit-perfect/fallback com motivo; restart limpo mantendo fila; volume de hardware → F7 |
| 2026-11-27 | RULING conta claude2 | autor | — | — | claude2 disponível com os mesmos modelos; despacho vai na conta com menos uso de sessão (claude-usage mostra as duas) |
| 2026-11-27 | F5/T8 modo compacto | claude1/haiku-5-5#medium + fix claude2/sonnet-5-5#medium | 1 (+1 fix) | BOM | 1ª versão presa em 960×600 (min size do Wayland) pega ao vivo; agora janela própria trocando com a principal |
| 2026-11-27 | F5/epic revisão final + fixes | meta/muse-spark-1.3-contributor#xhigh (revisor) + claude2/sonnet-5-5#medium (fix) | 1 | BOM | I1 logout/shutdown salva a sessão (inibidor delay + SIGTERM); I2 X da title-bar pela regra da bandeja; I3 flake com causa real (tick imediato apagava o arquivo); M1-M4 (log MPRIS, verbo play-tracks, timeout 500 ms na reserva, roteiro f5-macos-windows); código morto: manter os 4 |
| 2026-11-27 | F5/épico FECHADO | — | — | BOM | 8/8 tarefas + revisão; vistos ao vivo no KDE: 2ª instância, MPRIS no bus, bandeja no Plasma, hw:0,0 exclusivo com reserva devolvida ao WirePlumber, janela compacta, SIGTERM salvando; mac/win = roteiro docs/testing/f5-macos-windows.md; carry-forwards: oclusão sem fio (GPUI), volume de hardware (F7), compacto sem capa/fade/heart (M5), shutdown cancelado fecha o app, logout real não testado |
| 2026-11-27 | RULING ordem pós-F5 | autor | — | — | Fase curta de lacunas de paridade (F3.5) ANTES da F6 |
| 2026-11-27 | RULING downloads (F6) | autor | — | — | Downloads por conta (pasta 0700), inacessíveis deslogado e de volta no login; sem exportação; sem checagem online periódica (paridade TidalFast) |
| 2026-11-27 | F3.5/T1 escrita na API | claude2/claude-haiku-5-5#medium | 1 | BOM | favoritos, follow, criar/renomear/apagar playlist, pastas; cache de ids atualizado |
| 2026-11-28 | F3.5/T2 avisos, título, atalhos | claude2/claude-sonnet-5-5#medium | 1 | BOM | 7 pinos; atalhos não roubam digitação; spec = inventário a-shell §2/§22 |
| 2026-11-28 | F3.5/T3 curtir e seguir | claude2/claude-sonnet-5-5#medium | 1 | BOM | otimista c/ rollback e geração por item; tecla B; achou bug antigo de tabela com altura 0 |
| 2026-11-28 | F3.5/diagnóstico | claude2/claude-sonnet-5-5#medium | 1 | BOM | bug REAL da F3: tabelas de faixa sem altura (páginas sem faixas) + painel da fila travando rolagem — corrigidos; 404 era id velho da fixture |
| 2026-11-28 | F3.5/flake adaptativo | claude1/claude-sonnet-5-5#medium | 1 | BOM | causa real: fetch instantâneo = 0 µs descartado; mínimo 1 µs; 30/30 |
| 2026-11-28 | F3.5/T4 menu de contexto | claude1/claude-sonnet-5-5#medium | 1 | BOM | um construtor p/ tabela, barra e now playing; InsertNext no engine; condições do inventário |
| 2026-11-28 | F3.5/flake adaptativo 2 | claude1/claude-haiku-5-5#medium | 1 | BOM | causa real: decoder sem CPU seca o anel → starved → Down; ritmo realista + espera própria; 30/30 sob carga |
| 2026-11-28 | F3.5/T5 playlists | claude2/claude-sonnet-5-5#medium | 1 | BOM c/ ressalvas | Add to playlist + duplicatas, criar/editar/apagar, pastas, salvar fila/rádio; store compartilhado de playlists |
| 2026-11-28 | F3.5/T6 cabeçalhos, filtro, ordem | claude1/claude-sonnet-5-5#medium | 1 | BOM c/ ressalvas | Shuffle/coração/Share/More/Refresh, filtro, ordem por coluna, discos; desvios de medida anotados |
| 2026-11-28 | F3.5/T7 sidebar e coleção | claude2/claude-sonnet-5-5#medium | 1 | BOM c/ ressalvas | ordem/pastas/fixar persistidos por conta; Mixes & Radio; regressão do "…" nos cards → T7b |
| 2026-11-28 | F3.5/T7b menus de item | claude1/claude-sonnet-5-5#medium | 1 | BOM c/ ressalvas | álbum/artista/playlist/mix em cards e More; fecha a regressão do "…" |
| 2026-11-28 | F3.5/T8 seleção, barra fixa, tela cheia | claude1/claude-sonnet-5-5#medium | 1 | BOM c/ ressalvas | seleção por linhas exibidas; Delete só em playlist própria; Esc na ordem do inventário |
| 2026-11-28 | F3.5/epic revisão final + fixes | meta/muse-spark-1.3-contributor#xhigh (revisor) + claude2/sonnet-5-5#medium (fix) | 1 | BOM | I1 tetos silenciosos de 100 (fila, capa, contexto, salvar fila; + Play da página em 200 e Add to playlist em 100); I2 menu de faixa no painel da fila; I3 seleção limpa no sign-out; M2-M6 |
| 2026-11-28 | F3.5/épico FECHADO | — | — | BOM | 9 tarefas (8 + 7b) + diagnóstico (bug REAL da F3: páginas sem faixas) + 2 flakes com causa real; 719 testes; 18 lacunas → 8 fechadas, 7 parciais, 3 abertas; NADA visto na tela por pessoa (autor ausente/tela travada) — roteiro no plano F3.5 |
| 2026-11-28 | PENDÊNCIAS pós-F3.5 | — | — | — | (1) bug achado por leitura: contexto novo descarta metadados das faixas da fila manual (barra pode não atualizar) — corrigir no início da F6; (2) textos de aviso inventados aguardam ok do autor; (3) Liked Songs restaurada só com a 1ª página após reinício/troca de saída; (4) envio de todos os ids numa requisição só (limite do servidor não verificado); grids da Coleção sem virtualização (F6); visual dos botões (F7) |
| 2026-11-28 | F6/T1 library SQLite | claude1/claude-sonnet-5-5#medium | 1 | BOM | um banco por conta, migrações, thread própria, versão nova recusada sem tocar |
| 2026-11-28 | F6/T0 pendências da F3.5 | claude2/claude-sonnet-5-5#medium | 1 | BOM | metadados da fila manual preservados; restauração de Liked com todas as páginas e aviso de página falha |
| 2026-11-28 | F6/T2 escutas e estatísticas | claude1/claude-sonnet-5-5#medium | 1 | BOM | tabela listens, importação única do jsonl, dedupe local/remoto, report de estatísticas portado |
| 2026-11-28 | F6/varredura de flakes | meta/muse-spark-1.3-contributor#xhigh | 1 | BOM | runtime de testes com 8 workers; teste da rádio espera a página pronta; 20/20 sob carga |
| 2026-11-28 | F6/T3 favoritos em cache | claude1/claude-haiku-5-5#medium | 1 | BOM c/ ressalvas | dono compartilhado da library; sync sem apagar em falha; casos 400/404; cache só com ids (título/capa → T9/T10) |
| 2026-11-28 | F6/T4 salvar p/ depois + buscas recentes | claude2/claude-haiku-5-5#medium | 1 | BOM c/ ressalvas | API save-for-later (não verificada ao vivo), fila por item, 12 recentes; itens de menu na posição do inventário |
| 2026-11-28 | F6/T5 loja de downloads | claude1/claude-sonnet-5-5#medium | 1 | BOM | .part→fsync→rename→linha; reconciliação; pasta 0700 por conta; espaço livre pelo ancestral existente |
| 2026-11-28 | F6/T6 baixador | meta/muse-spark-1.3-contributor#xhigh | 1 | BOM | streaming com Range e timeout de ociosidade; DASH montado decodifica; cancelar sem sobras; URL assinada nunca exposta |
| 2026-11-28 | F6/T7 fila de downloads | claude2/sonnet-5-5#medium + fixes claude1/haiku-5-5#medium | 1 (+2 fixes) | BOM | fila persistida, limites, cooldown, disco cheio, coleções mantidas; fixes contra apagar downloads (total ausente; vídeos; laço) |
| 2026-11-28 | F6/T8 reprodução local | meta/muse-spark-1.3-contributor#xhigh | 1 | BOM c/ ressalvas | LocalFile no engine; resolver da biblioteca sem requisição; filtro E/IA não aplicado ao local (→ T9) |
| 2026-11-28 | F6/T9 sessão offline | meta/muse-spark-1.3-contributor#xhigh | 1 | BOM c/ ressalvas | guarda offline no tidal; entra logado sem rede; contexto cai p/ baixados; escutas offline enfileiradas; filtro E/IA no local; favoritos com nome |
| 2026-11-28 | RULING modelos (retrabalho) | autor + orquestrador | — | — | Comparação de retrabalho (F5 em diante, contagem manual incluindo retrabalho achado depois): Haiku 3 em 7 trabalhos (~43%, em tarefas mais simples), Sonnet ~6 em 22 (~27%), Muse 1 em 6 implementações (~17%). Haiku SAI da escala; tarefas simples vão para Sonnet #medium |
| 2026-11-28 | F6/T10 páginas e saída | claude2/claude-sonnet-5-5#medium | 1 | BOM c/ ressalvas | Downloads/History/Save for Later; cinza offline; grids virtualizados; teste de saída verde com modo offline manual |
| 2026-11-28 | RULING mold revertido | autor + orquestrador | — | — | Sem ganho (toolchain Nix já usa LLD): workspace ~7s vs ~7s; bin ~5s vs ~4s; rebuild completo custou ~6-10 min; flake inalterado |
| 2026-11-28 | F6/epic revisão final + fixes | meta/muse-spark-1.3-contributor#xhigh (revisor) + mesmo (fix) | 1 | BOM | 4 IMPORTANT (I1 ordem offline por posição; I2 guarda de conta/era + reconcile; I3 ids persistidos, bloqueada pula offline; I4 listens.jsonl aposentado nunca reimportado) + 15 MINOR avaliados |
| 2026-11-28 | F6/épico FECHADO | — | — | BOM | 11 tarefas (T0-T10) + varredura de flakes + 4 IMPORTANT; 846 testes; check.sh/build/smoke verdes; pendente do autor: baixar álbum, cortar rede, reiniciar, tocar (roteiro no plano F6) |
| 2026-11-28 | F7/T0 pendências de áudio | claude2/claude-sonnet-5-5#medium | 1 | BOM c/ ressalvas | buffer/release/hardware fiados; mixer pode persistir após crash; HDMI/S/PDIF software |
| 2026-11-28 | F7/T1 tela de Ajustes | claude2/claude-sonnet-5-5#medium | 1 | BOM c/ ressalvas | seções, tema claro por tokens, layout estreito; mínimo 960→800; paleta/copy pedem ok |
| 2026-11-28 | F7/T2 EQ e AutoEq | meta/muse-spark-1.3-contributor#xhigh | 1 | BOM c/ ressalvas | EQ antes do limiter, bypass bit-exato; AutoEq starters aproximados |
| 2026-11-28 | F7/T3 filtro e bloqueados | claude2/claude-sonnet-5-5#medium | 1 | BOM c/ ressalvas | bloqueados gerenciáveis; filtro online+local; reativar não restaura derrubadas |
| 2026-11-28 | RULING escopo de port | autor | — | — | Portar a interface clone INTEIRA do TidalFast (egui→GPUI) e, em cada parte, trazer O QUE FOR MELHOR entre TidalFast e Talune (cada um faz melhor uma coisa — pegar o que é bom). SEM a interface Svelte do Talune: só a egui do TidalFast vira GPUI, com o melhor do núcleo de cada lado por baixo. UX/UI IDÊNTICO ao TidalFast (paridade visual e de comportamento; divergência só com decisão explícita do autor). Raízes canônicas: /home/gusmunix/Developer/Velora Audio (Talune), labs/TidalFast (UI egui de referência), labs/GPUI-KIT (framework) |
| 2026-11-28 | F7/T4 i18n pt-BR | claude2/claude-sonnet-5-5#medium | 1 (+1 fix) | BOM | 479 chaves EN+pt-BR; 14 locales semeados do TidalFast; troca de idioma sem restart |
| 2026-11-28 | F7/epic revisão final + fixes | meta/muse-spark-1.3-contributor#xhigh (revisor) + mesmo (fix) | 1 | BOM | 2 IMPORTANT (9 ajustes sem controle na UI, incl. report_plays ON sem interruptor; higiene do commit T4) + MINOR 3-9/11; M10 só registro |
| 2026-11-28 | F7/épico FECHADO | — | — | BOM | T0-T4 + fix; 891 testes; check.sh/build/smoke verdes; pendente do autor: copy nova (M7 F3.5 + toasts F6 + eq/playback), fumaça visual logada pt-BR/claro/estreita (roteiro no plano) |
| 2026-11-29 | F8/T1 vídeos e PiP | meta/muse-spark-1.3-contributor#xhigh | 1 (+1 fix) | BOM c/ ressalvas | trilha de vídeo + PiP; stream resolve; HLS-TS sem demux (follow-up) |
| 2026-11-29 | F8/T2 Explore e Feed | claude2/claude-sonnet-5-5#medium | 1 | BOM c/ ressalvas | badge por conta que limpa ao abrir; offline mostra última leitura; pill testado após (com mutação) |
| 2026-11-29 | F8/T3 uploads | claude2/claude-sonnet-5-5#medium | 1 | BOM c/ ressalvas | upload assinado + fila persistida com progresso/pausa/retry sem duplicar |
| 2026-11-29 | RULING modelos (Opus) | autor | — | — | Sonnet #medium sai; sempre Opus (padrão #low) — pesquisa do autor: Opus low > Sonnet medium |
| 2026-11-29 | F8/T4 My Activity | sonnet | 1 | BOM c/ ressalvas | tops/buckets/horas/streaks sobre F6; endpoints v2 novos sem conta ao vivo |
| 2026-11-29 | F8/T5 novidades e update | opus#low | 1 | BOM c/ ressalvas | once-por-versão; checagem manual sem download; URL de releases pendente |
| 2026-11-29 | F8/T6 empacotamento Linux | opus#low | 1 | BOM | AppImage+tarball via nix; ícone novo; smoke do agente sujou meu .desktop (removido) |
| 2026-11-29 | RULING modelos (free) | autor | — | — | Implementação só em free OpenCode, fallback: deepseek-v4.1-flash-free → hy4-flash-free → mimo-v2.6-flash-free → hungerg-free (#max); Claude nas revisões |
| 2026-11-29 | RULING Muse último recurso | autor | — | — | Muse (pay as you go) como último recurso, após esgotar a cadeia free |
| 2026-11-29 | F8/epic revisão final + fixes | Opus claude1 (revisor #medium) + fix A Opus + fix B hy4 free #high | 1 | BOM | 4 IMPORTANT (F1 stop+msg HLS; F2 namespace de faixa + PiP fecha; F4 video(id); F5 RELEASES_URL→None) + 7 MINOR (F6 PiP; F7 HLS morto; F8 AppRun export; F9 play-next; F10 guarda uploads; F4 parcial; F11 purchases adiado) |
| 2026-11-29 | RULING vídeo adiado (F3) | autor implícito + revisor | — | — | Reprodução de vídeo/PiP/HLS/TS adiada com honestidade: nenhum frame decodificado (só capa), todo vídeo real = HLS sem demux; vale recusa de DRM em todos os caminhos, páginas de vídeo com metadados e PiP como moldura. PiP removido das release notes |
| 2026-11-29 | F8/épico FECHADO (código) | — | — | BOM | 6/6 tarefas + revisão; 966 testes; check.sh/build/smoke verdes; pendente do autor: fumaça ao vivo (roteiro no plano F8): vídeo mostra capa + "não suportado", upload sobe, feed lê, update avisa, AppImage abre |
| 2026-11-29 | RULING Opus low em tudo | autor | — | — | Se os free derem problema, tudo em Opus low; conta com menos uso; se ambas toparem, Muse via console |
| 2026-11-29 | UI auditoria TidalFast x ours (Muse) | meta/muse-spark-1.3-contributor#xhigh | 1 | BOM | 145 superfícies; 7 P0 + 9 P1 + 3 P2; relatório /tmp/opencode/ui-parity-audit.md (arquivar em docs/reviews no fechamento) |
| 2026-11-29 | UI/P0 tabelas, shuffle, zoom | claude2/opus-5-5#low | 1 | BOM | tabelas antes de recs/créditos; Shuffle/Repeat ligados; duplo-clique sem zoom |
| 2026-11-29 | UI/P0 Max + busca | claude2/opus-5-5#low | 1 | BOM | Max no login PKCE com override manual; dropdown com scroll/Enter/linhas ricas/fora fecha |
| 2026-11-29 | UI/P0 sidebar DnD + coleção | claude2/opus-5-5#low | 1 | BOM | reorder/drop faixa/drop pasta; seções relidas ao reconectar; seguidas via endpoint novo |
| 2026-11-29 | UI/P1 capa + volume | claude1/opus-5-5#low | 1 | BOM c/ ressalvas | capa 160 na barra; ícone alterna mudo (mute=volume 0 — decisão pendente) |
| 2026-11-29 | UI/P1 setas + cabeçalhos | claude1/opus-5-5#low | 1 | BOM c/ ressalvas | setas com trava de eixo; badge com qualidade real do catálogo |
| 2026-11-29 | UI/P1 settings em abas + conta | claude1/opus-5-5#low | 1 | BOM c/ ressalvas | abas + filtro; Video/Storage/Updates/Advanced; menu da conta + Profile |
| 2026-11-29 | UI/P1 sorts + controles | claude1/opus-5-5#low | 1 | BOM c/ ressalvas | sidebar na ordem real do TidalFast; controles por plataforma fixados |
| 2026-11-29 | UI/P1 letras, glyph, Geist | claude1/opus-5-5#low | 1 | BOM c/ ressalvas | painel lateral com sync compartilhada; glyph genérico no rail; Geist estática 4 pesos (variável não interpola no GPUI) |
| 2026-11-29 | UI/P2 polimento | claude2/opus-5-5#low | 1 | BOM c/ ressalvas | shimmer 1.2s; busca 280→400; login 340+proxy; pílula Uploads e Go online ficam p/ lote final |
| 2026-11-29 | UI/pill Uploads + Go online | claude1/opus-5-5#low | 1 | BOM c/ ressalvas | tipo UPLOADS do TidalFast; botão recarrega a página |
| 2026-11-29 | UI/closeout mudo persiste | muse-spark#self | 1 | BOM | correio (mute=vol 0) decide a ressalva P1: volume_before_mute no settings, guardado nos 3 caminhos (barra/M/bandeja), boot reabre mutado; HandoffDeps; 1015 testes, check.sh verde |
| 2026-11-29 | UI/closeout search-play fix | muse-spark#self | 1 | BOM | faixa no dropdown da busca toca; vídeo abre a tela de vídeo (bec5f62^: 9545471, 5051368) |

## Paridade TidalFast→GPUI (branch feat/paridade-onda1, 22 commits T1-T50 + FIXs)

Review integral main..HEAD (d6437c4) em 2026-11-30: 137 arquivos, +20784/−3076. Tudo mapeia p/ T1-T50 ou FIX aprovado — nada fora do plano: `flake.nix` (+openh264 p/ T48 dlopen), `Cargo.lock` (+libloading/quick-xml/serde_json p/ T47/T48/T50), `.po` não-en/pt-BR só REMOVEM 2 chaves obsoletas (`artist.radio`, `home.top-artists`), texto novo só em `messages.rs` + `en.po` + `pt-BR.po`, `docs/recon/t41-*` (T41), `docs/reference/talune-*` (Onda 1b + FIX doc). Nenhum arquivo órfão.
| 2026-11-30 | paridade/Onda 1-1b T1-T10 + gaps + ref. Talune | — | 1 | COM RESSALVAS | base + shell/páginas; ressalva: literais de cor (hero.rs:99) quebram `theme::tests::light_theme_uses_tokens_not_literals` (teste da main, segue vermelho) |
| 2026-11-30 | paridade/Onda 2 T11-T19 álbum e créditos | — | 1 | COM RESSALVAS | item_menu/playlist_menu/track_table; ressalva: `dialogs::tests::refused_add_rolls_back_and_toasts` expira ("Add to playlist" não aparece em 5 s) — causa raiz não isolada |
| 2026-11-30 | paridade/Onda 3 T20-T24 artista + FIX-GAP | — | 1 | COM RESSALVAS | artist_section/cards; sem ressalva própria além das globais |
| 2026-11-30 | paridade/Onda 4 T25-T32 home e playlists + FIX-GAP | — | 1 | COM RESSALVAS | home/playlist/sidebar; ressalvas: literais (cards.rs:259-260, player_bar.rs:970, volume_popup.rs:15) no mesmo teste de tema; `selection::tests` ctrl/shift-click determinísticos (3º ctrl-click não alterna; `click_row` intacto no diff — a confirmar na base main) |
| 2026-11-30 | paridade/Onda 5 T33-T46 settings+engine + FIX-GAPs | — | 4 FIXs | COM RESSALVAS | settings fatiado, latency (T41+bancada), manifesto único, cache; FIXs: GAP Onda 5 (EQ tardio, proxy, metered), offline-abaixo-da-qualidade, doc Talune, clippy+metered — todos aprovados, escopo próprio |
| 2026-11-30 | paridade/Onda 6 T47-T50 vídeo + FIX-DASH | — | 1 FIX | COM RESSALVAS | T47 HLS/TS, T48 h264, T49 quadros no relógio do áudio, T50 capa animada, FIX-DASH (DASH no cache + sonda expirado-offline). Ressalvas: **Wels\*** (`h264.rs:17` — símbolos não ligados, `decode`→`Unsupported`, só capa fixa; soname nixpkgs por conferir); **ViewGate** (`video_cover.rs` — gate enabled&&decoder&&uuid sem pintura de quadro; com Wels\* fora, o caminho animado nunca pinta); **DASH-seek** (seek rebusca init+segmento ok; sem resume ENTRE invocações — recomeça do zero, documentado em `download.rs`; expirado depende de manifesto fresco do chamador) |
| 2026-11-30 | paridade/suíte no sandbox (T51-A) | muse-spark#self | — | COM RESSALVAS | engine 192/192 verde; app 602 passam + 11 falham: 7 handoff AMBIENTAIS (socket `PermissionDenied` no sandbox, `handoff/tests.rs:139`) + 1 tema REAL (acima) + 2 selection + 1 dialogs (acima, a confirmar na base). Backlog: ligar Wels\*, conferir soname, trocar literais por tokens, confirmar selection/dialogs na main, fumaça ao vivo com conta real (nenhuma onda verificou ao vivo) |
| 2026-12-01 | audio/CoreAudio mac (design+plan+impl) | muse-spark#self | 1 (+1 fix) | BOM | porte shared do talune-app; fix: contador tocado mora na saída (live test passou: frames consumidos de verdade); testes do crate 16/16 |
| 2026-12-01 | audio/WASAPI win (agente em worktree) | muse-spark#self | 1 (+1 ruling) | COM RESSALVAS | agente travou em !Send dos tipos wasapi; Ruling: `unsafe impl Send` justificado (MTA) + played monotônico; compile-check + clippy verdes no alvo Windows; fumaça de runtime a cargo do autor |
| 2026-12-01 | shell/marca losango + toggle macOS | muse-spark#self | 1 | BOM | toggle `<\|` após semáforos, losango como marca (2 arquivos por fill fixo), expandir na top bar com rail; teste do rail com ramo macOS |
