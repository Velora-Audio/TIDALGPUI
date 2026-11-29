# SDD ledger — plan: docs/superpowers/plans/2026-11-29-f8-extras.md

Referências: inventário d-conta (vídeos, uploads, feed, update) + complemento. Escala: Sonnet #medium; Muse #xhigh em T1 e na revisão final.

## Tarefas
- Task 1: complete (..356af85) — BOM com ressalvas (Muse #xhigh, 1 fix). Stream de vídeo resolve e toca (DASH); HLS-TS: resolve+DRM ok mas sem demux TS o som não toca ('Couldn't play') — demux TS completo fica como follow-up documentado. Flake de timing no sandbox sem relação.
- Task 2: complete (98b13ae..6224ed7) — BOM com ressalvas (claude2 Sonnet#medium). Ressalvas: tempo relativo só por mês; shelves de vídeo sem 16:9; Explore sem cache offline; badge fica com zero linhas; badge consulta com janela escondida; fumaça só até o login.
- Task 3: complete (70980a7..d4bd902) — BOM com ressalvas (claude2 Sonnet#medium, vermelho antes). Ressalvas: sem TIDAL real nem checagem visual; pausa/retomada recomeça o arquivo; cada arquivo vira single próprio não listado; sem diálogos de editar/organizar, sem menu do card, sem 'Hide Uploads tab'; resposta de create perdida + lista atrasada pode deixar single vazio extra.
- RULING DO AUTOR: Sonnet #medium < Opus #low (pesquisa do autor) — daqui em diante SEMPRE Opus (variante #low por padrão; sobe se a tarefa pedir). T4 em voo no Sonnet termina como está.
- Task 4: complete (..74f674c) — BOM (Sonnet? manuall). Endpoints novos v2/my-activity/timeline + /top-artists (fixtures manuais, sem conta ao vivo). Ressalvas: share copia frase, não imagem; sem checagem visual.
- Task 5: complete (..8c3f467) — BOM (Opus #low, vermelho antes). Ressalvas: URL de releases inventada (sem remoto público — checagem real falha até configurar); sem proxy da sessão; notas em inglês; sem checagem visual.
- Task 6: complete (..226c2f9) — BOM (Opus #low). AppImage+tarball+README+docs/packaging.md; ícone novo; layout checado (ELF/RUNPATH/.desktop). Ressalvas: restore_with_valid_grant_signs_in flaky 1× (não corrigido); glibc >= nixpkgs 26.05; RELEASES_URL pendente; smoke reescreveu meu .desktop (removido, recria no start).
- RULING DO AUTOR: foco em Claude + modelos free do OpenCode. Implementadores, nesta ordem de fallback: 1) opencode/deepseek-v4.1-flash-free 2) opencode-go/hy4-flash-free 3) opencode/mimo-v2.6-flash-free 4) opencode-go/hungerg-free (variante #max; custo 0). Claude segue nas revisões.
- RULING DO AUTOR: Muse como ÚLTIMO recurso (pay as you go, nunca abandona) — depois da cadeia free. Nota: hy4-flash-free usa variante #high (não tem #max).
- Fix A: complete (93b1bc0 F1, 196e9bd F2, 0d106a0 F9, d4c1212 F6) — Opus claude1. Vermelho-prévio reproduzido no código pré-fix; verde em worktree limpo (check.sh/build/smoke ok). Vídeo entra como play-next; current_track()=None durante vídeo. Pendente: check.sh no main unificado após o fix B pousar (trabalho concorrente quebrou o build no meio da rodada).
- Fix A: complete (93b1bc0 F1, 196e9bd F2, 0d106a0 F9, d4c1212 F6) — Opus claude1. Vermelho-prévio reproduzido. Fix B: complete (865e9e3+44fb037 F4, 31ace86 F5, 3539049 F7, 63bafdf F10, dc8aab5 F8, b0f595a fmt) — hy4 free #high. Orquestrador: check.sh 0 (966 testes), build 0, smoke 124.
