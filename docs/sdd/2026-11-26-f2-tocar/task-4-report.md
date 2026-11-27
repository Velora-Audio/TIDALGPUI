> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 4 — relatório: `tidal`: playbackinfo e manifestos

Data: 2026-11-26. Commit: `c2e2c22` — `feat(tidal): playbackinfo e manifestos` (11 arquivos, +719, só `crates/tidal` e `crates/model`).

## Implementado

- **`crates/model/src/catalog.rs`**: `PlaybackManifest { actual_quality: AudioQuality, codec: String, source: ManifestSource }` e `ManifestSource { Bts { url }, Dash(String /* XML cru do MPD */) }`. `Clone + PartialEq` (estilo `PkceLogin`, que também carrega segredo); `Debug` manual em `ManifestSource` mostrando `"<stream url>"` / `"<mpd xml>"` — a URL do BTS e as URLs dentro do MPD carregam token na query e nunca saem no Debug (testado em `manifest_debug_hides_stream_urls_and_tokens`).
- **`crates/tidal/src/error.rs`**: variante nova `ApiError::StreamProtected` com `#[error("a faixa é protegida e não pode ser tocada")]`, sem URL nem corpo; incluída no teste de Display existente.
- **`crates/tidal/src/playback.rs`**: `TidalApi::playback_info(track, requested) -> Result<model::PlaybackManifest, ApiError>`.
  - `GET v1/tracks/{id}/playbackinfopostpaywall?audioQuality=<as_api>&playbackMode=STREAM&assetPresentation=FULL` via `get_json(Base::V1, …)`.
  - v1 recusado com `ApiError::Status` (código de protegido/disponibilidade) **ou** manifesto vazio, e pedido Lossless/HiResLossless → rota OpenAPI `GET v2/trackManifests/{id}?manifestType=MPEG_DASH&uriScheme=DATA&usage=PLAYBACK&adaptive=false&formats=…` (formatos por tier como no player oficial: Low `[HEAACV1]`, High `[HEAACV1,AACLC]`, Lossless `[…FLAC]`, HiRes `[…FLAC_HIRES]`), via `get_json(Base::OpenApi, …)`. Recusada de novo → o erro volta (testado). `drmData` não nulo na resposta → `StreamProtected`.
  - Log do fallback usa só o caminho sem query (`TIDAL GET /v1/tracks/{id}/playbackinfopostpaywall recusado; tentando trackManifests`).
- **`crates/tidal/src/dto/playback.rs`** (DTOs privados, padrão `dto/catalog`): `PlaybackInfoDto` (v1), `BtsManifestDto`, `TrackManifestsDto` (JSON:API do OpenAPI) e as conversões.
  - Manifesto vem em base64; se não decodificar, cai para o JSON/XML puro (cobre as duas formas).
  - `manifestMimeType` `application/vnd.tidal.bts` → `ManifestSource::Bts { url: urls[0] não vazia }`, codec do campo `codecs`; `application/dash+xml` → `ManifestSource::Dash(xml)` com o XML **passado como está** (parse fica no engine); codec tirado do primeiro `codecs="…"` do MPD (varredura simples, não é parse de MPD).
  - **DRM decidido ANTES de qualquer URL**: BTS com `encryptionType != "NONE"` ou `keyId` não vazio → `StreamProtected`; MPD (v1 ou OpenAPI) contendo `ContentProtection` → `StreamProtected` (defesa em profundidade, além da varredura que o engine fará); `drmData` na resposta OpenAPI → `StreamProtected`. Nenhuma descriptografia em lugar nenhum.
  - **Qualidade real**: `audioQuality` da resposta → `actual_quality` (fallback: inferido de codec/bitDepth/sampleRate, como no TidalFast); no OpenAPI, `formats[0]` (`FLAC`→Lossless, `FLAC_HIRES`→HiResLossless, `AACLC`→High, `HEAACV1`→Low). Preview (`assetPresentation`/`trackPresentation != FULL`) → erro legível.
