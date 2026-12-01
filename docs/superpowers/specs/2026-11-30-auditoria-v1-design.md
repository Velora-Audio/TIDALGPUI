# Auditoria v1 — design

Data: 2026-11-30 · Branch: `feat/auditoria-v1` · Fonte: `auditoria v1.md` do autor (cópia em
`.superpowers/sdd/2026-11-30-auditoria-v1/auditoria-v1-original.md`).
Levantamentos que embasam cada item: `docs/recon/auditoria-v1/r1..r5*.md`.

## Objetivo

Fechar a lista da auditoria v1: reprodução rápida e robusta (faixas grandes, hi-res, vídeo),
cromo e páginas no comportamento pedido, coleção/configurações organizadas e código sem texto
de "diário de construção" nem atribuições indevidas ao TidalFast.

## Requisitos

IDs estáveis; o recon correspondente tem `arquivo:linha` e a causa raiz.

### A — Texto e estilo (r5)
- **A1** Remover comentários-ruído: refs de ticket `(Tnn)`, `Onda/Fase/FIX-GAP/r7 §n/etapa n`,
  narração de processo ("ruling da fase", "como pedido"), doc que só repete nome+valor de
  constante, aberturas genéricas. Manter: invariantes não óbvios, porquês de API, segurança.
- **A2** Nenhuma menção a TidalFast em `crates/` (código, comentários, nomes de teste, strings
  de UI, cabeçalhos `.po`). O crédito MIT do código efetivamente portado fica SÓ em
  `THIRD-PARTY.md` (listando os arquivos). Comportamento/dado da API do TIDAL é descrito como
  fato da API. `ABOUT_CREDIT` sai da tela Sobre. Histórico git não é reescrito.
- **A3** Texto em MAIÚSCULAS com espaçamento entre letras levemente maior que hoje, VISÍVEL.
- **A4** Botões e chips clicáveis em formato pill (raio total). Superfícies (cards, modais,
  capas) mantêm seus raios.
- **A5** Aba "Info" dos créditos aparece como "Informação" em pt-BR.
- **A6** Sem erro `could not find asset "icons/pencil.svg"`: o botão de editar usa um ícone existente.

### B — Reprodução (r1, r4)
- **B1** Clique→primeiro som próximo do Talune em rede real: o 1.º PCM sai sem baixar a faixa
  inteira (BTS progressivo por `Range`), filtro de conteúdo ligado não serializa as RTTs,
  resolver não reconfere catálogo quando o manifesto da fase 1 vale.
- **B2** Faixas MP4 grandes (hi-res longo, ex. "Hurricane") tocam: sem teto de 256 MiB por
  faixa; decode em fluxo; memória limitada por segmento.
- **B3** Toda requisição de playbackinfo (faixa e vídeo) envia `audioquality`, `playbackmode`,
  `assetpresentation` (e `videoquality`) em minúsculas.
- **B4** Clipes de vídeo HLS tocam com som e imagem; DRM continua recusado antes de buscar.
- **B5** Capa animada (vídeo-capa) pinta quadros em loop sobre a capa fixa quando ligada e há decoder.
- **B6** 429 do TIDAL: `Retry-After` respeitado até a fila de downloads, resoluções concorrentes
  da mesma faixa deduplicadas, teto de tentativas no hold, aviso de 429 em `debug` (um WARN no máximo por episódio).
- **B7** "Permitir conteúdo explícito" visível na aba Reprodução sem precisar buscar (resolvido em C10).

### C — Shell (r2, r4)
- **C1** Flyout da Coleção no sidebar com fundo opaco, mesma cor da barra de reprodução.
- **C2** Barra de reprodução com fundo desfocado: capa atual desfocada (mesmo pipeline CPU do
  now playing) sob véu escuro quando a preferência é Blur; opaca quando Color.
- **C3** Voltar/avançar, busca, controles de janela e avatar flutuam SOBRE a coluna de conteúdo
  (overlay); o conteúdo rola por baixo; banner offline vai junto no overlay.
- **C4** Clicar na pílula de qualidade da barra abre um modal leve com as 4 qualidades (marca a
  pedida, título mostra a real) e um link para as Configurações na aba Reprodução.
- **C5** Fila mostra a capa de cada faixa (linha e fantasma do arraste) e arrastar reordena
  tanto "A seguir (fila)" quanto "Próximas (contexto)".
- **C6** Modo compacto mostra a capa atual de fundo sob o véu.
- **C7** Cabeçalho dos menus de contexto alinhado (capa 38 px para álbum/playlist/mix, como na
  faixa); "Compartilhar/Copiar" abre um modal leve reutilizável com "Compartilhe com quem
  quiser" / "Músicas compartilhadas no TIDAL podem ser abertas em outros serviços" / [ícone link] Copiar,
  com o texto quebrando linha dentro do modal.
- **C8** Medir a lentidão: tempo por estágio de carga de página logado em `info` sob alvo
  `tidalgpui::perf`; sem otimização às cegas nesta auditoria.
