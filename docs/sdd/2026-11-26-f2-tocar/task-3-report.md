> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 3 — `engine`: decodificação e anel de PCM (F2/Tocar)

**Status:** implementado. Commits: `90dd002 feat(engine): decodificação de faixas` e `27f2ec2 feat(engine): anel de PCM e corte gapless do MP4` (main).

## Implementado

- `crates/engine/src/decode.rs` — `pub enum Container { Mp4, Flac, Adts }`; `pub fn decode<R: Read + Send + 'static>(input, container) -> Result<DecodedStream, DecodeError>`; `DecodedStream::{params, next_pcm}` (chunks de ~100 ms: alvo `sample_rate/10` frames, acumulando pacotes); `DecodeError` thiserror com 9 variantes, nenhuma carrega bytes de PCM.
  - **FLAC**: symphonia via `StreamSource` (leitor `Read` vestido de `MediaSource` não seekable — modelo do `SegmentReader` do Talune) → decodifica em fluxo, sem carregar o arquivo. 16 bits → S16Le; hi-res 24 bits → S32Le (amostra no topo do i32, 8 bits baixos zerados — assertado no teste).
  - **MP4**: container inteiro carregado em RAM na abertura (teto de 256 MiB → `DecodeError::Mp4TooLarge`), `Cursor` seekable para o symphonia (cobre MP4 fragmentado e não fragmentado, `moov` em qualquer posição). Corte gapless lido do `moov` pela porta do `stream/mp4.rs` do Talune: `elst` com priming>0 vence; sem ele `iTunSMPB`; sem comprimento, `mehd`. O corte vira descarte de `offset` frames na frente e limite `length` no fim, na taxa de saída (escala cobre HE-AAC que dobra a taxa).
  - **AAC/ADTS**: rusty_aac. ADTS: enquadramento manual sobre `Read` genérico (`rusty_aac::parse_adts` para o tamanho, `AacDecoder::new()` aprende a config do cabeçalho; primeiro quadro decodificado na abertura define `params`). MP4: `AacDecoder::with_config_bytes(extra_data)` quando há `AudioSpecificConfig`, com fallback para o decodificador AAC do symphonia; `output_sample_rate()` dobra para HE-AAC SBR (verificado: 22,05 kHz codificado → 44,1 kHz de saída). Pacotes `Again`/`Eof`/`InvalidData` são pulados (política Talune); `ResetRequired` reseta o decodizador.
- `crates/engine/src/ring.rs` — `pub struct PcmRing` de 3 s por `StreamParams` (capacidade `3*rate*frame_size` bytes): `new(params)`, `push(&[u8]) -> Result<(), RingError>` (cheio: descarta o bloco inteiro, conta `overflow`, devolve `Err(Overflow)`; bloco fora do alinhamento de frame → `Err(BadChunk)`), `pop(&mut self, out: &mut Vec<u8>) -> usize` (move tudo que está no anel para `out`), `fill(&mut self, out: &mut [u8]) -> usize` (puxada limitada para buffers de tamanho fixo, linhagem do `fill` do CoreAudio do Talune), `params`, `capacity_frames`, `buffered_frames`, `overflow`. `RingError` thiserror sem bytes.
- `crates/engine/src/lib.rs` — declara `decode` e `ring`.
- Deps: root `[workspace.dependencies]` ganha `symphonia = "0.6.1"` (default-features=false; features `flac,aac,isomp4,opt-simd` — as mesmas do Talune) e `rusty_aac = "2.0.1"` (default-features=false, como o Talune; o lock ficou em 2.3.0 por semver e foi pinado com `cargo update --precise 2.0.1` — checksum idêntico ao Cargo.lock do Talune). Engine ganha `audio-out`, `symphonia`, `rusty_aac`, `thiserror`.
- **Removido do engine**: `tidalgpui-tidal` e `tidalgpui-model` (vinham no Cargo.toml do crate e não eram usados; a restrição global manda `engine` sem depender de `tidal`).
- `THIRD-PARTY.md`: nova seção "Componentes de código" com symphonia (MPL-2.0) e rusty_aac (Apache-2.0 — licença confirmada no docs.rs/crate).

## TDD (evidência)

**Commit 1** — testes primeiro (`tests/decode.rs`), RED observado:
```
failures: aac_adts_decodes, flac_hires_decodes_s32le, he_aac_mp4_decodes_at_the_sbr_rate
panicked: 'decodifica FLAC hi-res: NotImplemented'  (idem ADTS e HE-AAC)
```
GREEN após a implementação: `3 passed; 0 failed` + clippy `-D warnings` limpo.