- **`crates/tidal/src/api.rs`**: `api::testing::api` agora aponta também `openapi` para o servidor local (`{base}/v2`) — necessário para testar a rota OpenAPI; nenhum teste existente usava `Base::OpenApi`.
- Fixtures em `crates/tidal/tests/fixtures/` (dados copiados de `labs/TidalFast/src/api/tidal/fixtures/`, fora o de recusa que lá é inline no teste): `playbackinfo_bts.json` ← `playbackinfo_bts_flac.json`; `manifests_openapi.json` ← `trackmanifest_flac.json`; `manifest_dash.mpd` ← MPD decodificado de `playbackinfo_dash_hires.json`; `manifest_refused.json` ← resposta 200 com BTS `encryptionType:"OLD_AES"` + `keyId` + URL com token (`…?token=segredo-drm`), montada a partir do dado inline do teste `protected_streams_are_refused_never_decrypted` do TidalFast.

## Evidência TDD

1. Testes escritos primeiro (só `mod tests` em `playback.rs`, sem implementação): `nix develop -c cargo test -p tidalgpui-tidal -p tidalgpui-model` → **FAIL** (8× `E0599: no method named playback_info`).
2. Implementação (DTOs + `playback_info`/`track_manifest`) → **PASS**: `tidalgpui-tidal` 97 passed (6 novos: `playbackinfo_bts_maps_url_and_quality`, `drm_manifest_refused_without_urls`, `downgrade_surfaces_actual_quality`, `openapi_lossless_route_on_refusal`, `openapi_also_refused_is_an_error`, `dash_manifest_returns_xml`), `tidalgpui-model` 6 passed (incl. `manifest_debug_hides_stream_urls_and_tokens`).
   - `playbackinfo_bts_maps_url_and_quality`: URL exata da fixture (`…/abc/0.flac?token=t1~x`), `actual_quality == Lossless`, `codec == "flac"`, query com `audioQuality=LOSSLESS&playbackMode=STREAM&assetPresentation=FULL`, Debug sem token/host.
   - `drm_manifest_refused_without_urls`: `ApiError::StreamProtected`, Display/Debug sem URL (`segredo-drm` não aparece), e `server.requests().len() == 1` — o servidor não recebeu nenhum download.
   - `downgrade_surfaces_actual_quality`: pedido `HI_RES_LOSSLESS`, resposta LOSSLESS → `actual_quality == Lossless`; nenhuma chamada a `/v2/trackManifests` (v1 respondeu 200).
   - `openapi_lossless_route_on_refusal`: v1 403 → GET `/v2/trackManifests/77646168` com `manifestType=MPEG_DASH&uriScheme=DATA&usage=PLAYBACK&adaptive=false&formats=FLAC` (sem `FLAC_HIRES`); resultado Dash com o MPD **idêntico** ao decodificado da data: URL da fixture, qualidade Lossless, codec flac. Extra: `openapi_also_refused_is_an_error` (v1 403 + OpenAPI 404 → `Status{404}`).
   - `dash_manifest_returns_xml`: resposta montada em teste com o `manifest_dash.mpd` em base64 → `Dash(xml)` igual ao fixture byte a byte, qualidade HI_RES_LOSSLESS, codec flac; com `ContentProtection` injetado → `StreamProtected` e só 2 requisições (só manifestos, nenhum download).
3. `cargo clippy -p tidalgpui-tidal -p tidalgpui-model --all-targets -- -D warnings` → limpo; `cargo fmt -p … --check` → ok.
4. `nix develop -c scripts/check.sh`: passou numa execução (engine ainda não tinha o WIP novo); na suivante, falha **só em `crates/engine`** (WIP não commitado do agente paralelo da T3 — `decode.rs`, `ring.rs`), crate que não toquei. Retry após 1 min feito; continua falhando só no engine. Meu escopo (`-p tidalgpui-tidal -p tidalgpui-model` test/clippy/fmt) está 100% verde no commit.

## Arquivos

