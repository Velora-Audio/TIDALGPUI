# Task 8 report: reprodução local

Status: DONE. Commits (main): `bfdeb71 feat(engine): arquivo local como fonte`, `edcbb7b feat(app): resolver da biblioteca`.

## Verificação
- `cargo test -p tidalgpui-engine -p tidalgpui` (engine 140, app 347 + 3 ignorados), clippy `--workspace --all-targets -D warnings` limpo, `scripts/check.sh` → 0, `nix build .#default -L` → 0.
- Fumaça isolada (HOME/XDG_CONFIG/XDG_STATE/XDG_CACHE/XDG_RUNTIME temporários, D-Bus para `/nonexistent`, socket Wayland real por symlink) → 124; só avisos do ambiente (fonte do sistema, cofre, update-desktop-database).

## Vermelho antes
- engine: os 3 testes novos falharam ao compilar (`no variant LocalFile found`) antes do `ManifestSpec::LocalFile`; depois 3/3 verdes. O `download.rs` exigiu o braço `LocalFile` (devolve `Unavailable`).
- app: com `player.rs` anterior (stash), os 2 testes novos falham (`no method set_local_store`); com o resolver, 2/2 verdes. Inclui os 5 vinculantes.

## O que foi feito
- engine `source.rs`: `ManifestSpec::LocalFile { path, container }`; `open_source` abre o arquivo pelo decode de sempre (FLAC cru, MP4 montado do DASH), sem `record_fetch`/`mark_complete` (o medidor nunca vê bytes locais), falta/ilegível → `LoadError::Permanent("arquivo local indisponível")` sem o caminho (pula, nunca segura); `Debug` mostra `<local file>` + container. Gapless/crossfade/limiter inalterados (operam no PCM).
- app `player.rs`: `LibraryResolver` (local primeiro, depois online). No `resolve`, pré-resolve (`resolve_one`, fase 1/2 do contexto, `play_ids`) tenta `best_for(track, wanted)` e usa título/artistas/álbum/capa/duração/qualidade da loja (ZERO `api.track`/`playbackinfo`); senão cai no online inalterado. No engine-time, `best_for` → `LocalFile { path_of(entry), container da loja }` (DASH FLAC continua MP4). Arquivo sumido resolve local e quebra no open → `Skipped`/Notice, sem rede nem caminho no aviso. Play report e adaptive seguem: qualidade/fonte vêm da entrada guardada; local sem bytes nunca sugere.
- Loja aberta por conta (`state/library` + `state/offline`) e partilhada com o resolver por `Arc<Mutex<…>>`; `library_changed` abre/limpa; seam de teste `set_local_store`.

## Ressalvas
1. Arquivo sumido não marca a linha na hora: a reconciliação da próxima abertura varre linha sem arquivo (regra do store).
2. `extend_context` (páginas tardias) continua com a qualidade pedida, não a guardada — sem rede, mas a pílula só corrige na próxima faixa pré-resolvida; download usa a qualidade do streaming por padrão, então é o mesmo valor no caso comum.
3. Conteúdo E/IA não filtra local (a loja não guarda os rótulos); o bloqueio na fila vale no motor como no online.
4. Autoplay (`track_radio`) continua online após o fim da fila — os testes de zero-rede excluem `/radio` da contagem.
