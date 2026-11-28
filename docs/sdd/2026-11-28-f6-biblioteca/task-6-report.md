# Task 6 — baixador de faixa: relatório

Status: concluída. `nix develop -c ./scripts/check.sh` → 0 (workspace inteiro, inclui T5).

## Commits (main)

- `dd629fa` `feat(tidal): busca em streaming com Range`
- `e3186cb` `feat(engine): baixador de faixa`

Só `crates/tidal` + `crates/engine`. Nenhuma dependência/feature nova no workspace.

## O que foi feito

`tidal`: `download.rs` — `TidalApi::download_range(url, offset, idle, sink)` em
streaming sem bufferizar o corpo (`response.chunk()`, sem feature nova);
`Range: bytes=N-` quando `offset > 0`; 200 com offset = Range ignorado
(`resumed: false`, `sink` nem chamado); teto só de ociosidade (cobre também
a espera dos cabeçalhos); 429 → `RateLimited`; resto não-2xx → `Status`
`o stream respondeu HTTP {status}`. Cliente de download sem timeout total
(`http::build_download_client`, connect 10 s) instalado via
`TidalApi::set_download_client` (sem ele, cai no cliente da API — o app/Task 7
chama um `set` por sessão); `testing::api` já instala. URL assinada nunca em
erros/logs/Debug. `test_server`: rota `on_range` (200/206 fatiado/416).

`engine`: `source.rs` — `Fetch::get_range` (padrão fatia o `get_bytes`;
assinatura `sink(&[u8], Option<u64>) -> bool`, `RangeDone{resumed,complete,total}`),
`FetchError::{Expired, RateLimited}` (playback segura e resolve de novo;
só construção no app — `cargo check -p tidalgpui` verde). `download.rs` —
`download_track(fetch, manifest, codec, part, hooks)`: BTS retoma do primeiro
byte que falta (inclusive entre invocações), DASH recomeça por invocação mas
retoma dentro dela (limites em memória), Range ignorado trunca e recomeça do
zero, 416 com offset = concluir, URL expirada pede `refresh` (3 tentativas),
cancelar remove o `.part`, commit = checagem final → fsync → rename numa só
thread (sem ponto de parada no meio); DASH final sempre `Container::Mp4`.
Erros tipados `StorageFull/Unavailable/RateLimited/Protected/Network/Expired/Cancelled`,
sem URL em nenhum `Display`/`Debug`; 401/403→Expired, 429→RateLimited,
protegido/DRM→Protected, resto→Unavailable (também por parsing do
`HTTP {status}` para a mapping atual do app).

## Testes (nomes vinculantes entre parênteses)

`tidal` (6 novos em `download.rs`, rede só contra `test_server`):
`a_cut_download_resumes_at_the_first_missing_byte`,
`a_server_ignoring_range_restarts_from_zero_without_corruption`,
`download_errors_never_show_the_signed_url` (+ 429 tipado, 403 sem URL, idle).

`engine` (14 novos em `download.rs` + 2 em `source.rs`): os 6 vinculantes
(corte BTS e de segmento DASH retomam no byte exato; restart sem duplicar;
DASH concatena e decodifica igual ao `frag.mp4` direto no motor; protegido =
0 buscas + 0 arquivos; cancelado = 0 arquivos; erros sem URL) + renovação de
URL (com/sem `refresh`, teto de 3), 416 com tudo em disco, 4 transitórios →
`Network`, `ENOSPC`→`StorageFull`, `get_range` padrão fatia.

Vermelho antes (stub `Network("não implementado")`): tidal 4 falharam,
engine 13 de 14 falharam — os de sucesso. Dois defeitos reais achados no
verde: a ociosidade não cobria a espera dos cabeçalhos (corrigido, teste de
idle) e o `total` do progresso chegava tarde demais (seam: `sink` agora
recebe o total por pedaço; DASH reporta `None`).

## Para a Task 7 (app)

- `TidalFetcher` precisa implementar `get_range` via `block_on` no
  `download_range` (até lá usa o padrão = corpo inteiro) e instalar
  `set_download_client` na sessão; mapear `ApiError::RateLimited`→
  `FetchError::RateLimited` e 401/403 do stream→`FetchError::Expired`
  (o parsing de `HTTP {status}` no engine cobre a mapping atual).
- Progresso: `Progress{written, total: None}` no DASH; `.part`→final =
  tira o sufixo `.part`; `.part` mantido em erro (resume) — só Protected e
  Cancelled apagam.
