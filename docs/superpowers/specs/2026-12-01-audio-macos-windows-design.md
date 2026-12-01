# Saída de áudio compartilhada no macOS e no Windows

Data: 2026-12-01. Fase: completar o `NoAudio` fora do Linux.

## Intenção e porquê

No macOS e no Windows o player monta `NoAudio` (`player.rs`, `system_outputs`):
o `open` devolve `Unavailable` e nada toca — o motor decodifica (o log mostra
o symphonia provando bytes) mas nenhum frame chega à placa. O app só é
testável de verdade com som. O pedido é cobrir as duas plataformas com
backends compartilhados provados, sem mexer no Linux (ALSA compartilhado e
exclusivo da F2/F5 continuam como estão) e sem antecipar o exclusivo
bit-perfect (fase própria, já planejada na F5).

## Metas, não-metas e anti-metas

Metas: tocar no dispositivo padrão compartilhado do macOS (CoreAudio) e do
Windows (WASAPI compartilhado com `autoconvert`), nos formatos que o motor
entrega (S16Le, S32Le com 24 válidos no topo); `pause` drena e libera,
`resume` reabre sem zerar `played_frames`; erro sempre tipado, nunca mudo.

Não-metas: modo exclusivo (hog/WASAPI-exclusivo) e bit-perfect; seletor de
dispositivo além do padrão (a UI já mostra "System default (shared)");
resampler próprio (o SO converte a taxa); seguir troca de dispositivo
padrão com o app aberto; volume por hardware.

Anti-metas: um backend que falha em silêncio; um stack novo por plataforma
além do necessário; trazer o IPC do sidecar Windows para dentro do app.

## Restrições

Contrato `Output`/`OutputFactory` de `audio-out` (push de blocos inteiros,
`write` antes de `start` é erro, `played_frames` monótono e congelado na
pausa). Processo do projeto: TDD nos crates sem UI, `cargo fmt --check`,
`clippy -- -D warnings`, `cargo test` do crate, commits atômicos em `main`,
THIRD-PARTY.md para dependência nova. Rede: crates.io alcança; Windows só
com verificação de compilação (`--target`), sem teste ao vivo aqui.

## Abordagens consideradas

**A. Nativos diretos por plataforma (escolhida).** CoreAudio via
`coreaudio-rs` no macOS e WASAPI via `wasapi` no Windows, ambos no modo
compartilhado, seguindo o monorepo talune-app (`audio/apple/apple-audio`,
`audio/windows/sidecar`, tag `audio-v1.1.0`) — que toca sem erro nas três
plataformas. O CoreAudio pede o formato da faixa e a unidade converte para
o dispositivo; o WASAPI abre `EventsShared` com `autoconvert: true`, então o
sistema converte taxa e container. Sem resampler nosso. Custo: duas
implementações FFI pequenas, cada uma no idioma da plataforma.

