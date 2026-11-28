# F6: relatório do conserto I1

## Fix I1 (Muse)

Ordem offline das coleções mantidas: `tracks_of` ordenava por `rowid` (ordem
de conclusão dos downloads), então uma retomada fresca sem rede — sem página
carregada — tocava na ordem em que cada faixa terminou, não na da coleção
(álbum/playlist/mix). O restore da fila salva aplicava os índices
posicionais sobre essa lista errada.

- Posição por par (coleção, faixa): migração 8
  (`download_contexts.position`, `MIGRATION_COUNT` 7 → 8); `tracks_of`
  ordena por `position, rowid` (linhas antigas caem no `rowid` até o próximo
  sync refrescar).
- Novo `CollectionSlot { collection, position }` (exportado pela library):
  `NewDownload.contexts` e `DownloadJob.contexts` viraram
  `Vec<CollectionSlot>`; o JSON da fila grava triplas e ainda lê pares
  antigos (posição 0).
- `record` (commit/adopt) e `keep` fazem upsert da posição; `apply_read`
  enumera a lista lida e leva a posição ao `request` → trabalho → commit, e
  repete o `keep` com a posição nova para o que já está guardado (refresh no
  sync seguinte; playlist/mix relêem sempre, álbum relê enquanto há fila).
- Teste do critério de saída (`library_tests`): `keep_copy`/`keep_quality`
  agora entram pela via de produção (`staging` → renomeia → `adopt`), e o
  disco semeado termina a faixa 2 antes da 4 com posições 4→0, 2→1 — o teste
  espera a fila [4, 2], provando ordem da coleção, não de conclusão.
- TDD: `tracks_of_follow_collection_order_not_commit_order` falhou antes
  (devolvia ["2","1"], ordem de commit) e passa depois; novo
  `a_sync_refresh_moves_a_kept_track_to_its_new_position` cobre o refresh.
  O teste de player `an_unreachable_context...` agora guarda o 4 antes do 2
  com posições invertidas e espera [2, 4] no contexto do álbum (recência de
  "todos os downloads" segue [7, 2, 4], imune a empates de ms).

Verificação: `cargo test -p tidalgpui-library -p tidalgpui` → 371+26 ok;
`clippy --all-targets -D warnings` limpo; `scripts/check.sh` → 0;
`nix build .#default` → 0; smoke isolado de 8 s (`XDG_*` temporários, slot
próprio em `$XDG_RUNTIME_DIR`) sobe, reivindica a instância e só cai na
falta de compositor Wayland (headless; antes de qualquer código do app).
Sem URLs, tokens ou caminhos de conta nos logs.

Não mexido: I2 (guarda de conta da loja local), I3 (ids de artista/álbum),
I4 (`listens.jsonl` entre contas) e os MINOR M1–M15.

## Fix I2 (Muse)

A loja local do player (`crates/app/src/player.rs:1606`) abria com
`DownloadStore::open` e atribuía incondicionalmente: logout no meio da
abertura restaurava a loja da conta velha depois de limpa, e uma abertura
de A terminando depois da de B fazia B resolver da pasta de A. Era também
uma segunda abertura da mesma pasta, concorrente com o `load` de
`downloads.rs` — a reconciliação tardia varria o `.part` em voo ou o `.bin`
recém-renomeado da outra.

- Guarda de conta/era no player: novo `local_want: Arc<Mutex<(era, conta)>>`
  (partilhado com as tarefas destacadas); cada `refresh_local_store` é outra
  era e o `None` (logout/troca) limpa e avança a era. A tarefa só assume a
  loja se era e conta ainda forem as do pedido.
- Reconciliação (`crates/library/src/downloads.rs`): a varredura poupa o
  staging em voo (`<stem>.<tag>[.part]`, só sai com 24 h — órfão de queda)
  e o `.bin` recém-renomeado ainda sem linha (graça de 60 s); linhas caídas
  por tamanho errado continuam saindo já (tinham linha até aqui, então não
  são voo de outra abertura).
- TDD: `sign_out_during_slow_open_restores_nothing` e
  `late_a_open_after_b_keeps_b_store` falharam antes (loja velha/A assumia)
  e passam depois; novo
  `a_concurrent_open_keeps_in_flight_staging` cobre parcial, finalizado e
  `.bin` recém-renomeado (falhava antes, varridos).

Verificação: `cargo test -p tidalgpui -p tidalgpui-library` → 373+27 ok;
`clippy --all-targets -D warnings` limpo; `scripts/check.sh` → 0;
`nix build .#default` → 0; smoke isolado de 8 s (XDG temporários, slot
próprio) vivo até o timeout, sem crash. Sem URLs, tokens ou caminhos de
conta nos logs.

## Fix I4 (Muse)