- **C9** O adaptador de GPU escolhido aparece no log padrão; doc `docs/gpu.md` explica
  `ZED_DEVICE_ID`, `DRI_PRIME=1`, `prime-run`, `VK_ICD_FILENAMES`.
- **C10** Configurações na organização do TidalFast: Reprodução abre com Qualidade de áudio,
  depois Conteúdo (explícito/IA/bloqueados), Vídeo, Reprodução neste computador; Geral com
  Idioma dentro de Aparência; busca continua achando tudo.

### D — Páginas (r3, r3b)
- **D1** Home com 3 abas sempre visíveis: Para você (`home/feed/static`), Seleções dos Editores
  (`home/feed/editorial`), Uploads (`home/feed/uploads`; respeita "Ocultar Uploads").
- **D2** Fundo com capa do álbum fica ATRÁS do herói (empilhado), recorte center/center.
- **D3** Avatar do artista aparece no herói do álbum: usa a `picture` do 1.º artista e, sem
  ela, busca o artista; nunca some sem placeholder; imagem recortada redonda.
- **D4** Créditos: no máximo 3 cards por linha; lista "Créditos adicionais" sem recuo lateral.
- **D5** Página do artista: botões de ação com ícone pequeno centralizado, sem círculo,
  semitransparentes; carrosséis sempre com as duas setas, desabilitadas quando não há para
  onde rolar; Compartilhar abre o modal de C7.
- **D6** Página do artista com abas Visão geral / Sobre; Sobre tem a biografia e o carrossel
  "Os fãs também gostam".
- **D7** Feed agrupado em Esta semana / Semana passada / Este mês / Antes (semana começa na
  segunda, hora local).
- **D8** Cards e miniaturas de vídeo em 16:9.
- **D9** Playlist: fundo = capa do 1.º disco da playlist com blur forte; opção de trocar a
  imagem da playlist (se a API permitir; senão, documentar a recusa); o fundo se estende por
  trás da barra superior (não do sidebar).
- **D10** Buscas recentes mostram a capa do item.

### E — Coleção (r4)
- **E1** Clicar em "Coleção" no sidebar não navega: só abre o dropdown; navegação só pelas linhas do dropdown.
- **E2** Seção "Faixas" vira "Músicas" (pt-BR; "Songs" em inglês) com barra de filtro.
- **E3** Aba Vídeos da coleção lista os vídeos favoritos (grid 16:9).
- **E4** Perfis (artistas) em grid responsivo: colunas pela largura (mín. 212 px), cards redondos.
- **E5** "Salvar para mais tarde" completo: inclui vídeos.
- **E6** "Músicas curtidas" e "Coleção > Músicas" são o mesmo componente (uma tabela).
- **E7** Cada seção da coleção tem um chip "Offline" que filtra os itens baixados, com contagem.

## Decisões (respostas às dúvidas dos levantamentos)

| Dúvida | Decisão | Por quê |
|---|---|---|
| B1 buffer mínimo | começar com o 1.º PCM + hold atual (2 s→15 s) | igual Talune/TidalFast |
| B2 Hurricane > 256 MiB? | remover o teto por faixa de qualquer forma | hi-res longo passa de 256 MiB |
| B4 HLS ou DASH | HLS primeiro | maioria dos clipes |
| B5 resolução do loop | 640 px | custo de CPU |
| B6 pausar downloads ao tocar | não (só dedupe + Retry-After) | YAGNI |
| C2 blur real | GPUI não tem backdrop-filter → capa desfocada no CPU | honesto e visualmente "blur" |
| C4 modal × navegar | modal com link "Configurações" | atende os dois pedidos |
| C5 botões subir/descer | não | não pedido |
| C7 modal só faixa? | modal reutilizável (faixa, álbum, playlist, artista) | D5 também pede |
| C8 cache de imagem em disco | não agora; medir primeiro | sem evidência |
| C9 campo de GPU nas configs | não; log + doc | env é lido antes da janela |
| A2 crédito | só `THIRD-PARTY.md`; remover `ABOUT_CREDIT` e cabeçalhos `.po` | pedido do autor |
| A3 GPUI sem tracking | usar API de tracking se o GPUI do projeto tiver; senão helper que intercala U+200A só em rótulos maiúsculos | efeito visível |
| A4 pill | raio total em botões e chips clicáveis | pedido |
| A5 pt-PT | também "Informação" | mesma língua |
| D4 "padding" | recuo esquerdo de 57 px na lista de adicionais | diagnóstico r3 |
| D6 abas | Visão geral / Sobre | pedido |
| E1 teclado | Enter na linha abre o dropdown | sem hover |
| E7 chip | filtra, mostra "N offline"; estado não persistido | pedido literal |
| C10 Idioma | dentro de Aparência | igual TidalFast |

## Fora de escopo
Reescrever histórico git; cache de imagem em disco; DASH-vídeo; blur real de conteúdo vivo.

## Aceite
`cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` e
`cargo test --workspace` verdes (baseline: 0 falhas). `rg -i tidalfast crates/` vazio exceto
`crates/engine/tests/fixtures/NOTICE.md`. `rg '\(T[0-9]+\)' crates/` vazio.
