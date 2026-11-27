> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 6 — `app`: ponte do player (`--play`) — relatório

Fase F2 (Tocar). Commit: `feat(app): ponte do player com --play`.

## O que foi implementado

### 1. `TidalApi::get_bytes` — `crates/tidal/src/api.rs` (adição mínima)

O `Fetch` do app precisava baixar as URLs assinadas do stream **pelo mesmo
cliente HTTP** da sessão (proxy e User-Agent do app; sem segundo cliente
reqwest). O campo `http` do `TidalApi` é privado, então a forma mínima foi
um método público no próprio `TidalApi`:

```rust
pub async fn get_bytes(&self, url: &str) -> Result<Vec<u8>, ApiError>
```

- **Sem retentativa** — quem classifica transitório/definitivo e retenta é o
  motor (política de hold/backoff da Task 5); duplicar retentativa aqui
  dobraria as esperas do `Held`.
- **Sem o limite de 6 requisições** (`limiter`): o download de stream é
  longa duração e não pode ocupar vaga do pipeline de API.
- **Segredos**: os erros de rede passam por `error.without_url()` (como o
  `get_json` faz); a falha de status vira `ApiError::Status` com mensagem
  `o stream respondeu HTTP <código>` — nunca a URL.

### 2. `TidalFetcher` — `crates/app/src/player.rs`

`impl engine::Fetch` sobre a API da sessão:

- A thread do motor chama `get_bytes(&self, url)`; a implementação clona o
  `Arc<TidalApi>` do slot **dentro** do lock (o download corre fora dele —
  sem congelar a UI que só sincroniza o slot) e faz
  `crate::runtime::runtime().block_on(api.get_bytes(url))` — block_on roda
  na thread do **carregador** do engine (thread comum), nunca na UI.
- Classificação: `ApiError::Status` com 5xx e `ApiError::Network` →
  `FetchError::Transient` (o motor segura e retenta com backoff); 4xx e o
  resto → `FetchError::Permanent(mensagem legível)` (o motor pula). Nada
  loga a URL; a única menção é o host+path que o `tidal` já loga.
- Slot `Arc<Mutex<Option<Arc<TidalApi>>>>` partilhado com a entidade: o
  login/logout o trocam (observe da sessão) e o fetch lê na hora — o
  `Arc<TidalApi>` existe por login, e a thread do motor nunca toca GPUI.

### 3. A entidade `Player` — `crates/app/src/player.rs`

- `Player::new(session, settings, cx)`: cria o motor com
  `AlsaFactory::default()` no Linux (nos testes, o seam
  `Player::with_parts(factory, fetch, session, quality, cx)` injeta
  `FakeFactory`+`FakeFetch`; em plataformas sem backend nesta fase há um
  `NoAudio` cuja abertura falha — a F5 traz os demais). O construtor
  sincroniza o slot da API da sessão já na largada (o teste cria o player
  com a sessão já `SignedIn`).
- Estado `PlayerState { Idle, Loading { id }, Playing { id, paused,
  position_secs, duration_secs, actual_quality }, Notice(String) }` —
  `actual_quality` guardado **por faixa** na resolução (`TrackMeta`), e
  aplicado ao `Started` (o pill da Task 7 mostra a qualidade REAL).
- Eventos do motor: callback → `async_channel::unbounded()` (o motor nunca
  bloqueia) → tarefa `cx.spawn` que drena o canal e aplica via
  `WeakEntity::update` + `cx.notify`. Mapeamento:
  - `Started { id }` → `Playing { id, paused: false, position: 0, duração e
    qualidade dos metadados }` (id ausente dos metadados = evento de fila
    velha: ignorado);
  - `Paused`/`Resumed` → só a flag `paused` do `Playing` corrente;
  - `Skipped { reason }` → `Notice(reason)` (fica visível: o `QueueEnded`
    que vier depois **não** apaga um aviso pendente — "couldn't be played"
    sobrevive ao fim da fila, e o próximo `Started` o substitui);
  - `Stopped`/`QueueEnded` → `Idle` (salvo o aviso acima);
  - `Finished`/`Held` → o motor resolve sozinho (próximo `Started`
    atualiza o estado).