- `crates/model/src/catalog.rs` (novos tipos + teste de Debug)
- `crates/tidal/src/playback.rs` (novo: endpoint + fallback + testes)
- `crates/tidal/src/dto/playback.rs` (novo: DTOs + conversão + regras de DRM)
- `crates/tidal/src/dto/mod.rs`, `crates/tidal/src/lib.rs` (wiring)
- `crates/tidal/src/error.rs` (`StreamProtected`)
- `crates/tidal/src/api.rs` (testing: openapi local)
- `crates/tidal/tests/fixtures/{playbackinfo_bts.json, manifest_dash.mpd, manifest_refused.json, manifests_openapi.json}`

Não toquei em `Cargo.toml` raiz nem adicionei dependências (serde/serde_json/base64 já são workspace deps do crate).

## Auto-revisão

- Recusa de DRM acontece antes de construir qualquer `Bts { url }`, nos três caminhos (BTS v1, MPD v1, OpenAPI) + varredura de `ContentProtection` no XML (defesa em profundidade pedida). Testes assertam que o erro não carrega URL e que o servidor não recebeu download.
- Downgrade visível: `actual_quality` vem sempre da resposta (`audioQuality` v1 / `formats[0]` OpenAPI), nunca do pedido — teste com pedido HiRes e resposta Lossless.
- Segredos: Debug de `ManifestSource` esconde URL e XML; log usa só caminho sem query; `testing::api` agora manda o OpenAPI para o servidor local (evita teste bater em produção).
- `app` não quebra: o único `match` em `ApiError` fora do crate (`app/src/session.rs`) tem catch-all.
- `ManifestSource::Dash` carrega o XML cru como manda a lei — o parse (quick-xml) fica no engine (T5).

## Veio do comportamento do TidalFast vs. novo

- **TidalFast (rewritten, não copiado)**: formatos por tier do `trackManifests` e parâmetros da rota (`manifestType/uriScheme/usage/adaptive/formats` repetido); data: URL base64 do MPD; recusa de `drmData`/`encryptionType`/`keyId`/`ContentProtection` sem nunca descriptografar; inferência de qualidade por codec quando a resposta não diz; "a resposta, não o pedido, conta" (downgrade).
- **Novo/diferente neste cliente**: ordem v1-primeiro com fallback OpenAPI só em recusa de tier lossless (o TidalFast perguntava trackManifests primeiro para Lossless e re-perguntava para Max lossy — simplificado para a lei da task); `ApiError::StreamProtected` tipado (lá era `StreamError::Encrypted(String)`); `PlaybackManifest`/`ManifestSource` no `model` com Debug que esconde URLs; MPD entregue cru para o engine em vez de URLs de segmentos enumeradas; latch `manifests_protected` por sessão não foi portado (aqui cada faixa re-tenta a rota — decisão: manter simples; ver concerns).

## Concerns

- `scripts/check.sh` no workspace falha **só em `crates/engine`** (WIP do agente paralelo da T3 no working tree compartilhado: `decode.rs`/`ring.rs` não commitados). Retry após 1 min feito; meu escopo está verde. Nada meu aparece nos erros.
- A rota OpenAPI real é `https://openapi.tidal.com/v2/trackManifests/{id}` (`Base::OpenApi` já apontava para lá; só o helper de teste mudou).
- Não portei o latch `manifests_protected` (TidalFast para de perguntar trackManifests após um DRM). Se um sign-in PKCE systematically devolver `drmData`, cada faixa lossless faz 2 requisições. Aceitável nesta fase; fácil de adicionar depois se o ledger pedir.
- `preview` (assetPresentation/trackPresentation != FULL) vira `ApiError::Status{403}` com mensagem legível, não um erro dedicado.

## Fix da revisão de épico (2026-11-27) — commit `496fc09` `fix(tidal): manifestos sem Debug e recusa drmData no BTS`

Só `crates/tidal` (2 arquivos, +148/−8).

### MINOR 1 — Debug latente nos DTOs de manifesto

