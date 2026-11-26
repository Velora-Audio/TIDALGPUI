# TidalGPUI: design

Data: 2026-11-26. Nome de trabalho: `tidalgpui` (nome final do produto ainda aberto).

## Intenção

Um cliente desktop nativo para TIDAL, do próprio autor, fiel ao TIDAL em visual e
comportamento, como o TidalFast já é, mas:

- com GPUI (via GPUI-KIT 0.11) no lugar de egui, pelo potencial do GPUI;
- num repositório único e monolítico, sem a forma "microsserviço" do Talune
  (core/protocol/client/audio em repositórios que dependem uns dos outros);
- com macOS como alvo de primeira classe, além de Linux e Windows (o TidalFast
  não roda no Mac).

O Talune segue outro caminho de produto (não ser o TIDAL). Este projeto é a
variante fiel. Ele também é o primeiro passo de um ecossistema de apps do autor:
as camadas de sistema (áudio, bandeja, mídia, instância única, update) devem
sair daqui reutilizáveis.

## Objetivos

- Paridade de funcionalidades com o TidalFast, exceto o runtime de plugins
  TidaLuna.
- Visual TIDAL conforme `labs/TidalFast/docs/_reference/tidal-ui-spec.md`
  (tokens, métricas, tipografia com Hanken Grotesk, movimento), temas escuro e claro.
- Linux, Windows e macOS a partir do mesmo código.
- Crates separados por camada, cada um extraível para outro app sem reescrita.

## Não objetivos

- Plugins e temas TidaLuna (`src/luna/`, `src/plugins/`, `ui/plugin_*`,
  `css_filter`, `theme_*` de tema Luna, store Luna).
- Mobile e web, por ora.
- Compatibilidade de arquivos de configuração com o TidalFast ou o Talune.

## Anti-objetivos (falha mesmo que funcione)

- Repetir a estrutura do Talune: protocolo versionado entre partes, processo
  sidecar, named pipe ou IPC entre crates do próprio app. Tudo roda no mesmo
  processo com chamadas diretas.
- Navegador embutido (WebView) para desenhar a interface.
- Telemetria, backend hospedado, fontes de áudio fora do TIDAL.
- Decifrar DRM (Dolby Atmos incluído) ou anunciar capacidade que o engine não tem.
- Interface que pisca ou desfaz a ação do usuário enquanto o TIDAL responde
  atrasado (ver "Interface otimista").
- Trabalho bloqueante na thread da UI.

## Restrições

- GPUI-KIT `=0.11.0` do crates.io (tag `v0.11.0` em `labs/GPUI-KIT`), que fixa
  `gpui-pre =0.3.14`. Ler as guias do GPUI-KIT antes de escrever UI:
  `website/docs/design-guides.md`, `website/docs/coding-guides.md`, e o índice
  `https://gpui-kit.com/llms.txt` (cada página tem versão `.md`).
- Toolchain fixada por `rust-toolchain.toml` e ambiente por `flake.nix` próprio
  (NixOS; dependências de sistema do GPUI: wayland, vulkan, xkbcommon, xcb,
  fontconfig, alsa).
- Credenciais OAuth do TIDAL: primeiro as de `settings.json`; vazias, os ids
  públicos que os clientes abertos já usam (python-tidal, TidalFast, Talune),
  embutidos em base64 duplo. Nunca em log, `Debug` ou mensagem de erro.
  (Revisado na F1: TidalFast e Talune já fazem assim; sem isso o login exigiria
  configuração manual.)
- Arquivos de estado legíveis, versionados para compatibilidade futura, gravados
  atomicamente (temporário + fsync + rename).
- Para cada funcionalidade, escolher a melhor base entre TidalFast e Talune e
  reproduzi-la. Código do Talune (do autor) pode ser trazido livremente de
  `talune-core`, `talune-protocol` e `talune-audio`, sem créditos. Código do
  TidalFast (MIT) é preferencialmente reescrito a partir dele; se um trecho for
  portado de forma substancial, o aviso MIT vai para `THIRD-PARTY.md`, que a
  licença exige.