- Posição: tarefa `cx.spawn` com tique de 250 ms lendo
  `handle.position_secs()`; só toca o estado em `Playing`, e só notifica
  quando o valor mudou (pausado: nenhum re-render).
- `play_ids(&[TrackId], cx)` com **geração**: incrementa o contador, marca
  `Loading` na hora (otimista) e manda a resolução para o runtime tokio
  (`crate::runtime::spawn`, fora da thread da UI). A resposta aplica-se por
  `WeakEntity::update` conferindo `generation == era` — resposta de geração
  velha é descartada. Sem API ainda (`--play` na largada): os ids ficam em
  `pending` e o observe da sessão os desata no `SignedIn`.
- Resolução por id: `api.track(id)` → `api.playback_info(track.id,
  settings.tidal_quality)` → `PlayRequest`. Conversão de manifesto:
  - `ManifestSource::Bts { url }` → `HttpFile { url, container }` com
    `container_of(codec)`: codec `flac` (case-insensitive) →
    `Container::Flac`; o resto (`mp4a.40.2` AAC-LC, `mp4a.40.5` HE-AAC) →
    `Container::Mp4` — é assim que o TIDAL serve BTS (`.flac` cru e
    `.m4a`) e como o TidalFast trata. O `Container::Adts` fica para
    streams `.aac` crus, que o BTS não serve nesta fase.
  - `ManifestSource::Dash(xml)` → `Dash { mpd: xml }` (o engine varre o
    `ContentProtection` de novo — defesa em profundidade).
  - Falha de resolução de um id aborta a fila com `Notice` legível (o
    Display do `ApiError` nunca carrega segredos — garantia do crate).
- Controles: `pause/resume/toggle/seek/volume/next/prev(&mut self, cx)` —
  mandam o `Command` e notificam; o estado muda quando o evento chega.
- Sessão: observe da sessão sincroniza o slot; fora de `SignedIn` com
  reprodução em curso manda `Command::Stop` — **logout para a reprodução**
  (decisão registrada no ledger da fase).

### 4. `main.rs` — `--play <id[,id...]>`

- `play_ids_from_args()`: varre `std::env::args` (sem clap); aceita
  `--play 1,2,3` e `--play=1,2,3`; parse u64 por vírgula, o que não
  parseia é ignorado; sem ids, `None`.
- O `Player` é criado antes da janela e vai para o `Shell` (campo
  `_player`, a barra viva é a Task 7) — mantido vivo como a `Session`.
- Com `--play`, `player.play_ids(&ids)` é chamado na largada: sem API
  ainda, o `pending` desata sozinho no `SignedIn` da restauração. Sem o
  arg, o `Player` nasce `Idle`.

## TDD

Passo 1/2 (testes primeiro, FAIL): os testes foram escritos antes do
código final e falharam no primeiro ciclo com falhas reais encontradas e
corrigidas:

1. `ESTADO: Notice("resposta ilegível: expected ',' or '}' at line 1
   column 131")` — o manifesto BTS da fixture de teste levava aspas sem
   escapar no envelope JSON → corrigido o escape.
2. fixture `frag.mp4` é MP4 **fragmentado** (DASH; o `HttpFile` inteiro
   não decodifica) → os testes de stream passaram a usar o `long.mp4`
   progressivo (o mesmo que os testes do motor usam para `HttpFile`).
3. `assert!(stats.played_frames() > 0)` corria antes de qualquer write
   (o `Started` dispara antes do primeiro write) → reordenado: primeiro a
   posição pelo tique, depois os frames.

Passo 4 (PASS): `nix develop -c cargo test -p tidalgpui` → **32 passed**
(4 novos do player), e `tidalgpui-tidal` → **97 passed**.

