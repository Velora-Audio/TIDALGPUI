# Talune — lacunas frente ao TidalGPUI (T46)

> **AVISO: o foco deste repositório é o TidalGPUI. Nada neste documento foi
> adaptado para o Talune.** O que segue é a conferência item a item do §6 do
> `r7-latencia.md` contra os fontes do Talune lidos em 2026-11-30, mais o
> espaço para os itens do autor. Qualquer porte para o Talune precisa de
> análise e adaptação próprias.

Base: `/tmp/r7-latencia.md` §6 (tabela de 15 itens + notas). Método: busca
somente-leitura nos `.rs` do Talune (`talune-core/crates`,
`talune-app/core`, `talune-app/audio`, `talune-app/client/src-tauri`,
`talune-app/protocol`), excluindo `target`, `node_modules` e `.git`.
"Não encontrado" = nenhuma ocorrência nos fontes — ausência de evidência,
não prova definitiva; riscar o que já existir.

## 1. Conferência item a item

| # r7 | Funcionalidade | Veredito conferido | Evidência Talune |
|---|---|---|---|
| 1 | Downloads offline com loja por conta | **Gap (com nuance)** | Existe a tabela `downloads` (`track_id, path, quality`, `talune-library/src/lib.rs:48-56`), mas **nada** no player, no playback nem no dispatch a usa para resolver offline (busca vazia); sem modo offline no dispatch |
| 2 | Filtro de conteúdo explícito/IA | **Gap** | `explicit` é só metadado do catálogo (`catalog.rs`, `search.rs`); `explicit_urls` em `dash.rs:172` são segmentos DASH, não filtro; ocorrências em `queue.rs:140` e `dispatch/lib.rs:969` são pivô de shuffle, não recusa |
| 3 | Reprodução de vídeo | **Gap** | `videos.rs` na API + `CATALOG_VIDEO` no dispatch (só catálogo); zero menção a vídeo em `talune-player`, `talune-playback` e no resolver |
| 4 | Crossfade com limiter `catch_overs` | **Gap** | Zero ocorrências em `.rs` (só menção em `docs/specs`) |
| 5 | Equalizador (preamp + 5 bandas, por conta) | **Gap** | Zero ocorrências em `.rs` |
| 6 | Qualidade adaptativa (medidor + degraus) | **Gap (teto existe)** | Teto `Ceiling` existe (`playback/quality.rs:4`, `resolver.rs:48`, clamp no ladder), mas sem medição de rede nem degraus — sem `SuggestedQuality`, sem meter |
| 7 | Restauração de sessão pausada na posição | **Gap (confirmado)** | `Restore` existe (`player.rs:137,302,789`) e retém a posição (`retained`, `:1871`), mas termina em `Status::Paused` — volta **parado**, sem autoplay e sem `Place` de contexto (o "(a confirmar)" do r7 está resolvido) |
| 8 | Fila manual "Playing next" + History + "Next up" | **Parcial** | `play_history` EXISTE (tabela + `record_play` + `LIBRARY_HISTORY` no dispatch, `lib.rs:764`) — histórico persistente há; **não** encontrados: "Playing next" manual, painel "Next up"; dispatch só tem `QUEUE_SET/SHUFFLE/UNSHUFFLE/GET` |
| 9 | Pré-carga gapless (15 s, anel dedicado) | **Comparar** | Pré-carga existe (30 s, `PRELOAD_REMAINING_SECONDS`, `player.rs:32` + `maybe_preload` + `NextSlot`, `:500`); diferença restante = só a janela (30 vs 15) — o resolve bloqueante no TidalGPUI saiu na T43 (`maybe_preload` em thread própria, `crates/engine/src/player.rs:2071`) |
| 10 | Dispositivo exclusivo `hw:` com fallback e motivo visível | **Não é gap — riscado** | Existe: `OutputMode::Exclusive`, `set_exclusive` (`player.rs:102,387`), ids `hw:{index}` (`audio/linux/src/output.rs:44`) e fallback com motivo ("exclusivo recusado; usando o padrão PipeWire"). Resta comparar a exposição na UI (troca pela barra) |
| 11 | Play report / scrobble de listens | **Gap (verificação fina feita)** | Scrobble existe, mas para o **Last.fm** (`lastfm.rs` → `ws.audioscrobbler.com`, `dispatch/scrobble.rs`, `ScrobbleChallenge` no protocolo) — não para o TIDAL. O `PlayReporter` do TidalGPUI reporta ao `ec.tidal.com` (histórico/recomendações): destinos diferentes, sem equivalência |
| 12 | MPRIS + tray | **Parcial** | MPRIS: zero ocorrências — **gap**. Tray: EXISTE (tauri `tray.rs`: menu mostrar/alternar/próxima/anterior/sair, em 3 idiomas) — riscar "tray" |
| 13 | Letras sincronizadas | **Gap (verificação fina feita)** | O comando existe (`dispatch/lib.rs:693` → `GET tracks/{id}/lyrics`, `v1.rs:514`), mas devolve o JSON **cru** — sem parse sincronizado nem exibição (`PlayerBar.svelte:107`: "lyrics do core ainda vem cru"). O TidalGPUI tem `model::lyrics` (`synced`), painel e Sync Lyrics |
| 14 | Créditos do álbum/faixa | **Fora** | Como no r7: não funciona no TidalGPUI — não é gap a favor |
| 15 | Modo compacto / PiP, volume vertical, blur, sidebar de Coleção | **Pelo autor** | Stacks diferentes (Svelte vs GPUI): avaliar tela a tela |

## 2. Fora da lista (decisões, não gaps)

- **BTS progressivo (R10, só registrado — não implementado).** Decisão R10
  ("BTS progressivo só depois de medir a latência", plano de paridade):
  adiado de novo nesta task, com os números da T41
  (`docs/recon/t41-medicao-latencia.md`): clique → primeiro som ≈ 6,7 ms
  (rede local, cache frio); `load_first_byte` 1,8 ms com fixture local —
  em WAN esse Δ vira o tamanho da faixa (C4 do r7); maior Δ local =
  `output_open_start` 4,7 ms; manifesto duplo = 2 RTTs seriais no caminho
  do som (`f1_playbackinfo` + `resolver_playbackinfo`). O cache de áudio
  da T45/T46 disfarça a repetição (C3); o progressivo segue futuro.

## 3. Itens do autor (a preencher)

<!-- O autor amplia abaixo: riscos e telas que só ele pode comparar. -->

- (livre)
