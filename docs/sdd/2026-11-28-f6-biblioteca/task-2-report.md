# Task 2 report — escutas, histórico e estatísticas

Status: DONE. Commits: `494ca1c feat(library): escutas e estatísticas`, `18793e3 feat(app): histórico a partir das escutas`.

## Verificação
- `cargo test -p tidalgpui-library -p tidalgpui`: 10 (library) + 319 (app) verdes; clippy `--workspace --all-targets -D warnings` limpo; `nix develop -c scripts/check.sh` → 0 (uma rodada); `nix build .#default -L` → 0; fumaça isolada (XDG_* temporários, `XDG_RUNTIME_DIR` próprio = slot de instância única próprio) → 124.
- Rodar `scripts/check.sh` fora do `nix develop` falha no link (`-lxkbcommon-x11`): é do ambiente, não do código.
- Flaky já existente: sob carga o `check.sh` falhou em testes de UI diferentes a cada vez (`header::sticky_bar_on_radio_page`, `dialogs::new_folder_receives_the_playlist`); ambos passam isolados, com e sem as minhas mudanças, e uma rodada completa deu 0. Não toquei neles.

## Vermelho primeiro
- library: esqueleto com `todo!()` → os 6 testes novos falharam com "not yet implemented" (os 4 da T1 seguiram verdes); depois 10/10.
- app (testes extras meus): `a_finished_listen_goes_to_the_library_not_the_jsonl` e `the_listen_ended_by_logout_still_reaches_the_library` falharam por 0 linhas (stub `set_library`); `the_old_log_goes_to_the_first_account_and_is_set_aside` e `the_library_follows_the_signed_in_account` por `todo!()` em `listen_library::open`.

## Desenho e decisões
- Migração 2 (`MIGRATION_COUNT = 2`): `listens` (conta, faixa, título, artistas JSON `[(id,nome)]`, álbum, qualidade, duração, ouvido, completed, streamed, início/fim, `origin` local|remote|both, contexto). `LibraryHandle` agora sabe a conta (`account_id()`) e tem `enqueue` (fire-and-forget na thread do banco, ordem FIFO).
- Fusão: mesma faixa + fonte oposta + início a ≤ 60 s + linha ainda sem par → `origin = both`, um a um (a mais próxima); a escuta local fornece tempo ouvido/completed/contexto, o remoto só preenche metadado vazio. Mesma fonte nunca funde.
- Histórico: `history(cursor, limit)` paginado por `(started_ms, id)`, só `streamed = 1`. Escuta curta fica na tabela e conta no tempo ouvido (`stats`). A regra de stream mora na library (`is_stream`); `play_report::is_stream` delega.
- Estatísticas: porta de `play_stats::report` em `stats.rs` (totais, tops por plays/tempo de faixas/artistas/álbuns, baldes dia/semana/mês/ano, horas, dias da semana, sequências atual/maior, dias ativos). Dep nova: `jiff` 1 (já no lock via gpui; THIRD-PARTY atualizado). Nota: o jiff 1.0.3 do lock tem `ZonedDateTime`/`to_zoned_datetime` (API diferente do TidalFast).
- Importação do JSONL: `import_listens_jsonl` uma vez por conta (marcador em `meta`, mesma transação das linhas); linhas rasgadas/ilegíveis puladas; arquivo ausente não marca. O JSONL nunca teve conta: o app importa na primeira conta que abre a biblioteca e renomeia para `listens.jsonl.imported` (outra conta não herda). Linhas importadas têm título/artistas vazios (o JSONL não tinha) — a página de History (T10) deve tratar título vazio.
- App: `ReportTrack` ganhou `meta: ListenMeta` (título, artistas com id do catálogo, álbum), preenchido do `TrackMeta` do Player. `Reporter` grava na biblioteca via `record_listen_detached`; vídeo fica de fora da biblioteca.
- **`listens.jsonl`: decisão = deixa de ser escrito quando há biblioteca aberta** (recon §3.2 manda substituir); continua como *fallback* só enquanto não há biblioteca (falha ao abrir / antes de abrir), e é importado na próxima abertura. Nunca duplica: com biblioteca, só a tabela recebe.
- Ciclo de vida: o `Player` (que já observa a Session) segue a conta em `sync_library`: abre `state/library/<hex>.sqlite` em background no login, entrega o handle ao reporter, solta tudo no logout/troca (era contra aberturas atrasadas). No logout `finish_listen()` + `set_library(None)` passam pelo mesmo canal FIFO do reporter: a última escuta entra no banco da conta antes de ele ser solto.
- **Remoto = seam, não ligado.** A library suporta `ListenSource::Remote` (testado), mas o app não alimenta: `recently_played` do crate `tidal` lê só a primeira página e o endpoint é sintético (fixture sem chamada real; o próprio TidalFast não o chama), sem tempo ouvido e sem paginação por `before`. Nada de endpoint novo nesta tarefa.

## Ressalvas
- `stats` lê a tabela inteira em memória (sem teto como os 200 000 do TidalFast); aceitável agora, poda/limite fica para quando o histórico crescer.
- O handle da biblioteca mora no `Player` (que já tem sessão e `state_dir`); as tarefas de favoritos/downloads vão querer um dono compartilhado (ex.: entidade de app) — refatoração barata, o handle é `Clone`.
- Escutas offline ainda não vão à fila do TIDAL sem `api` (T9 do recon).
