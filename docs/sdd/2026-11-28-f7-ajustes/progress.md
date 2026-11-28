# SDD ledger — plan: docs/superpowers/plans/2026-11-28-f7-ajustes.md

Escala: Sonnet #medium na conta com menos uso; Muse #xhigh em T2 e na revisão final.

## Tarefas
- Task 0: complete (14b58db..600fec1) — BOM com ressalvas (claude2 Sonnet#medium, vermelho antes incl. mutação). Buffer/release/hardware fiados via OutputOptions + Output::set_volume; mixer baixo pode persistir após crash/kill -9; HDMI/S/PDIF no software por nome; shared default agora 100 ms (era 4096 frames); copy inventada listada + strings PT na UI EN no relatório.
- Task 1: complete (..73d24b5) — BOM com ressalvas (claude2 Sonnet#medium, vermelho antes incl. mutação). Ressalvas: mínimo 960→800; paleta clara + copy nova pedem ok do autor; Ajustes só logado; estreito sem dados reais, apertado 900–1000 com fila; 1 flake de teste de sessão; seletor de saída com texto PT e placas repetidas.
- Task 2: complete (..398c6ee) — BOM (Muse #xhigh, vermelho antes). Ressalvas: AutoEq = starters aproximados de 5 bandas; página sem checagem visual.
- Task 3: complete (..f8700f5) — BOM com ressalvas (claude2 Sonnet#medium, vermelho antes + mutação). Online/local com filtro; barred pula na vez; reativar não traz de volta as derrubadas no load. Ressalvas: sem checagem visual/virtualização; pré-carregada toca; copy nova pede ok; 1 check de path sempre passa (query não stripada).
- Task 4: complete (..c22dcaa) — BOM após 1 fix (claude2 Sonnet#medium). Redirecionamento do autor aplicado: 14 locales semeados do TidalFast por msgid (de-DE 0→284; só 284 casam, teste rejeita chaves ociosas); pt-BR usa a frase do TidalFast (41 trocadas) exceto downloads.toast.done. Ressalvas: locales ainda não selecionáveis/detecção (precisa código); plurais pl/ru/uk errados, ja/zh em inglês; pt-BR mistura faixa/música; nota THIRD-PARTY subestima a origem.
- Fix final: b730112 + 612514e ok (Muse #xhigh, vermelho antes incl. mutação). Orquestrador: check.sh 0 (891 testes), build 0, smoke 124. F7 FECHADA.