Enquanto nenhuma biblioteca está aberta (abrir falhou, esquema novo, ou
ainda não abriu), a listen caía num `listens.jsonl` novo. A conta dona
nunca o reimportava (marca por conta), mas a próxima conta sem marca o
importava como seu: a marca no banco não barra entre contas.

- Guarda na biblioteca (`crates/library/src/listens.rs`): o `import`
  devolve `None` sem tocar no banco quando `<log>.imported` existe —
  vale para todo chamador, presente ou futuro.
- Guarda na abertura (`crates/app/src/listen_library.rs:29`): com o
  aposentado em disco, `open` nem chama a importação; `IMPORTED_FILE`
  passa a ser o mesmo `LISTENS_RETIRED_FILE` do play report.
- Guarda no relatório (`crates/app/src/play_report.rs`, ramo `None` do
  `on_listen`): aposentado o log, a listen sem biblioteca não recria o
  `listens.jsonl` (novo `ListenLog::retired`); o envio ao TIDAL segue
  normal.
- TDD: `import_skips_a_log_retired_by_another_account`,
  `a_new_log_after_retirement_is_never_imported_by_another_account` e
  `no_library_after_retirement_does_not_resurrect_the_log` falhavam
  antes (segunda conta importava; log ressuscitava) e passam depois.

Verificação: `cargo test -p tidalgpui-library -p tidalgpui` → 377+29 ok
(3 ignorados, os mesmos de antes); `clippy -p tidalgpui-library
-p tidalgpui --all-targets -D warnings` limpo (um `collapsible_if`
meu, corrigido no estilo let-chain da base); `scripts/check.sh` → 0
(workspace inteiro, dentro do `nix develop`); `nix build .#default`
não rodado — árvore em movimento (agente paralelo no I3); smoke
isolado de 8 s com XDG temporários (slot próprio via
`XDG_RUNTIME_DIR` temporário) no binário pré-construído: sobe e só cai
na falta de compositor Wayland (headless). Sem URLs, tokens ou
caminhos de conta nos logs.

## Fix I3 (Muse)

A resolução é local-first mesmo online, mas a linha do download só
guardava nomes de artistas (`artist_ids: Vec::new()` em
`engine_track_of_entry`, `catalog: None` em `meta_of_entry`): a faixa
baixada de um artista bloqueado tocava (o motor bloqueia por id em
`crates/engine/src/queue.rs:219`), o menu da barra perdia o catálogo e
a listen saía sem ids de artista e álbum (linhas do History sem links,
estatísticas partidas).

- Guarda na biblioteca (migração 9, `crates/library/src/db.rs`):
  `artist_ids TEXT NOT NULL DEFAULT '[]'` em `downloads` e
  `download_jobs` (linhas antigas leem `'[]'`, o comportamento de
  antes); `DownloadMeta.artist_ids` persistido no `INSERT`/`UPDATE` e
  lido em `entry_of`/`job_of`.
- Guarda no pedido (`crates/app/src/downloads.rs:meta_of`): os ids do
  catálogo viajam com o trabalho e entram na linha no commit — vale
  também após reinício (trabalho recarregado do banco).
- Preenche no resolve (`crates/app/src/player.rs`): `catalog_of_entry`
  reconstrói a faixa (artistas com ids via `paired_artists`, álbum com
  id/título/capa); `engine_track_of_entry` e `meta_of_entry` (agora com
  catálogo) derivam dela, e `light_track_of_entry` leva os ids para o
  restore/offline/`current_catalog_track`. A listen herda os ids pelo
  catálogo (`listen_meta`), sem mudar o que nomes sozinhos mostravam.
- TDD (vermelho primeiro): `artist_ids_survive_a_reopen` falhava sem a
  coluna; `blocked_artist_skips_downloaded_track_and_listen_keeps_ids`
  falhava sem o fix ("a faixa do artista bloqueado tocou": a corrente
  do motor era a 1); `downloaded_entries_keep_artist_and_album_ids`
  cobre motor + listen no nível unitário. Todos passam depois.

Verificação: `cargo test -p tidalgpui-library -p tidalgpui
-p tidalgpui-engine` → 377+140+29 ok (3 ignorados); `cargo clippy
--workspace --all-targets -D warnings` limpo exceto 1
`collapsible_if` em `play_report.rs` de agente paralelo (I4, fora do
escopo, não tocado); `cargo fmt --all --check` limpo nos 8 arquivos do
fix (2 arquivos do I4 em edição acusam); `nix build .#default -L` →
0; smoke isolado de 8 s com XDG temporários e slot próprio via
`XDG_RUNTIME_DIR` temporário: sobe e só cai na falta de compositor
Wayland (headless). Commit `4cddadf` (8 arquivos, só o I3). Sem URLs,
tokens ou caminhos de conta nos logs.