**B. cpal compartilhado multiplataforma (descartada).** Um código só para
mac+win, como manda a spec de desenho ("compartilhado multiplataforma
(cpal)"). Caiu por três motivos: o WASAPI compartilhado exige a taxa do mix
e sem resampler 44,1 kHz não toca — o resampler seria escopo novo, cego e
contra o ruling F2; o Talune prova zero-erro hoje com nativos, sem camada
extra; o cpal continua disponível para o futuro, e o exclusivo nativo da F5
não muda. O desvio da spec fica registrado aqui, com motivo, como manda o
processo (a escolha "cpal vs. diretos" é do construtor).

## O que será construído

Arquivos novos em `crates/audio-out` (nada no `engine`, nada na UI):

- `src/coreaudio.rs` (só macOS): porte do caminho shared de
  `audio/apple/apple-audio/src/coreaudio.rs` — AudioUnit HAL do dispositivo
  padrão, `StreamFormat` na taxa/canais da faixa (I16 até 16 bits, I32
  acima), ring `rtrb` de 2 s, callback contando frames tocados, `AliveListener`
  para queda de dispositivo. Sem hog, sem negociação física.
- `src/wasapi.rs` (só Windows): porte do caminho shared de
  `audio/windows/sidecar/src/win.rs` (`WasapiOutput`, `open_shared`,
  `plan_write`, `drain_measured`, `reopen_shared_default`) — COM em MTA,
  dispositivo padrão, `EventsShared` com `autoconvert`, render orientado a
  evento; `played_frames = submitted − padding`. Sem pipe, sem sessão, sem
  servidor: o motor usa o backend em processo. Sem `ContainerMap` (no shared
  com autoconvert o container pedido é o negociado; divergência vira
  `Unsupported`).
- `src/lib.rs`: módulos e exports por `cfg` (`coreaudio` no macOS, `wasapi`
  no Windows).

Adaptação ao nosso contrato (o do Talune retorna frames parciais; o nosso
`write` recebe o bloco inteiro): o `write` valida o formato ativo e consome
o bloco em loop, esperando espaço como o Talune (`FULL_WAIT`/`wait`), e
falha sem stream ativo; `start` com formato novo drena e reabre; `pause`
drena (teto 2 s, como o Talune) e solta o dispositivo; `resume` reabre com
os mesmos parâmetros; `stop` drena e fecha; `set_volume` segue `false`
(volume por software, como no ALSA compartilhado).

Fiação: `player.rs`, ramo não-Linux de `system_outputs` — macOS monta o
CoreAudio, Windows monta o WASAPI, resto continua `NoAudio`. Como no ALSA,
o `open` da fábrica não toca no dispositivo: a abertura real acontece no
primeiro `start` (é lá que os parâmetros da faixa existem). `Cargo.toml`
do crate + dependências do workspace: `coreaudio-rs 0.14`, `rtrb 0.3`,
`objc2-audio-toolbox 0.3`, `objc2-core-audio 0.3`,
`objc2-core-foundation 0.3`, `wasapi 0.26`. Erros mapeados para
`OutputError` (`Busy→InUse`, `NotFound→NoDevice`,
`FormatUnsupported→Unsupported`, resto `Failed`); remoção de dispositivo no
mac vira `NoDevice` no `write`.

Testes (TDD, no próprio crate): mapeamento de formato e de erros sem
dispositivo; `write` antes de `start` falha; `pause`/`resume`/`stop` no ciclo
da interface com duplo de dispositivo; `#[ignore]` ao vivo (silêncio de
0,5 s, pausa retoma sem zerar frames), como o `alsa_plays_silence_live`.
Verificação: `fmt`, `clippy -p audio-out --all-targets`, `cargo test
-p audio-out` no mac; `cargo check -p audio-out --target
x86_64-pc-windows-msvc`; fumaça ao vivo no mac (44,1 kHz, 48 kHz e hi-res
24-bit) pelo autor. Roteiro Windows a cargo do autor
(`docs/testing/f5-macos-windows.md`). THIRD-PARTY.md ganha as entradas
(licenças a conferir nos crates).

## Decidido

- Shared-only nas duas plataformas; exclusivo fica na fase F5.
- Taxa e container: pede-se o da faixa, o SO converte (AU / autoconvert).
- Sem enumeração de dispositivos e sem seguir troca de padrão nesta fase.
- `buffer_ms` das opções não parametriza mac/win (padrões do Talune); Linux
  inalterado.

## Para o construtor

Ordem: `coreaudio.rs` (+ testes + fumaça mac) antes de `wasapi.rs`. Manter
cada backend sem conhecer TIDAL, rede ou decode. Não portar `pipe.rs`,
`session/`, `server.rs`, `default.rs` do sidecar nem `format.rs`/
hog do apple. Onde o Talune retorna `anyhow`, usar `OutputError` direto.
Revisão de construtor: ler o doc como quem vai implementar sem voltar aqui;
o que travar volta em uma rodada só.
