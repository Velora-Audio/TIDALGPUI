> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# SDD ledger — plan: docs/superpowers/plans/2026-11-26-f2-tocar.md

Spec: docs/superpowers/specs/2026-11-26-tidalgpui-design.md (roadmap linha F2)
Levantamentos: /tmp/opencode/f2-recon-talune-audio.md, /tmp/opencode/f2-recon-tidalfast-playback.md
Bases: engine/saída = Talune (traits push/pull, gapless por segmento, EPIPE, zero cpal); comportamento de erro/downgrade/UX = TidalFast; DRM recusado SEMPRE (ambos concordam).
Rulings: sem resampler no F2 (plug/PipeWire converte; exclusivo F5 revisita); store/cache em disco → F6; logout PARA a reprodução; preload da próxima a 15 s do fim (TidalFast) e não 30 s (Talune).

## Pre-flight

| Par/Tarefa | Produz → consome | Achado | Ruling |
|---|---|---|---|
| T1→T2,T3,T5,T6 | Output/Factory/PcmBuffer/StreamParams/FakeOutput | ok | — |
| T2→T6 | AlsaFactory("default") | ok | exclusivo hw: é F5 |
| T3→T5,T6 | decode/DecodedStream/PcmRing/Container | ok | — |
| T4→T6 | playback_info/PlaybackManifest/ApiError::StreamProtected | T4 depende de T3? NÃO: manifestos só parsing | ok |
| T5→T6 | EngineHandle/Command/Event/Fetch | Fetch síncrono; app usa runtime block_on | ok |
| T6→T7 | Player/PlayerState | Player precisa do catálogo track() (F1) | ok |
| T4,T5 | ordem | T4 e T5 independentes entre si (manifest vs engine) | podem paralelizar se necessário |
| Fixtures decode | mp4/flac/adts | copiar dos testes do Talune/TidalFast | dados |
| symphonia MPL-2.0 | THIRD-PARTY na T3 | MPL exige aviso de código-fonte modificado | ok |

## Tarefas
- T1 dispatched: base db766f8, mistral/zai-glm-5-3-flash (N2)
- Task 1: complete (db766f8..2abd6df, review clean) — BOM (GLM Flash, 1ª). 8 testes; FakeStats expõe instantes p/ teste de pausa da T5.
- T3 dispatched em paralelo (crate engine + root deps + THIRD-PARTY): base 5be6564, mistral/zai-glm-5-3 (N4)
- T4 dispatched em paralelo (crates tidal/model, SEM root Cargo.toml p/ não colidir com T3): base 5be6564, mistral/mistral-large-4 (N3)
- T2 (ALSA, toca root Cargo.toml) espera T3 ou T4 terminar p/ evitar corrida no mesmo arquivo.
- Task 4: complete (5be6564..c2e2c22, review clean; check.sh workspace fica verde na revisão da T3 — WIP dela na árvore) — BOM (Mistral Large 4, 1ª). Nota: sem latch manifests_protected (1 retry OpenAPI por faixa recusada; latch se pesar).
- Task 3: complete (5be6564..27f2ec2, review clean; check.sh workspace 0 confirma T3+T4) — BOM (GLM 5.3, 1ª). Carry-forwards T5: PcmRing em Mutex; trim de MP4 fragmentado (moof) pode exigir a varredura do Talune se o fumaça mostrar clique na fronteira DASH.
- T2 dispatched: base 04d5c73, mistral/mistral-large-4 (N3). Root Cargo.toml livre (T3/T4 pousaram).
- Task 2: complete (04d5c73..2d489b0, review clean; live PipeWire ok 0.57s) — BOM (Mistral Large 4, 1ª). Nota: alsa-lib já estava no flake.
- T5 dispatched: base b725654, mistral/zai-glm-5-3 (N4). Coração da fase: thread de comandos, fila, gapless, pular-vs-segurar, DASH, seek.
- Licenças: auditoria completa (909 pacotes) arquivada em docs/reference/auditoria-licencas.md — zero GPL estrito, 8 MPL-2.0. Commit próprio.
- Task 5: complete (b725654..391c002, review clean; 8/8 testes do plano; thread estaciona em recv()) — BOM (GLM 5.3, 1ª). Carry-forwards: decode progressivo → F3/F4; erro de dispositivo = Stopped sem variante; seek HttpFile O(faixa).
- T6 dispatched: base ae3295b, mistral/zai-glm-5-3-flash (N2). Ponte app<->engine, --play, entidade Player com geração.
- Recon F3 (navegação) despachada em paralelo (leitura pura do labs): /tmp/opencode/f3-recon-navigation.md — front-load da próxima fase.
- T6 DONE 1a0f3e7 (32 testes no app; get_bytes no TidalApi sem retry — o engine é quem retenta; seam with_parts; logout para a reprodução). Review (Opus): Important — resolve aborta a fila num id morto; política é pular. Fix round 1 → mesmo implementer.
- T6 fix round 1: 7c44953 ok (pula na resolução; todos falhos = sem Play). Task 6: complete (ae3295b..7c44953) — BOM (GLM Flash, 1 fix). 34 testes no app.
- T7 dispatched: base dee2add, mistral/mistral-large-4 (N3). Última tarefa da F2: player bar funcional + quality pill.
- Nota: skill dir dos scripts mudou (plugin atualizou): /home/gusmunix/.cache/opencode/npm/git-superpowers-0958a5557860/1795474973073/node_modules/superpowers/skills/subagent-driven-development
- Task 7: complete (dee2add..1f92f3d, review clean) — BOM (Mistral Large 4, 1ª). Seek drag-preview com commit no soltar TESTADO com janela real (além do ruling da F1). 38 testes no app.
- Fumaça AUTOMÁTICO do orquestrador (conta real do autor, sessão restaurada do cofre): ./result/bin/tidalgpui --play 77646168 rodou 25-40s sem pânico; pipeline real completo (playbackinfo → stream → symphonia decodificando aos 13s); PipeWire confirma 1 cliente do app (áudio fluindo); CPU 13% tocando Lossless. Fonte: WARN benigno do .SystemUIFont (probe do gpui; Hanken cobre a UI).
- Pendente do autor (de ouvido/olho): pausa com CPU 0 no clique, troca de faixa sem lacuna (--play id1,id2), pill com a qualidade REAL, seek/volume pelo bar.
- Fumaça AUTOMÁTICO do orquestrador (conta real, sessão restaurada do cofre): `--play 77646168` rodou sem pânico; pipeline real completo (playbackinfo → stream → symphonia decodificando aos ~13 s); PipeWire confirma 1 cliente do app (áudio fluindo); CPU 13% tocando Lossless. WARN benigno do .SystemUIFont (probe do gpui; a Hanken cobre a UI).
- Pendente do autor (ouvido/olho): pausa com CPU 0 no clique, troca sem lacuna (--play id1,id2), pill com a qualidade REAL, seek/volume no bar.
- Revisão final de épico F2 (revisor fresco): 1 IMPORTANT + 8 MINOR. IMPORTANT verificado: Debug do engine carrega URL assinada. MINORs: 429→Permanent no app (confirmado bug de política); BTS drmData (recusa adicionada como defesa em profundidade apesar do nível resposta já fechar); corrida rate/frames na posição; DTOs de manifesto com Debug latente; allows stale; f2-notas.md (criada pelo orquestrador); fila velha ao falhar tudo; RAM de faixa inteira = ruling F6. Três fixes em paralelo: engine (GLM 5.3), app (GLM Flash), tidal (Mistral Large 4) — crates distintos.