**Commit 2** — testes primeiro (stub para compilar: `mp4::trim_from_moov` devolvia `None`, `Trim::frames` e métodos do anel `unimplemented!`), RED observado:
```
mp4_trim_follows_itunswmpb: total 46080 não segue o iTunSMPB (30_000 ± 4410)   [falha comportamental: sem o corte o stream inteiro sai]
decode::mp4::tests::edit_list_provides_priming_and_length: left: None, right: Some(Trim{...})  (idem as 6 de parser)
ring::tests::ring_overflows_and_recovers: not implemented: anel de PCM
```
GREEN após a implementação: lib `7 passed`, integração `4 passed` — os 4 testes do brief (`flac_hires_decodes_s32le`, `mp4_trim_follows_itunswmpb`, `aac_adts_decodes`, `ring_overflows_and_recovers`) + `he_aac_mp4_decodes_at_the_sbr_rate` + 6 unitários do parser (elst v0/v1, edit vazio ignorado, iTunSMPB, mehd completando, elst vencendo mehd, escala para a taxa de saída). Durante o verde corrigi um bug **dos meus helpers de teste** (perdi o envolvimento da caixa `trak` ao portar os construtores do Talune), não da implementação.

## Verificação

- `nix develop -c cargo test -p tidalgpui-engine` → PASS (11 testes).
- `nix develop -c cargo clippy -p tidalgpui-engine --all-targets -- -D warnings` → limpo.
- `nix develop -c scripts/check.sh` → **0** (fmt + clippy workspace + testes workspace; inclui os crates `tidal`/`model` já com o T4 do outro agente commitado — 97 testes do tidal passando junto).
- Commit 1 verificado sozinho em worktree (`git worktree add` em `90dd002`): 3 testes PASS + clippy limpo. Commit 2 é o HEAD (verificado acima).

## Arquivos

- Criados: `crates/engine/src/decode.rs`, `crates/engine/src/ring.rs`, `crates/engine/tests/decode.rs`, `crates/engine/tests/fixtures/{hires.flac,tone.aac,he-aac.mp4,gapless.mp4,NOTICE.md}`.
- Modificados: `crates/engine/src/lib.rs`, `crates/engine/Cargo.toml`, `Cargo.toml` (root), `Cargo.lock`, `THIRD-PARTY.md`.

## Proveniência dos fixtures (todos < 60 KB)

- `hires.flac` (50 KB): **gerado** com ffmpeg do sistema — senoide 440 Hz, 24 bits/96 kHz estéreo, 0,4 s (`sine` + `flac -sample_fmt s32`).
- `tone.aac` (5 KB): **gerado** com ffmpeg — senoide 440 Hz, AAC-LC 44,1 kHz estéreo, 0,4 s, muxer `adts`.
- `gapless.mp4` (17,7 KB): **gerado** com ffmpeg (senoide 1,0 s, AAC-LC 128k, MP4 fragmentado `+frag_keyframe+empty_moov+default_base_moof`) + script python meu injetando `udta/meta/ilst/----/iTunSMPB` (a tag entra antes do `meta` do ffmpeg porque o parser lê o primeiro `meta`). Priming 1024 é o delay real do encoder (46080 frames decodificados = 1024 priming + 44100 música + 956 padding); a tag declara 30.000 amostras tocáveis para que o total só bate com o corte aplicado (sem corte: 46080, fora da tolerância ±4410). `mfra` removido (offsets ficariam podres ao crescer o `moov`); MP4 fragmentado com `default-base-is-moof` não tem offsets absolutos para corrigir.
- `he-aac.mp4` (6,3 KB): **copiado** de `labs/TidalFast/src/tidal_engine/fixtures/he-aac.mp4` (MIT, mesmo autor — é o mesmo bytes dos fixtures do Talune, com NOTICE).
- `NOTICE.md` no diretório de fixtures documenta tudo.

## Portado do Talune vs escrito do zero

**Portado (reescrito em pt-BR, mesma mecânica)**: seleção de decodificador (`Decoder::new` — rusty_aac quando AAC com `extra_data`, fallback symphonia; `reset` via re-criação pela config), caminho symphonia (`copy_to_slice_interleaved::<i16/i32>` + LE), `float_pcm` f32→int (ramo 16 e 32 bits), política de erros do rusty_aac (pula `Again`/`Eof`/`InvalidData`), skip/limite do corte no loop de pacotes (`next_chunk` do Talune), `stream/mp4.rs` inteiro na parte `moov` (walker de caixas, `elst`, `iTunSMPB` com os 5 campos hex, `mehd`, ordem de preferência elst>iTunSMPB, escala com arredondamento) + os 6 testes unitários dele (adaptados aos meus helpers), `StreamSource` sobre o molde do `SegmentReader` (não seekable, `byte_len` None).

