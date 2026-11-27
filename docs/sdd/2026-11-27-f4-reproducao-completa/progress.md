# SDD ledger — plan: docs/superpowers/plans/2026-11-27-f4-reproducao-completa.md

Leis: labs/TidalFast/docs/_reference/queue.md (14 regras numeradas) + /tmp/opencode/f4-recon-playback.md
Rulings: resolução sob demanda (Resolver seam — fim do resolve-up-front da F2); EQ→F7; audio_tap não portado; constantes/curvas sim, mecânica egui não; play report default ON com toggle; crossfade default documentado pelo implementer.

## Pre-flight

| Par/Tarefa | Produz → consome | Achado | Ruling |
|---|---|---|---|
| T1-T3 (engine queue) | Track leve + Resolver seam | F2 Play{queue,index} morre; app atualiza callers | breaking change documentada |
| T4 → T11/T12 | rádio/letras/créditos | ok | — |
| T5 → Settings | report_plays (default true) | serde default | ok |
| T6 → Settings | crossfade_secs | default 0 (off) até confirmar paridade TidalFast | ok |
| T7 → T1/T2 | BlockedSet/ContentFilter no queue | engine precisa aceitar SetBlocked | ok |
| T8 → edita via app (T10 SaveQueueAsPlaylist precisa do add_tracks) | ok |
| T9 → engine snapshot (T3) + state dir | ok |
| deps novas | nenhuma prevista | conferir | ok |

## Tarefas
- F4 T1 dispatched: base 12936cf, mistral/zai-glm-5-3 (N4). Fila com contexto/ordem/avanço + Resolver seam (fim do resolve-up-front da F2).
- F4 T1 complete (commits 12936cf..9995b40, tests: `nix develop -c cargo test -p tidalgpui-engine -p tidalgpui` → 82+60+4 ok, 0 fail; `scripts/check.sh` → 0). TDD: 38 testes falhando nos stubs `todo!()` da fila (as mensagens citam as regras) antes da implementação; 60/64 verdes depois.
- F4 T1 Ruling: app adaptado no MESMO commit do engine — sem ele o main não compila (o Play{queue,index} foi removido); o segundo commit `fix(app):` não se aplica. play_ids resolve metadados (catálogo+playbackinfo p/ actual_quality) e manda Load{context_uri:"list:<ids>"}; TidalResolver faz playback_info sob demanda — duplicidade de playbackinfo documentada como placeholder (a ligação completa é tarefa posterior).
- F4 T1 Ruling: `view` ganhou o parâmetro `blocked` (a assinatura do plano dizia `view(&mut self, limit)` mas a semântica r.13 exige filtrar bloqueadas e o modelo é puro — os bloqueios não moram na fila); `&self` no lugar de `&mut`. Custo se errado: painel listando bloqueadas (T10 herda o contrato certo).
- F4 T1 Ruling: `partial: Option<usize>` guarda o índice no CONTEXTO da faixa começada cedo; marcado por `load` quando o começo é nomeado e o contexto é só ela (a marca distingue "o resto vem" de "single de verdade" pelo fluxo do app, que sempre manda contexto completo); limpo por `place`. Custo: um contexto de UMA faixa nomeada + Repeat all não dá volta até `place` — inalcançável pelo app atual (sem UI de repeat), o fluxo de carregamento por páginas é T3.
- F4 T1 Ruling: r.5 (tocar linha da fila) pinnada via Start::Index no contexto — o clique em linha de Playing next precisa do painel (T10); RemoveFromQueue cobre Next up (r.11 parcial), o X de Playing next vem com o painel.
- F4 T1 Ruling: corrida do despertar do hold — schedule_retry agora ANTES do emit(Held) (quem vê o evento pode adiantar o relógio com o prazo já registrado); a F2 tinha a mesma corrida latente. Custo se errado: flake no teste do hold (apareceu 1× antes da correção).
- F4 T1 Ruling: testes de fila com SLOW_PACE (20 ms/write — o mesmo dos testes do app): a 1 ms os comandos do teste corriam contra o fim natural (~15 ms) e flakes apareceram sob carga paralela.