- Verificação: Linux aqui (build, clippy, testes, execução). macOS e Windows nas
  máquinas do autor: cada fase que toca código de plataforma entrega um roteiro
  de teste curto para ele rodar. Testes de fumaça ao vivo com a sessão TIDAL do
  autor no app de desenvolvimento; token fora do git e de logs.
- Fonte Hanken Grotesk (OFL) embutida; as fontes Square Sans do TIDAL são
  proprietárias e não entram.

## Abordagens consideradas

| | Abordagem | Troca | Decisão |
|---|---|---|---|
| A | Workspace Cargo com crates por camada, tudo no mesmo processo | Mais crates para manter; fronteiras claras, extração trivial, delegação por crate | **Escolhida pelo autor** |
| B | Crate único, camadas em módulos | Build simples; extrair depois exige desembaraçar | Descartada: o autor quer crates separados |
| C | Copiar `talune-core` inteiro e pôr GPUI em cima | Início rápido; herda dispatch/protocolo que o autor quer evitar | Descartada |

## Arquitetura

```
source/
  Cargo.toml            workspace
  flake.nix, rust-toolchain.toml
  crates/
    model/      tipos do domínio, sem I/O
    tidal/      cliente da API TIDAL
    library/    persistência local (SQLite)
    engine/     reprodução
    audio-out/  saída de áudio por plataforma          (reutilizável, sem TIDAL)
    platform/   integração com o sistema operacional    (reutilizável, sem TIDAL)
    app/        binário GPUI-KIT
  assets/       fontes, ícones, traduções
  docs/
```

Dependências num sentido só:

```
app ──► engine ──► audio-out
 │        │
 │        └──► tidal ──► model
 ├──► library ──► model
 ├──► platform
 └──► model
```

`audio-out` e `platform` não dependem de `model` nem sabem o que é TIDAL.
`engine` não conhece GPUI. Só `app` depende de GPUI-KIT.

### model
Track, Album, Artist, Playlist, Mix, Video, Page/Module (Home, Explore), Lyrics,
Credits, Quality, Queue e seus itens, ids tipados. `serde` apenas. Tipos úteis de
`talune-protocol` podem ser trazidos; o crate não é um contrato versionado.

### tidal
Auth (login por dispositivo e PKCE, refresh, armazenamento do segredo no
chaveiro do sistema), catálogo v1/v2/OpenAPI, pages (Home, Explore, Feed),
busca, favoritos remotos, playlists e pastas, mixes e rádio, letras, créditos,
playbackinfo e manifests (BTS, DASH, HLS de vídeo), Upload, My Activity, eventos
de reprodução (play report). Base: `talune-api`; comportamento e limites
conhecidos: `TidalFast/docs/_reference/tidal-api.md` e `how-it-connects.md`;
fixtures JSON de `TidalFast/src/api/tidal/fixtures/` como casos de teste
(fixtures são dados, não código). Async sobre tokio + reqwest (rustls), proxy
HTTP/SOCKS.

### library
SQLite: favoritos em cache, histórico, buscas recentes, salvar para depois,
fila persistida, downloads (estado e progresso), estatísticas de reprodução.
Base: `talune-library`.

### engine
Fila de reprodução (regras de `TidalFast/docs/_reference/queue.md`, que são o
contrato), resolução de stream, download e buffer, decode (FLAC, AAC-LC,
HE-AAC, ALAC em MP4), DASH, gapless, crossfade, equalizador (incl. AutoEq/APO),
limiter, resample, streaming adaptativo, downloads offline, modo offline, espera
e retomada na perda de rede, vídeo (demux e decode do HLS, frames entregues à
UI). Expõe uma API de comandos e um fluxo de eventos/estado; roda em threads e
runtime próprios. Base: `talune-player` e `talune-playback`.