- Removido o derive `Debug` dos cinco DTOs de `dto/playback.rs` (`PlaybackInfoDto`, `BtsManifestDto`, `TrackManifestsDto`, `TrackManifestsDataDto`, `TrackManifestsAttributesDto`) — nenhum código usava; agora qualquer `format!("{:?}", dto)` **quebra em compile**, que é mais forte que um Debug redatado. Comentário no topo do módulo documenta o motivo (`manifest`/`urls`/`uri` carregam URLs de stream com token na query).
- **Auditoria crate-wide (Debug segurando URL/token) em `crates/tidal`**:
  - `dto/playback.rs` — era o único com URLs de stream: corrigido.
  - `dto/catalog.rs`, `dto/account.rs` — Debug derivado, mas os campos são ids/nomes/uuids de imagem (`picture` é uuid, não URL): OK.
  - `http.rs` — `HttpConfig` deriva Debug mas contém `ProxyConfig`, cujo Debug é manual e esconde a senha; `user_agent` não é segredo: OK.
  - `config.rs` — `Endpoints` deriva Debug com as URLs base públicas da API (sem token); `ClientIds`/`ClientConfig` têm Debug manual `"<set>"`: OK.
  - `error.rs` `ApiError` — Debug derivado, nenhuma variante carrega URL (`Network` usa `without_url()`, coberto por teste existente): OK.
  - `auth/pkce.rs` `PkceLogin` e `auth/device.rs` `DeviceCode` — Debug manuais redacted (já estavam): OK. `auth/error.rs` `AuthError` — sem URLs: OK. `post_token(url)` é parâmetro, não campo: OK.
  - `test_server.rs` — `ScriptedResponse`/`RecordedRequest` com Debug manual que esconde corpo, valores de cabeçalho e query: OK.
  - `model`: `ManifestSource` já tem Debug manual (`"<stream url>"`/`"<mpd xml>"`, testado); `Mix.image_url` é URL pública de artwork (sem token, já exibida na UI), não URL de stream: OK dentro da regra de segredos.
- Teste novo `dto::playback::tests::fixture_manifests_leak_no_urls_in_any_remaining_debug`: monta os DTOs a partir das fixtures reais (`playbackinfo_bts.json`, `manifest_refused.json`, `manifests_openapi.json`), decodifica os manifestos e extrai todos os fragmentos `https://…` (incl. a variante `&amp;` do MPD), e assert que nenhum aparece no Debug remanescente da corrente (`model::PlaybackManifest` de cada caminho) nem no Display/Debug do erro de recusa.

### MINOR 2 — `drmData` dentro do manifesto BTS

- `BtsManifestDto` ganhou `drm_data: Option<serde_json::Value>` (camelCase via `rename_all`, `#[serde(default)]` no struct; `null` vale ausente) e a recusa roda no mesmo lugar dos checks de `encryptionType`/`keyId`: `drm_data.is_some()` → `ApiError::StreamProtected`, antes de qualquer URL.
- Testes novos:
  - `dto::playback::tests::drm_data_inside_the_bts_manifest_is_refused_before_any_url` — BTS inline com `drmData` não nulo → `StreamProtected`, erro sem URL; e o caso negativo `"drmData":null` → manifesto aceito com a URL.
  - `playback::tests::drm_data_inside_bts_manifest_is_refused_before_any_url` — nível endpoint: servidor local responde 200 com esse BTS, `playback_info` devolve `StreamProtected`, o erro não carrega `token-drm-interno`, e `server.requests().len() == 1` (nenhum download além do próprio playbackinfo).

### Verificação do fix

- `nix develop -c cargo test -p tidalgpui-tidal` → **100 passed, 0 failed** (97 anteriores + 3 novos).
- `cargo clippy -p tidalgpui-tidal --all-targets -- -D warnings` → limpo; `cargo fmt -p tidalgpui-tidal --check` → ok.
- `nix develop -c scripts/check.sh` → **exit 0** (workspace todo verde desta vez; os WIPs paralelos de engine/app já tinham sido commitados).
