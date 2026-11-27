> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# SDD ledger — plan: docs/superpowers/plans/2026-11-26-f0-fundacao.md

Spec: docs/superpowers/specs/2026-11-26-tidalgpui-design.md
Branch: main (autor consentiu commits em main por tarefa aprovada)

## Pre-flight

| Par/Tarefa | Produz → consome | Achado | Ruling |
|---|---|---|---|
| T1 | workspace, check.sh, main hello | .gitignore não lista `.superpowers/` (workspace SDD) | Ruling: T1 adiciona `.superpowers/` ao .gitignore — scratch não pode ir ao git — custo nulo |
| T1→T2 | crate app → mod theme::tokens | ok | — |
| T2 | tokens + testes | `#![allow(dead_code)]` temporário; testes afirmam valores reais | ok |
| T2→T3 | tokens::color/typography → hex/hsla/tidal_dark | nomes batem | — |
| T3 | init, tidal_dark, AppAssets + testes | `registers_hanken_grotesk` depende do text system da plataforma de teste; pode não carregar fontes | Ruling: se a plataforma de teste não expuser fontes, implementer troca por verificação no app real e reporta DONE_WITH_CONCERNS — custo: um teste a menos |
| T3→T4 | init, hsla, AppAssets → main/shell | main de T1 usa gpui_kit::assets::Assets; T4 troca por AppAssets | ok |
| T4 | shell visual, sem teste automatizado | conforme guia GPUI-KIT | ok |

## Tarefas
- T1 dispatched: base 6c619a1, implementer mistral/zai-glm-5-3-flash (N2), session ses_de6cbc098ffeAHiy695ffbAl9R
- T1 review (Opus): spec ✅; check.sh 0 confirmado pelo controller. Important: xorg.* obsoleto (8 warnings no nix develop); nix build não verificado. Fix round 1 → mesmo implementer.
- T1 fix round 1: 1616f01 — libx11/libxcursor/libxi/libxrandr; nix build ok; ./result/bin/tidalgpui 124. Review re-check (Opus): ok.
- Task 1: complete (commits 6c619a1..1616f01, review clean) — veredito BOM (GLM Flash, 1 rodada de fix)
- T2 dispatched: base fd4017c, implementer mistral/deepseek-v4-1-flash-1017 (N1), session ses_de6b9c1f3ffejt0C0L7Fy4pHgc
- Task 2: complete (commits fd4017c..91dd3b6, review clean, Opus conferiu todos os valores) — veredito BOM (DeepSeek Flash, 1ª tentativa)
- T3 dispatched: base abd294c, implementer antigravity/gemini-4-hydrogen (N3; reserva mistral/mistral-large-4), session ses_de6b81166ffeADh3VYgElgZyp4
- T3: Hydrogen falhou antes de começar (conta Antigravity desativada por ToS; repo intacto). Ruling: reserva N3 mistral/mistral-large-4, mesmo prompt — custo: modelo diferente do planejado. Redispatch base abd294c.
- T3 (Mistral Large 4) DONE_WITH_CONCERNS 4f87521,9530daa. Review (Opus): tema ok; ignored font test aceito (NoopTextSystem). Important: lista manual de 99 ícones (→ rust-embed do guia GPUI-KIT); THIRD-PARTY sem Feather MIT. Fix round 1 → mesmo implementer.
- T3 fix round 1: a3b3789 (rust-embed + teste), b3ba24b (Feather MIT). Re-review (Opus): ok.
- Task 3: complete (commits abd294c..b3ba24b, review clean, 1 ignored test by ruling) — veredito BOM (Mistral Large 4 como reserva N3, 1 rodada de fix)
- T4 dispatched: base 4681528, implementer mistral/mistral-large-4 (reserva N3), session ses_de6ab2762ffehLr38STDoG0t1X
- T4 DONE (Mistral Large 4): 8474ae7 961a3f5 200c80e 5e8a1e3; check/build/run ok. Review (Opus, captura via spectacle vs readme-home-dark.jpg): implementer seguiu o plano; divergências vêm do PLANO.
  Ruling: plano T4 usou layout do tidal.com (§2/§3 web); spec manda seguir o app desktop (§3/§4/§11/§15) — corrigido em task-4-fix1-brief.md — custo se errado: uma rodada visual extra.
  Achados: barra do sistema + faixa TitleBar vazia (dupla), sidebar com itens antigos e sem borda, busca centralizada, play em círculo branco, seek sem tempos/accent, título Home. Fix round 1 → mesmo implementer.
- T4 fix round 1: 3b57d37 d2f2fe0 bb8b202 0c9afc8. Re-review (Opus, captura t4b-active.png): layout desktop ok. Controles de janela à esquerda = preferência do KDE do usuário (correto).
  Ruling: parked Minor — borda da sidebar cruza o player bar; tom do player bar mais claro que a referência — revisar em F2 (player bar real) — custo: detalhe visual adiado.
- Task 4: complete (commits 4681528..0c9afc8, 2 parked minor) — veredito BOM (Mistral Large 4, 1 rodada de fix por defeito do plano)
- Epic F0: check.sh 0 (orquestrador), nix build release ok, app abre no Wayland.
- Final review (Opus): With fixes — 0 Critical / 1 Important / 6 Minor.
  Ruling: corrigir agora Important #1 (paleta global), Minor #1 (macOS titlebar), #2 (prefixo de ícones), #3 (teste de fonte via ttf-parser) — baratos e F1 depende deles — custo: uma leva a mais.
  Ruling: parked Minor #4 (allow dead_code até F7), #5 (histórico fa50c09/e90cd1b, não reescrever), #6 (borda/tom do player bar e pb da sidebar → F2/F3) — custo: dívida visual pequena e documentada.
  Recomendação anotada p/ F1: conferir se pesos 500/600/700 da Hanken variável renderizam distintos; senão usar instâncias estáticas.
- Final fix wave dispatched: base 53dbd66, mistral/mistral-large-4, brief final-fix-brief.md
