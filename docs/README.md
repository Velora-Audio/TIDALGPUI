# Documentação

Fluxo: o **design** (spec) vira **planos de fase**; os vereditos de cada
tarefa e os rulings caem no **ledger**; levantamentos (recons) e revisões
finais vivem em `/tmp` durante a fase e são **arquivados aqui no fechamento**;
o workspace SDD da fase, que era apagado no fechamento, passa a ser **arquivado
em `docs/sdd/`** (regra nova, vale da F4 em diante).

## superpowers/ — o fluxo SDD

- [`superpowers/specs/2026-11-26-tidalgpui-design.md`](superpowers/specs/2026-11-26-tidalgpui-design.md) — design do projeto (crates, fases, regras, modelos).
- [`superpowers/plans/2026-11-26-roadmap.md`](superpowers/plans/2026-11-26-roadmap.md) — roteiro F0–F8 com critérios de saída e lista de paridade com o TidalFast.
- [`superpowers/plans/2026-11-26-f0-fundacao.md`](superpowers/plans/2026-11-26-f0-fundacao.md) — plano da F0 (workspace, Nix, tema, janela).
- [`superpowers/plans/2026-11-26-f1-conta-catalogo.md`](superpowers/plans/2026-11-26-f1-conta-catalogo.md) — plano da F1 (auth, catálogo, busca, sessão).
- [`superpowers/plans/2026-11-26-f2-tocar.md`](superpowers/plans/2026-11-26-f2-tocar.md) — plano da F2 (saída de áudio, decode, engine, player bar).
- [`superpowers/plans/2026-11-27-f3-navegacao.md`](superpowers/plans/2026-11-27-f3-navegacao.md) — plano da F3 (home, artista, álbum, busca, coleção).
- [`superpowers/plans/2026-11-27-f4-reproducao-completa.md`](superpowers/plans/2026-11-27-f4-reproducao-completa.md) — plano da F4 (fila, crossfade, bloqueios, letras).
- [`superpowers/ledger.md`](superpowers/ledger.md) — ledger de vereditos, decisões e rulings (apêndice por fase).

## testing/ — roteiros de teste do autor

- [`testing/f0-macos-windows.md`](testing/f0-macos-windows.md) — roteiro manual F0 para macOS/Windows.
- [`testing/f1-macos-windows.md`](testing/f1-macos-windows.md) — roteiro manual F1 para macOS/Windows.
- [`testing/f2-notas.md`](testing/f2-notas.md) — notas pendentes do fumaça da F2 (pausa CPU 0, troca sem lacuna, pill).

## reference/ — referências de engenharia

- [`reference/egui-para-gpui.md`](reference/egui-para-gpui.md) — guia de migração egui→GPUI-KIT (receita em 7 passos).
- [`reference/auditoria-licencas.md`](reference/auditoria-licencas.md) — auditoria das 909 dependências do `Cargo.lock` (nenhuma GPL estrita).
- [`reference/origem-talune-vs-tidalfast.md`](reference/origem-talune-vs-tidalfast.md) — tabela de origem do código por fase, decisão gpui-kit, licenças e ruling de backport.

## recon/ — levantamentos arquivados do /tmp

- [`recon/f1-recon-talune-api.md`](recon/f1-recon-talune-api.md) — F1: portabilidade de `talune-api` (auth, HTTP, testes).
- [`recon/f1-recon-tidalfast-api.md`](recon/f1-recon-tidalfast-api.md) — F1: API/HTTP/auth do TidalFast.
- [`recon/f2-recon-talune-audio.md`](recon/f2-recon-talune-audio.md) — F2: áudio/playback do Talune (decode, ALSA, engine).
- [`recon/f2-recon-tidalfast-playback.md`](recon/f2-recon-tidalfast-playback.md) — F2: playback do TidalFast (manifest, sink, resample).
- [`recon/f3-recon-navigation.md`](recon/f3-recon-navigation.md) — F3: navegação do TidalFast → TidalGPUI.
- [`recon/f4-recon-playback.md`](recon/f4-recon-playback.md) — F4: reprodução completa (fila, crossfade, letras, rádio).

## reviews/ — revisões finais de épico arquivadas do /tmp

- [`reviews/f1-final-review.md`](reviews/f1-final-review.md) — revisão cruzada do fechamento da F1.
- [`reviews/f2-final-review.md`](reviews/f2-final-review.md) — revisão cruzada do fechamento da F2.
- [`reviews/f3-final-review.md`](reviews/f3-final-review.md) — revisão cruzada do fechamento da F3.

## sdd/ — workspaces SDD arquivados

- [`sdd/2026-11-27-f4-reproducao-completa/`](sdd/2026-11-27-f4-reproducao-completa/) — snapshot do workspace da F4: `progress.md` (despachos/vereditos/rulings), `task-N-brief.md` (briefs) e `task-N-report.md` (relatórios), `plan-path`. Arquivado no fechamento da fase em vez de apagado (regra nova).
