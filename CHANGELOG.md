# Changelog

## Auditoria v1 — 2026-12-01

Spec: `docs/superpowers/specs/2026-11-30-auditoria-v1-design.md` · Plano: `docs/superpowers/plans/2026-11-30-auditoria-v1.md` ·
Levantamentos: `docs/recon/auditoria-v1/` · Pendências: `docs/reviews/auditoria-v1-backlog.md`.

### Reprodução (crítico)

- **Músicas que não tocavam ("missing parameter playbackmode")**: o pedido de playbackinfo mandava `audioQuality`/`playbackMode`/`assetPresentation`/`videoQuality` em camelCase; o TIDAL exige minúsculas. Corrigido em faixas, vídeos, downloads e renovação de URL. (B3)
- **Play mais rápido — streaming portado do Talune**: o motor não baixa mais a faixa inteira antes do 1.º som. Uma thread de busca pede blocos à frente por `Range` e entrega ao decoder por um canal limitado (`sync_channel(3)`, o desenho do `talune-playback`); o mesmo leitor serve BTS e DASH (antes o DASH montava a faixa inteira na memória). Seek reinicia a busca no alvo; troca de faixa cancela a busca. (B1, Task 35)
- **Faixas hi-res longas ("Hurricane")**: saiu o teto de 256 MiB por faixa ("arquivo MP4 grande demais para decodificar em memória"); o MP4 é lido em fluxo e o gapless sai só do início do arquivo. (B2)
- **Fase de resolução sem esperas em série**: com o filtro de conteúdo ligado, catálogo e playbackinfo agora vão em paralelo; o resolver não reconfere o catálogo quando o manifesto já vale; resoluções concorrentes da mesma faixa são deduplicadas. (B1, B6)
- **Cache da 2.ª reprodução**: com o streaming progressivo a faixa deixou de ser gravada no cache de áudio (regressão pega pela suíte, corrigida duas vezes: pedaços desalinhados e sobreposição de janelas). Agora toca online em fluxo e grava a faixa completa para tocar offline depois. (B1/B2)
- **Rate-limit (429) sem enxurrada**: `Retry-After` respeitado até a fila de downloads (com piso), teto de tentativas no hold, um aviso por episódio em vez de um WARN por tentativa. (B6)
- **Vídeo**: clipes HLS tocam com som e imagem (decoder H.264 via OpenH264 carregado em tempo de execução; o som é o relógio); DRM continua recusado antes de baixar segmentos; pré-carga de clipe não entra mais em laço. (B4)
- **Capa animada**: passa a demuxar o MP4 real do TIDAL (AVCC → Annex B) — antes nunca pintava; o loop pausa com o "Tocando agora" fechado e não re-renderiza a janela inteira a 30 Hz; cores RGBA→BGRA corrigidas. (B5)
- **Formato real na pílula de qualidade** (ex.: "24-bit 96.0kHz"). (C4)

### Desempenho

- **Cache de capas estáticas e animadas sem "piscar"**: cada capa é baixada uma vez, na resolução máxima, e guardada em disco (arquivo por sha256 da URL, LRU real, 1/3 para capas fixas e 2/3 para MP4 animados, teto e limpeza em Configurações › Armazenamento); com cache quente a capa aparece no 1.º quadro; a capa da próxima faixa é pré-carregada. (Task 36)
- **GPU dedicada ligada por padrão** (Configurações › Geral › Avançado; requer reiniciar), com volta automática para a integrada se a dedicada falhar; o log mostra a GPU escolhida e o FPS médio (`tidalgpui::perf`). Guia em `docs/gpu.md`. (C9, Task 37)
- **Banco local no padrão do Talune**: sync com carimbo (sync parcial não apaga a coleção), histórico podado, fila restaurada validada, downloads conciliados com o disco, busca local nos favoritos offline, pré-carga a 30 s do fim. (Task 38)
- Tempo de carga de cada página no log (`tidalgpui::perf`). (C8)

### Interface

