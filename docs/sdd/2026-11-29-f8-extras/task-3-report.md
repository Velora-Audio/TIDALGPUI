# F8 / Task 3 — Upload e jobs

## Status
Feito, com ressalvas (abaixo). `scripts/check.sh` → 0; `nix develop -c cargo clippy --workspace
--all-targets -- -D warnings` → 0; `nix build .#default -L` → 0; fumaça isolada → 124.
Testes: app 431 ok / 3 ignorados, tidal 233, library 30, 0 falhas. Os 11 testes `upload*` do app
passaram 6 vezes seguidas.

## Commits (main)
- `bec6104 feat(tidal): upload assinado`
- `53e615f feat(library): fila de uploads persistida`
- `cab139c fix(tidal): o vigia do upload conta cada pedaço enviado`
- `d4bd902 feat(app): fila de uploads`

## O que entrou
- `crates/tidal/src/upload.rs` + `dto/upload.rs`: conferência de tipo/tamanho (9 extensões, 5 GB),
  MD5, `UploadError` tipado, artista, lançamentos, faixas e estado dos arquivos, criação de single,
  faixa e `trackSourceFiles`, PUT em fluxo no link assinado (sem token, sem prazo total, vigia de
  120 s parado), exclusões (404 = apagado). `Debug` do link esconde URL e cabeçalhos.
- `api.rs`: `send_create` — POST de criação não é reenviado por rede/5xx (antes iria 3 vezes).
- Cargo: feature `stream` do reqwest (lock ganha `wasm-streams`, só wasm) e `async-channel` no tidal.
- `crates/library`: migração 10, tabela `upload_jobs` por conta, com checkpoint do que já foi criado.
- `crates/app`: `uploads.rs` (fila, um por vez, geração por conta), `uploads/job.rs` (passos,
  reconciliação, limpeza do cancelamento), `shell/pages/uploads.rs`, `Route::Uploads`, "Upload" na
  sidebar e no rail, strings EN + pt-BR.

## Sem duplicar
1. O id criado é gravado antes do passo seguinte; sem gravar, nada é criado.
2. Criação sem resposta: adota o lançamento de mesmo título, conferido vazio e de nenhum outro job.
3. Arquivo que o TIDAL já tem (scanning/ready/flagged) não vai de novo.
4. Faixa pela metade é apagada antes de criar outra.
5. Cancelar apaga o criado; sem rede, a linha fica oculta e a limpeza volta depois.

## TDD (vermelho antes)
- tidal: 10/10 falharam em asserção contra stubs; `upload_creation_is_never_resent` ficou vermelho
  de novo com a implementação ingênua (9 POSTs em vez de 3) até o `send_create`.
- library: `the_upload_queue_comes_back_with_its_checkpoints` (0 em vez de 3).
- app: 8/8 falharam contra stubs, entre eles os três do brief (`uploads_page_shows_progress`: sem
  `nav-upload`; `upload_retries_without_duplicating`: sem status de erro;
  `cancelled_upload_leaves_nothing_queued`: sem linha). O de reinício falhou antes por erro do
  próprio teste (sem reactor tokio); corrigido e visto vermelho pelo motivo certo.
- Revisão própria, 4 testes vermelhos antes do conserto: adoção de lançamento com faixas (apagaria
  a faixa dele), cancelamento apagando o single que outro job de mesmo título criava, fila que não
  grava (mensagem própria) e vigia do envio contando por ponto percentual (mataria envio lento).

## Referência
`labs/TidalFast`: `api/tidal/uploads.rs` e `upload_jobs.rs` (reescritos). O TidalFast oferece upload
na sidebar, na página e por arrastar (e um "View Uploads" em Purchases, que ainda não existe aqui);
não há item em menu de faixa, então nenhum foi criado.

## Ressalvas
- Nada foi exercitado contra o TIDAL real; formas da API e estados dos arquivos vêm do TidalFast.
- Fora do escopo, não feito: diálogos §51–53 (organizar, editar álbum, renomear, espectrogramas),
  menu de contexto do card (editar/compartilhar/apagar) e o ajuste "Hide Uploads tab". Cada arquivo
  vira um single próprio, UNLISTED; clicar no card abre a página do álbum.
- Pausar/retomar recomeça o arquivo do zero (um PUT só).
- Risco residual: criação sem resposta E lista do TIDAL atrasada no Retry → um single vazio a mais.
- O percentual é do que foi entregue ao HTTP: pode mostrar 100% à espera da resposta.
- Concluído que o TIDAL nunca listar (ex. apagado na web antes) fica como card local "Uploaded".
- Conta sem perfil de artista não envia (o app avisa; não cria o perfil).
- Seletor de arquivos, arrastar e o vigia de envio parado não têm teste ponta a ponta.
- Visual não conferido: a fumaça (XDG/HOME/`XDG_RUNTIME_DIR` temporários, logo slot próprio, D-Bus
  inexistente) só chega à tela de login.