Testes (`crates/app/src/player/tests.rs`, `#[gpui_kit::test]`, sem
dispositivo e sem rede externa — sessão contra o `test_server` da F1, como
os testes de sessão; `PacingOutput` dá 20 ms de relógio por write para o
motor tocar em tempo observável; fixtures de `engine/tests/fixtures`):

- `play_ids_starts_and_sets_playing` — a sessão restaura (`SignedIn`),
  `play_ids([77646168])` resolve catálogo+manifesto, o motor decodifica o
  fixture e toca na saída falsa: `Playing { id, paused: false,
  duration_secs: 369, actual_quality: High }`, frames escritos na saída
  (`stats.played_frames() > 0`) e a posição avançando pelo tique de 250 ms.
- `event_skip_sets_notice` — o stream recusa na hora (`FetchError::Permanent`
  no fetch injetado): o `Skipped` do motor vira `Notice`, sem URL nem
  token no texto, e sobrevive ao `QueueEnded`.
- `generation_drops_stale_play` — dois `play_ids` seguidos, o playbackinfo
  da 1ª resposta em 500 ms: a fila da 2ª vence (`Playing { id: 2 }`) e,
  depois da resposta atrasada chegar e ser descartada (espera de 700 ms),
  o estado segue `Playing { id: 2 }`.
- `controls_drive_the_engine` — pausa/retoma pelo evento (`Paused`/
  `Resumed`), `Next` → faixa 2, `Prev` (faixa no começo) → volta para a 1,
  `toggle` pausa, volume e seek não abandonam a faixa. (Este teste também
  é o consumidor dos controles enquanto a Task 7 não os liga; o
  `#[allow(dead_code)]` do bloco documenta isso.)

## Verificação

- `nix develop -c cargo test -p tidalgpui` → 32 passed (0 failed).
- `nix develop -c cargo test -p tidalgpui-tidal` → 97 passed.
- `nix develop -c cargo clippy --workspace --all-targets -- -D warnings` → 0.
- `nix develop -c scripts/check.sh` (fmt + clippy + testes do workspace) → **0**.
- Fumaça: `nix develop -c timeout 8 cargo run -p tidalgpui; echo $?` → **124**
  (sem `--play`, o shell abre offline e fica de pé).

## Arquivos

- Criados: `crates/app/src/player.rs`, `crates/app/src/player/tests.rs`.
- Modificados: `crates/app/src/main.rs` (módulo + `--play` + player na
  janela), `crates/app/src/shell/mod.rs` (`Shell` segura o `Entity<Player>`),
  `crates/app/Cargo.toml` (async-channel; audio-out `test-support` em dev),
  `Cargo.toml` (async-channel no workspace), `Cargo.lock`,
  `crates/tidal/src/api.rs` (`TidalApi::get_bytes`).

## Auto-revisão

- Segredos: nenhuma URL de stream em log (o fetch não loga nada; o `tidal`
  loga só método+caminho sem query); erros via `without_url()` e mensagens
  do próprio `tidal` (sem URL); `Player` sem `Debug` derivado; `PlayerState`
  só carrega id/posição/qualidade/aviso legível. Testes afirmam ausência de
  `http`/token no aviso.
- DRM: nada mudou na fronteira — o `playback_info` recusa protegido antes
  de qualquer URL (`StreamProtected`, testado na T4) e o engine varre o
  MPD de novo; o app não baixa nada de manifesto protegido.
- Interface otimista: `Loading` na hora; a geração descarta resposta velha
  (testado com resposta atrasada de 500 ms).
- Pausa sem CPU: é do motor (T5, testado lá); o tique de 250 ms do app lê
  um átomo e não notifica sem mudança.
- `engine`/`audio-out`/`model` continuam sem depender de `tidal` — a ponte
  é toda no `app` (a única adição no `tidal` é o `get_bytes` de rede que o
  app pede pelo próprio cliente da sessão).

## Preocupações