### audio-out
Trait de saída: abrir dispositivo com formato, escrever PCM, pausar sem consumir
CPU, seguir o dispositivo padrão, reabrir após falha, listar dispositivos.
Implementações: compartilhado multiplataforma (cpal), exclusivo bit-perfect
WASAPI (de `talune-audio/windows/sidecar`, sem o pipe), CoreAudio hog (de
`talune-audio/apple`), ALSA hw direto no Linux.

### platform
Bandeja (StatusNotifier, área de notificação, barra de menu), controles de mídia
(MPRIS, SMTC, Now Playing), teclas de mídia, instância única com repasse de
argumentos e links, iniciar com o sistema, estado de energia e rede, gravação
atômica de arquivos, diretórios padrão, auto-update verificado (assinatura),
notificações do sistema, idiomas preferidos do sistema.

### app
GPUI-KIT. Janela com barra de título própria, sidebar, top bar, área de páginas
com navegação voltar/avançar, player bar, painel de fila, now playing.
Páginas: Login, Home, Explore, Feed, Busca (sugestões e resultados), Álbum,
Artista, Playlist, Mix, Coleção (faixas, álbuns, artistas, playlists, mixes,
vídeos, pastas), Downloads, Upload, My Activity, Configurações, Equalizador,
letras, créditos, vídeo com picture-in-picture, diálogos e menus de contexto,
layout estreito. Tema TIDAL escuro e claro, 16 idiomas.

Estado e fluxo, seguindo a regra do TidalFast: views desenham e emitem ações;
ações são aplicadas fora do borrow da view; rede e áudio ficam no `tidal`/
`engine`, nunca na thread da UI. Em GPUI isso vira: `Entity` por domínio
(sessão, player, fila, biblioteca, navegação), views observam entidades,
`Action`s tipadas para teclado e comandos, `cx.spawn`/`background_executor`
para ponte com o runtime tokio. Listas longas com `VirtualList`/`DataTable`.

### Interface otimista
Um controle mostra o resultado no instante do clique (faixa clicada é a que
toca, Next tira a cabeça da fila, favorito marcado). O backend torna isso
verdade depois; uma resposta que ainda descreve o estado anterior à ação é
obsoleta e não pode desfazer o que o usuário fez.

## Mapa de funcionalidades (fases)

Verificação em dois níveis:
- **Por tarefa** (barato, a cada entrega de subagente): `cargo check`, `clippy
  -D warnings` e `cargo test` só do crate tocado. Base do veredito bom/ruim.
- **Por fase/épico** (caro, uma vez ao fim de cada F): testes do workspace,
  build release, fumaça ao vivo no Linux com a sessão TIDAL do autor, e roteiro
  de teste para macOS/Windows quando a fase tiver código de plataforma. A fase
  seguinte só começa com isso verde.

- **F0 Fundação**: workspace, flake, toolchain, CI local (fmt, clippy -D
  warnings, test), janela GPUI-KIT com tema TIDAL, fonte e tokens.
- **F1 Conta e catálogo**: `model`, `tidal` (auth, sessão, catálogo básico),
  tela de login.
- **F2 Tocar**: `audio-out` (Linux compartilhado primeiro), `engine` (FLAC/AAC,
  BTS/DASH, fila, gapless), player bar.
- **F3 Navegação**: shell (sidebar, top bar, histórico), Home, Busca, Álbum,
  Artista, Playlist, Mix, Coleção.
- **F4 Reprodução completa**: painel de fila, now playing, letras, créditos,
  similares, rádio, crossfade, qualidade, streaming adaptativo.
- **F5 Sistema**: `platform` (bandeja, MPRIS/SMTC/Now Playing, teclas de mídia,
  instância única, autostart), saída exclusiva (ALSA, WASAPI, CoreAudio).
- **F6 Biblioteca**: `library`, favoritos, histórico, salvar para depois,
  downloads e modo offline.
- **F7 Ajustes**: configurações completas (proxy, conteúdo explícito e IA,
  metadados de áudio), equalizador, idiomas, tema claro, layout estreito.