- Barra superior (voltar, busca, janela, avatar) flutua sobre o conteúdo, que rola por baixo; o banner offline desce a página junto. (C3)
- Barra de reprodução com fundo desfocado da capa atual. (C2)
- Clique na pílula de qualidade abre um modal com as 4 qualidades e um link para Configurações › Reprodução. (C4)
- Fila com capas e arrastar para reordenar nas duas listas. (C5)
- Modo compacto com a capa de fundo. (C6)
- Menus de contexto com a capa alinhada (álbum, playlist, mix); "Compartilhar" abre um modal leve com o link e "Copiar". (C7)
- Submenu da Coleção com fundo opaco; clicar em "Coleção" só abre o submenu e ele fecha ao clicar fora ou navegar. (C1, E1)
- Buscas recentes com capa. (D10)
- Botões em formato pill; maiúsculas com espaçamento maior. (A3, A4)

### Páginas

- Home com abas Para você / Seleções dos Editores / Uploads. (D1)
- Álbum: fundo da capa atrás do herói (centralizado), avatar do artista com fallback; créditos em até 3 colunas, sem recuo nos créditos adicionais, aba "Informação". (D2, D3, D4, A5)
- Artista: botões pequenos semitransparentes, setas dos carrosséis sempre visíveis (desabilitadas quando não há para onde rolar), abas Visão geral / Sobre com a biografia e "Os fãs também gostam". (D5, D6)
- Feed agrupado em Esta semana / Semana passada / Este mês / Antes. (D7)
- Vídeos em 16:9 em todo lugar. (D8)
- Playlist: fundo com blur forte da capa do 1.º disco, se estendendo atrás da barra superior. (D9)

### Coleção e configurações

- "Músicas" (antes "Faixas") é uma tabela só com Curtidas, com barra de filtro. (E2, E6)
- Aba Vídeos da coleção funcionando; grid de perfis responsivo; Salvar para mais tarde com vídeos; chip "Offline" por seção. (E3, E4, E5, E7)
- Configurações reorganizadas: Reprodução abre com Qualidade e Conteúdo (permitir explícito visível sem buscar); Idioma dentro de Aparência. (C10, B7)

### Código e texto

- Comentários de "diário de construção" removidos (refs de ticket, ondas, narração). (A1)
- Nenhuma menção ao TidalFast no código, testes, strings ou catálogos — o crédito de licença fica só em `THIRD-PARTY.md`. (A2)
- Texto de interface revisado (termos consistentes, pt-BR, ajudas atualizadas).

### Roteiro de fumaça (conferir ao vivo com a conta)

Nada abaixo foi testado com uma conta real — só com servidor falso e fixtures.

1. Tocar uma faixa comum: o som começa em ~1 s em rede normal.
2. Tocar "Hurricane" (ou outra faixa hi-res longa, > 10 min): toca do início ao fim, seek no meio funciona.
3. Tocar uma faixa, ficar offline (Configurações › modo offline ou desligar a rede) e tocar de novo: toca do cache.
4. Abrir um álbum com capa animada, "Capas animadas" ligada: o loop aparece no Tocando agora com cores certas.
5. Tocar um clipe: som e imagem sincronizados.
6. Navegar Home → álbum → artista → playlist duas vezes: na 2.ª vez as capas aparecem sem piscar.
7. Rodar com `RUST_LOG=tidalgpui::perf=info`: o log mostra a GPU escolhida e o FPS.
8. Enfileirar vários downloads: se o TIDAL limitar, aparece um aviso só, e a fila retoma sozinha.

## Áudio no macOS e no Windows — 2026-12-01

Spec: `docs/superpowers/specs/2026-12-01-audio-macos-windows-design.md` · Plano: `docs/superpowers/plans/2026-12-01-audio-macos-windows.md`.

### Reprodução

- **Música tocando no macOS**: backend CoreAudio compartilhado (`audio-out`), no formato da faixa (a unidade converte para o dispositivo); `pause` drena e libera, `resume` reabre sem zerar a posição. Antes o player montava `NoAudio` e nada saía da placa.
- **Música tocando no Windows**: backend WASAPI compartilhado com `autoconvert` (taxa e container por conta do sistema); mesmo ciclo de pausa/retomada; relógio nunca anda para trás. Verificação de compilação no alvo Windows; fumaça de runtime a cargo do autor.
- **Exclusivo bit-perfect continua futuro** (fase F5): o compartilhado não carimba bit-perfect em nenhuma plataforma.

### Interface

- **Topo da sidebar no macOS**: o botão recolher (`<|`) fica à esquerda, depois dos semáforos, com a marca losango ao lado (branca no tema escuro, preta no claro); com o rail recolhido, o expandir vai para a barra superior, na mesma altura. Nada clicável sob os semáforos.