1. **`Container::Adts` nunca sai desta ponte hoje**: o BTS do TIDAL serve
   AAC em MP4 (`.m4a`); se algum dia vier `mimeType: audio/aac` (ADTS),
   o mapeamento por codec precisará do mime — hoje `container_of` só olha
   o codec e mandaria MP4. Decisão documentada em `container_of`.
2. **Resolução aborta a fila no primeiro id que falha** (com `Notice`
   legível). Pular o id falho e tocar o resto é o comportamento do engine
   em reprodução (skip), mas na resolução inicial preferi previsibilidade:
   o usuário vê POR QUE não tocou. Se o épico quiser pular-e-continuar
   aqui também, é uma mudança local em `resolve`.
3. **Logout**: para a reprodução via `Command::Stop` no observe da sessão
   (ledger). Um `Skipped` em série do fetch após o logout não ocorre (o
   Stop é imediato); o slot da API fica vazio até o próximo login, e o
   fetch nesse meio-tempo devolve `Permanent` (pula) — inofensivo.
4. **O tique de posição corre sempre** (4 acordadas/s lendo um átomo);
   em `Idle` não notifica. Simplifica o ciclo de vida (nenhuma tarefa a
   reiniciar em play/resume); custo desprezível.

---

## Correção da revisão — política de falha da resolução (Review Focus 1)

**Achado (Importante):** `resolve()` usava `?` no `api.track(id)` e no
`api.playback_info(...)` — UM id que falhava abortava a fila inteira. A
política da fase é **pular e continuar**: a faixa recusada/morta é pulada
com aviso legível e o RESTO da fila toca.

**Commit:** `fix(app): id que falha pula a faixa, não a fila`.

### O que mudou

1. **`Resolved` ganhou `skipped: Vec<(TrackId, String)>`** — o registro de
   cada id que falhou com a razão legível (o `Display` do `ApiError`;
   nunca URL/token — garantia do crate `tidal`). `resolve()` não retorna
   mais `Result`: nenhum `?` aborta; cada id é resolvido por
   `resolve_one(api, quality, id)` e o erro vira entrada em `skipped`.
2. **`apply_resolved`** (geração intacta):
   - fila **não vazia** → `meta` + `Command::Play { queue, index: 0 }`
     como antes; havendo recusas, o estado passa por
     `Notice(skip_notice(&skipped))` até o `Started` da faixa que tocou o
     substituir (uma linha, sem spam);
   - fila **vazia** (tudo falhou) → o motor NÃO recebe `Play` nenhum
     (nunca fila vazia) e o estado fica em `Notice` com a razão da
     primeira recusa — nada fica preso em `Loading` e nada entra em curso;
   - o `Err` do tipo continua existindo só para o caminho do
     `JoinError` (tarefa do runtime morta) → `Notice(CRASH_NOTICE)`,
     também sem `Play`.
3. **`skip_notice(&[(TrackId, String)])`** — UMA linha em inglês (padrão
   do toast da Task 7): `"1 track couldn't be played: <razão>"` /
   `"2 tracks couldn't be played: <razão>"`; a contagem e a razão da
   primeira, sem URL nem token. O detalhe completo (ids + razões) fica
   neste relatório, não na UI.
4. **Intacto:** `Notice` sobrevive a `QueueEnded`, guarda de geração,
   fluxo `--play`, mapeamento BTS/DASH, controles e o resto.

### Testes (TDD — escritos antes, falharam, passaram)

- `resolution_failure_skips_to_next` — o servidor recusa o id 1 no
  catálogo (404) e serve o id 2 (catálogo + BTS + fixture MP4):
  primeiro o aviso (`"1 track couldn't be played: o TIDAL não encontrou
  isso"`, sem `http`), depois `Playing { id: 2 }` e frames na saída
  falsa (`until` nos writes — o `Started` vem antes do 1º write, mesma
  corrida já vista no ciclo do play simples).
- `all_failed_shows_notice` — os dois ids 404: o aviso
  `"2 tracks couldn't be played: o TIDAL não encontrou isso"`, ZERO
  chamadas no `FakeFetch` (`calls: AtomicUsize` — prova de que o motor
  não recebeu `Play`) e o estado segue no aviso depois de 300 ms (nada
  em curso).