- Task 1: complete (12936cf..9995b40) — BOM (GLM 5.3, 1ª). 24 testes pinando as regras; Resolver seam no lugar; app adaptado mecanicamente (playbackinfo 2x até o rewiring — anotado); view com blocked (r.13).
- Task 2: complete (6d1206f..928427d) — BOM (GLM 5.3, 1ª). 10 pinos (shuffle uniforme c/ chi-square, ISRC/explicit-clean dedupe, recentes, janela repeat-all, autoplay por estação). Carry-forward: model::Track ganha isrc (DTO) — vai na T4. app ignora NeedAutoplay até T4/T12 (sem regressão).
- T3 dispatched (engine): base f4df1a7, GLM 5.3 — snapshot/restore, loading-window, hold-vs-skip no resolve.
- T4 dispatched em paralelo (tidal+model): base f4df1a7, GLM Flash — rádio/mix/letras/créditos/ISRC (carry-forward da T2). app intocado (isrc no mapeamento = follow-up anotado).
- Task 4: complete (f4df1a7..7a4df80) — BOM (GLM Flash, 1ª). 186 testes tidal+model; workspace 367. Follow-up isrc no app aplicado pelo orquestrador (commit próprio). Ruling: lyrics sem palavras = instrumental (TidalFast devolve None) — documentado.
- Task 3: complete (f4df1a7..da4a0d3) — BOM (GLM 5.3, 1ª). 87+4 testes engine; 22 execuções estáveis. Command::Place é o contrato p/ T9; edges documentados. ENGINE CORE DA F4 COMPLETO (T1-T3).
- T5 dispatched (app, com transporte mínimo no tidal): mistral-large-4 — play report com fila em disco.
- T8 dispatched em paralelo (tidal, arquivo novo): mistral-large-4 — edição de playlist com etag. Coordenação: T5 pode tocar api.rs (transporte); T8 fica em arquivos novos + retry.
- Task 8: complete (613ab5a..6100824) — BOM (Mistral Large 4, 1ª). 184 testes no tidal; staging seletivo respeitou o agente concorrente; zero deps novas (image/md-5 já no lock). Notas: send_raw duplicado (unificar depois); coverArt PATCH = shape da referência (fumaça dirá).
- Task 5: complete (613ab5a..0276aac) — BOM (Mistral Large 4, 1ª). 101+189 testes; lote ≤10, 30s/meia, seek stop+start, fila per-conta em disco, backoff, flush no quit. Notas: set_enabled/flush test-only até a UI de ajustes (F7); sourceType mapeado (tabela no relatório).
- T6 primeira tentativa: ERRO (orçamento da sessão do agente esgotado) com WIP não-compilável — DESCARTADO (árvore limpa, engine 87+4 verde). Decisão: T6 dividida — T6a crossfade+limiter (mistral-large-4, em voo) e T6b adaptativo depois.
- RULING DO AUTOR (27/nov): orçamento $30; APENAS mistral/zai-glm-5-3-flash e mistral/deepseek-v4-1-flash-1017 daqui em diante. mistral-large-4 e zai-glm-5-3 FORA (inclui revisores). Regra: tarefa simples com base pronta → GLM Flash; tarefa longa com código de referência existente → DeepSeek Flash. T6a em voo com large-4 foi mandada PARAR e descartar.
- RULING DO AUTOR (27/nov, complemento): esforço #max — todos os despachos GLM Flash e DeepSeek Flash usam a variante #max a partir de agora (T6a em voo ficou no default; não vale re-dispachar por cima do custo já pago).
- T6a DONE 4e4749e 286d372 (DeepSeek Flash default, 8 pinos; engine 102). Review (Opus): fade >3 s morre em silêncio (anel do outgoing congela; TidalFast alimenta até o fim). Fix round 1 → mesmo implementer, agora com #max (ruling do autor em vigor).
- T6a fix round 1: e5f375f ok (outgoing vivo no fade; +3 bugs colaterais: promote_next, limiter entre blocos, normalização ±1 que mutava). Task 6a: complete (5774210..e5f375f) — BOM (DeepSeek Flash, 1 fix). Engine 103.
- Task 6b: complete (7c9c3d3..382b759) — BOM (DeepSeek #max, 1ª). Engine 110, app 105. Up = taxa+17,6% (escada fora do engine); pré-carregada mantém o degrau (sugestão vale p/ a seguinte); adaptativo sempre ligado (paridade).
- Task 7: complete (389e536..9f2f239) — BOM (DeepSeek #max, 1ª). Mutation checks nos testes; bloqueio otimista + filtro E/AI; diálogo completo e wiring ao vivo de Settings → F7.
- Task 9: complete (113c151..98a73a8) — BOM (GLM Flash #max, 1ª). 5 pinos; app 123. Notas: restore-window no resolver p/ faixa morta da barra; snapshot síncrono no quit (limitado; spawn_blocking depois se pesar); contexto não-list restaura parcial até T10/T12.
- RULING modelos (complemento): FORMA CORRETA (sonda OK): **meta/muse-spark-1.3-contributor#xhigh** — o '-contributor' é parte do ID do modelo ativo; meta/muse-spark-1.3 (sem contributor) está INATIVO. Telas grandes e revisão final de épico = Muse contributor #xhigh.
- Task 10: complete (ffe217a..ffb9460) — BOM (DeepSeek #max, 1ª). 6 pinos do painel; seams engine: SkipToNextUp/RemoveQueued/ReorderQueued/ReplayHistory. Save-as-playlist fora (sem create_playlist); contextos list: genéricos até T11/T12 mandarem contexto real.
- Task 11: complete (1605a2f..f9871c6) — BOM (DeepSeek #max, 1ª). 142 testes no app. BÔNUS CRÍTICO: AppHttpClient (set_http_client) — SEM ele toda capa remota do app falhava silenciosamente (F3 renderizaria sem capas no fumaça). Rotação = filmstrip 3° pré-renderizado + tilt parallax (GPUI sem filtros/afins) — documentado. Flake do queue_session consertado.
- Task 12: complete (bb45186..7eae32c) — BOM (Muse contributor #xhigh, 1ª). 153 testes no app; smoke 124 (verificado pelo orquestrador; o 101 do agente era sem display). NeedAutoplay LIGADO no app com geração (o 'engine já continua estações' do brief era falso — corrigido). Save-radio fora (sem create_playlist); side panel fora (aba basta). Flake do queue_session 1/4 → foco do revisor.
- Revisão final de épico F4 (Muse contributor #xhigh): 3 IMPORTANT + 9 MINOR. I1: teste do sign-out era copiado do de restore — não testava nada (honestidade). I2: contexto real das páginas nunca chega ao engine (list: sempre; Playing-from sem nome; play report sempre TRACK; linha clicada resolve tudo antes de soar — contra §21-44). I3: causa-raiz do flake = timer do save no executor de fundo vs relógio falso do foreground. Fix round: DeepSeek #max (I1-I3 + M1/M2/M3/M5/M6/M9; M4/M7/M8 carry-forwards anotados).