- **F8 Extras**: vídeos e PiP, Explore, Feed, Upload, My Activity, update,
  empacotamento (AppImage/deb, MSI, DMG/.app).

### Paridade: o que conta
Paridade é com tudo que o TidalFast faz, exceto Luna, não só com o mapa acima.
Inclui também: botões de miniatura da barra de tarefas do Windows (`thumbbar`),
capas animadas em vídeo (`video_cover`), pausa de animação com janela coberta
(`occlusion`), notch, Touch Bar e menu do macOS, What's New, filtro de conteúdo,
autoscroll, texto bidirecional. Os de sistema entram no `platform` (F5); os
demais na fase da tela correspondente. O inventário fino sai da leitura de
`TidalFast/src/` no plano de cada fase.

### Atualização e assinatura (decisão do orquestrador)
Releases no GitHub do repositório; manifesto assinado com Ed25519, chave privada
com o autor, chave pública embutida. Builds sem assinatura de plataforma por
padrão; Apple Developer ID/notarização e assinatura Windows entram como passo
opcional do empacotamento quando houver identidade.

## Orquestração por subagentes

O autor quer: Opus orquestra, escreve cada prompt, delega e julga cada entrega
como boa ou ruim. Escala de modelos, do mais simples ao mais complexo:

| Nível | Modelo | Tipo de tarefa |
|---|---|---|
| 1 | `mistral/deepseek-v4-1-flash-1017` | mecânica: tipos serde a partir de fixture, tokens, strings de tradução, boilerplate |
| 2 | `mistral/zai-glm-5-3-flash` | um módulo com contrato e testes definidos |
| 3 | `antigravity/gemini-4-hydrogen` | funcionalidade de vários arquivos, telas da UI |
| 4 | `antigravity/gemini-4-neon` | concorrência, engine de áudio, FFI de plataforma, arquitetura GPUI |

Regras:
- Opus define fronteiras (assinaturas, traits, tipos) antes de delegar; o
  subagente recebe um escopo fechado num crate ou módulo, as páginas relevantes
  da documentação (GPUI-KIT, specs do TidalFast, código do Talune) e o comando de
  verificação.
- Julgamento: Opus roda `cargo fmt --check`, `cargo clippy -- -D warnings`,
  `cargo test` do crate e lê o diff. Veredito bom/ruim com motivo, registrado em
  `docs/superpowers/ledger.md`.
- Entrega ruim volta ao mesmo modelo uma vez com o motivo; falhando de novo,
  sobe um nível. Nível 4 falhando, Opus faz.
- Limite do Antigravity: quando um modelo Antigravity retornar erro de cota ou
  limite de uso, a tarefa vai para o reserva do mesmo nível, com o mesmo
  prompt, até a cota voltar. O ledger registra o substituto.
  - N3 `antigravity/gemini-4-hydrogen` → reserva `mistral/mistral-large-4`
  - N4 `antigravity/gemini-4-neon` → reserva `mistral/zai-glm-5-3` (GLM, não Flash)
- Commits sempre atômicos em `main`: uma mudança lógica por commit, cada um
  compilando sozinho; uma tarefa aprovada pode ter vários.
- Tarefas independentes rodam em paralelo; nunca dois subagentes no mesmo crate
  ao mesmo tempo.

## Testes

TDD nos crates sem UI (`model`, `tidal` com fixtures, `library`, `engine` com
áudio sintético e decoders contra referência, `audio-out` com saída nula). Na UI,
testes de comportamento com o suporte de testes do GPUI-KIT (`test-support`)
onde houver lógica; não testar dimensões puramente visuais. Regras da fila com
testes que reproduzem `queue.md`.

## Deixado ao construtor

- Nomes internos de módulos e tipos dentro de cada crate.
- Escolha entre crates de decode (symphonia, decoder HE-AAC dedicado) e de
  saída (cpal vs. backends diretos), dentro das restrições acima.
- Como embutir a ponte tokio ↔ executor do GPUI.
- Ordem das tarefas dentro de cada fase.