`FakeFetch` dos testes agora conta as buscas (`calls`), para provar a
ausência de `Play` sem espiar o motor.

### Verificação da correção

- `nix develop -c cargo test -p tidalgpui` → **34 passed** (6 do player),
  0 failed.
- `nix develop -c scripts/check.sh` (fmt + clippy `-D warnings` + testes
  do workspace) → **0**.

---

## Correção da revisão final do épico — três MINORs

**Commit:** `fix(app): 429 segura a faixa e fila velha para`.

### 1. Stream com 429 pulava a faixa em vez de segurar

`TidalFetcher::get_bytes` mapeava 5xx e `Network` para `Transient`, mas o
429 do stream cru chega como `ApiError::Status { status: 429 }` (o
contrato do `Fetch` e o plano dizem 429 = transitório: segurar + backoff)
— sem braço próprio, caía no `Permanent` e a faixa era pulada. Fix:

```rust
Err(ApiError::Status { status, .. })
    if status == 429 || (500..600).contains(&status) => Err(FetchError::Transient),
Err(ApiError::RateLimited | ApiError::Network(_)) => Err(FetchError::Transient),
```

O braço do `RateLimited` fica por defesa (o `get_bytes` do `TidalApi` hoje
nunca o produz — só o `get_json` do pipeline o produz —, mas o contrato do
fetcher o cobre dos dois jeitos). Teste novo, unitário sobre o mapeamento
`stream_429_is_transient_not_permanent` (`#[test]`, servidor local +
`TidalApi` de teste montado como nos testes do crate `tidal`): 429 →
`FetchError::Transient` e, na mesma prova, 403 → `Permanent("o stream
respondeu HTTP 403")`.

### 2. `play_ids` com tudo falhando deixava a fila velha tocando

Quando a resolução nova produzia fila vazia, nada ia ao motor — e a fila
ANTERIOR continuava tocando com a UI mostrando o aviso do pedido novo. Fix
em `apply_resolved`: fila vazia **e** o estado em `Playing` →
`Command::Stop` (o pedido do usuário vence o que estava em curso); fora de
`Playing`, nada a fazer. E o `Event::Stopped` agora preserva aviso
pendente, como o `QueueEnded` já fazia — o `Stopped` que o próprio Stop
gera não apaga o aviso que explica a parada. Teste novo
`all_failed_play_stops_the_old_queue`: play bem-sucedido na faixa 2, depois
`play_ids` só com a faixa 1 (404) → `stats.stops() >= 1` na saída falsa
(o `Stop` chegou ao motor) e o estado permanece
`Notice("1 track couldn't be played: …")` — nada em curso.

### 3. `#[allow(dead_code)]` velho em `runtime()`

O acesso direto ao runtime agora é usado pelo fetch do player (e já era
pelos testes); o allow saiu de `crates/app/src/runtime.rs` e o doc ganhou
o consumidor. Confirmado pelo clippy `-D warnings`.

### Verificação

- `nix develop -c cargo test -p tidalgpui` → **40 passed** (8 do player),
  0 failed.
- clippy `-p tidalgpui --all-targets -- -D warnings` → 0; `cargo fmt
  --all --check` → 0.
- `nix develop -c scripts/check.sh`: as duas rodadas falharam em
  `tidalgpui-engine --lib` (`transient_failure_holds_and_retries`, "evento
  não chegou em 5s") — crate de OUTRO agente, em trabalho em voo em
  `crates/engine` (a árvore também tinha `crates/tidal` sujo no momento).
  Conforme o processo combinado: reintentado após 1 minuto, mesma falha
  alheia, e o escopo foi verificado por crate: o `tidalgpui` (o único
  crate tocado) está todo verde. Commits concorrentes na main
  (`1f92f3d` quality pill, `a2b7440`, `666f36c`) entraram antes deste; o
  commit ficou restrito a `crates/app` (3 arquivos).