**Escrito do zero**: acumulação de ~100 ms por chunk (o Talune devolve um pacote por chunk); dispatch por `Container` com MP4 inteiro em RAM na abertura; leitor de quadros ADTS sobre `Read` genérico (o Talune nunca lê ADTS cru — usei `rusty_aac::parse_adts` para o enquadramento); `PcmRing` (o do Talune é `Mutex`+`Condvar` por *frames* com bloqueio de quem empurra — o contrato do brief é outro: 3 s por params, descartar e contar); `DecodeError`/`RingError` tipados; `open_adts` (params do primeiro quadro); todos os fixtures e a injeção do iTunSMPB. O TidalFast foi consultado como referência de comportamento; a API `enable_gapless` que ele usa não existe no symphonia novo.

## Auto-revisão e desvios do brief

1. **`decode<R: Read + Send + 'static>`** — o brief pede `Read + Send`; o `'static` extra é forçado pelo `Box<dyn MediaSource>` do symphonia (e por mover o leitor para a thread que decodifica). Documentado no doc-comment; todo chamador real (arquivo, cursor, socket) satisfaz.
2. **`PcmRing::fill(&mut self, out: &mut [u8]) -> usize`** — o brief marca `fill(&mut self) -> usize?`; implementei como puxada limitada (devolve **bytes**), linhagem do `fill` do CoreAudio do Talune, para o T5 usar com períodos ALSA. `pop` devolve bytes movidos; `buffered_frames`/`overflow` são os acessores de leitura.
3. **`push` é tudo-ou-nada**: bloco que não cabe inteiro é descartado e contado — o anel nunca aceita "pela metade"; a política de espera/retentativa é do player (T5).
4. **MP4 buffering na abertura** (FLAC/ADTS seguem em fluxo): necessário porque packets de MP4 não fragmentado pedem seek e o `moov` pode estar em qualquer posição; é o mesmo caminho BTS do Talune (arquivo inteiro) e do TidalFast (download inteiro em RAM). Teto de 256 MiB com erro tipado.
5. **Não portei a varredura de fragmentos** (`trex`/`tfhd`/`trun` do Talune para achar duração sem `elst`): exigiria seek no arquivo todo; `elst`/`iTunSMPB`/`mehd` cobrem os MP4 do TIDAL. Fica como possível extensão.
6. **Sem fixture ADTS HE-AAC**: o ffmpeg do sistema não tem `libfdk_aac`; o fixture ADTS é AAC-LC. HE-AAC via rusty_aac está coberto pelo caminho MP4 (`he-aac.mp4`, taxa SBR dobrada); o caminho ADTS de HE-AAC (config do cabeçalho) é o mesmo decodificador, sem fixture real.
7. **symphonia 0.6.1 é a API reformulada** do projeto revivido (`core::codecs::audio::*`, `formats::probe::Hint`, `Track.codec_params: Option<CodecParameters>`) — a mesma que o código do Talune usa; conferi item a item no fonte vendado antes de portar. O novo `Packet` tem `trim_start`/`trim_end` (gapless do próprio demuxer) — não consumido (o Talune também não usa); anotado como refinamento futuro.
8. **Aneis concorrentes**: `PcmRing` é single-owner (`&mut self`, sem Mutex/Condvar) porque as assinaturas do brief mandam assim; se o T5 quiser decoder-thread→engine-thread, embrulha em `Mutex` — ou generaliza.
9. Removi deps não usadas `tidalgpui-tidal`/`tidalgpui-model` do engine (restrição da fase: engine sem TIDAL; nada as usava).

## Preocupações / para o T5

- O corte gapless do MP4 só existe para `moov` no começo do arquivo (walker do Talune para no `mdat`/`moof`) — MP4 com índice no fim decodiza inteiro, sem corte; os BTS do TIDAL são faststart (premissa do TidalFast/Talune).
- `DecodedStream` é `Send` (campos conferidos), mas não `Sync` — uma faixa por thread, como o padrão Talune.
- Contrato de chunk: blocos de ~100 ms garantem ≥ alvo e < alvo + 1 pacote (FLAC 96 kHz: ~128 ms; AAC 44,1 kHz: ~105 ms). `params` é fixo na abertura — troca de formato no meio do stream não é suportada (container único por faixa).
