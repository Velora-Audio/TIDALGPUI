# Pedido do autor (2026-11-29) — paridade TidalGPUI × TidalFast (egui)

Erros presentes no TidalGPUI que o TidalFast não tem e devemos portar. Os dois são clones que
tentam ser idênticos ao TIDAL.

Repositórios:
- Alvo: `/home/gusmunix/Developer/TidalGPUI/source`
- Referência: `/home/gusmunix/Developer/TidalGPUI/labs/TidalFast`
- Talune: `/home/gusmunix/Developer/Velora Audio/{talune-app,talune-audio,talune-core,talune-protocol,talune-client,talune-design}`

Capturas em `/home/gusmunix/Imagens/Capturas de tela/`:
- `tidaloriginalcerto.png` (álbum no TIDAL) / `tidalgpui errado.png` (o nosso)
- `Captura_de_tela_20261129_112508.png` créditos do álbum no TidalFast (item 5)
- `..._113256-1.png` cabeçalho do artista (6)
- `..._113450-1.png` "Músicas mais populares", 5 faixas (6)
- `..._113740.png` listagem "ver todos" (6)
- `..._114408.png` Tocadas recentemente em grade (7)
- `..._114539.png` "Porque você ouviu" com capa (7)
- `..._115812.png` sidebar e menu de Coleção (12)
- `..._120041.png` barra de reprodução atual, transparente e errada (13/14)
- `..._120111.png` barra de reprodução certa (13/14)
- `..._120313.png` volume em popup vertical (17)

## Itens

1. Não toca conteúdo explícito e a opção não aparece nas configurações. Complemento: "clone
   totalmente a página [de configurações] do TidalFast".
2. Tela do disco: capa do álbum no fundo center/center com leve degradê para o fundo. Todos os
   textos das linhas da tabela na mesma cor do título da música.
3. Ordem das informações do disco: capa (animada, se houver) | nome do álbum / nome do artista com
   foto circular (imagem uns 12px maior que a fonte do nome, alinhados ao centro) / quantidade de
   faixas e duração entre parênteses / ano de lançamento e qualidade máxima do álbum.
   Ações: "Reproduzir" pill grande branca, "Aleatório" pill grande semitransparente,
   space-between, "<3 Adicionado/Adicionar | Créditos | Compartilhar | Mais".
   "Filtrar faixas" some dessa tela.
   Tabela: `# TÍTULO ARTISTA DUR.` e uma coluna sem título com `+` e coração.
   Hover na faixa: ícone de play sobre o número e `…` (menu de contexto).
   Menu de contexto: cabeçalho com capa/nome da música/artista; Tocar em seguida; Adicionar à
   playlist > (submenu: Criar nova playlist; Mostrar todas as playlists; RECENTE com 10 playlists
   do usuário); Remover da coleção; Salvar para mais tarde; Ir para o rádio da música; Créditos;
   Ir para o artista; Compartilhar > (Compartilhe com quem quiser; "Músicas compartilhadas do TIDAL
   podem ser abertas em outros serviços"; Copiar; Código embed).
   Abaixo da tabela: data de lançamento completa, quantidade de faixas, "(P) copyright";
   seções "Mais álbuns do artista", "Álbuns relacionados", "Artistas semelhantes".
   Ao rolar a página, o topo fixo mostra a capa do álbum.
4. A música demora mais para começar do que no Talune: comparar o código do Talune com o nosso.
   Também escrever um documento sugerindo o que o Talune não tem (o autor vai listar itens depois).
5. Tela de créditos não funciona: um card por faixa com os créditos (como no TidalFast; o Talune
   também resolve). Aba "Info" com bio/resenha do álbum e créditos gerais do disco.
6. Página do artista: os mesmos botões do álbum, sem rótulo. 5 faixas mais populares com capa; "Ver
   todos" abre listagem com 300 músicas, com Reproduzir e Aleatório. Álbuns em carrosséis com a
   quantidade que couber na largura (como o Talune faz), cabeçalho "Álbuns ---space-between---
   (<)(>) Ver tudo"; "Ver tudo" abre a página com a listagem. O mesmo para coletâneas, singles e
   EPs, aparece em, playlists, vídeos, os fãs também curtem.
7. Aba Música: os mesmos 5 discos na primeira tela, mais um item "Minhas músicas" (como se fosse um
   disco) que leva a Coleção > Faixas. Seções: Álbuns sugeridos para você e Álbuns que você vai
   curtir (estão sem tradução); Tocadas recentemente em grade, não carrossel; Rádio personalizada;
   Mixes personalizados; "Porque você ouviu <disco>" com o carrossel de sempre e a capa do que foi
   ouvido no cabeçalho; "<década e mais>"; "Porque você gostou" (igual a "porque você ouviu");
   Novas e recomendadas (igual às tocadas recentemente); Playlists de usuários que você vai curtir;
   "… and more"; Artistas favoritos; Explorar essenciais; Seus favoritos que ficaram para trás; Suas
   playlists favoritas; Playlists populares no TIDAL; Seu histórico de plays. Além do layout, essas
   seções estão sem tradução.
8. Remover "Seus artistas mais ouvidos" abaixo de "Your listen history".
9. Imagens com outra proporção nos destaques (featured): ver como o egui faz.
10. Vídeos não funcionam.
11. Músicas curtidas não ficam na sidebar.
12. Ordem da sidebar e menu de contexto de Coleção conforme `..._115812.png` (Música, Feed,
    Explorar, Coleção; submenu: Mixes & Radio, Playlists, Álbuns, Músicas, Vídeos, Perfis, Salvar
    para mais tarde).
13. A barra de reprodução mostra o conteúdo atrás dela, que ainda é clicável, e sem blur.
14. Blur não funciona.
15. Fonte (saída) de áudio não dá para trocar pela barra de reprodução.
16. Modo compacto e picture-in-picture são a mesma coisa (devem ser um só).
17. O volume é horizontal; deve ser um popup vertical.
18. A página da playlist deve ser idêntica à do TidalFast.

## Decisões já tomadas

- Fazer tudo: cabeçalho completo do álbum (com Créditos), os itens originais, e também playlists e
  mixes com o fundo de capa como no TidalFast.
- Executores: Muse Spark, esforço máximo. Seguir o fluxo superpowers (plano e execução).
- Todo texto novo de interface precisa estar traduzido (pt-BR).

## Abordagens consideradas

- **Uma tarefa por vez, em ondas (escolhida).** Muitos arquivos são compartilhados
  (`messages.rs`, `pt-BR.po`, `settings.rs`); executar em série evita conflitos.
- Várias worktrees em paralelo: mais rápido, mas com merges arriscados nesses arquivos.

## Decisões do controlador (revisáveis pelo autor)

- R1. Barra do player opaca e sem clique através. O GPUI não tem blur de conteúdo atrás de um
  elemento, e a barra padrão do TidalFast também é opaca. Blur só em imagens de capa (CPU).
- R2. Sidebar conforme a captura do autor: Música, Feed, Explorar, Coleção; Coleção com 7 itens.
  Upload vira opção "Ocultar a aba Uploads", ligada por padrão. Curtidas ficam no topo da lista.
- R3. "Adicionar à playlist" mostra 10 recentes (pedido do autor), não 4 como no TidalFast.
- R4. Ações do álbum: as quatro do pedido; o Download fica dentro de "Mais".
- R5. Sem a seção Plugins (TidaLuna está fora do escopo do projeto). Linhas só de macOS ou
  Windows aparecem só nesses sistemas.
- R6. Nenhum controle sem efeito: cada opção clonada faz o que diz, ou fica de fora e é
  listada no relatório final.
- R7. Os padrões e valores já gravados do autor não mudam.
- R8. Vídeo volta ao escopo (o adiamento anterior fica sem efeito): HLS/TS + H.264 via
  `openh264` (libloading) com a biblioteca do nixpkgs, sem baixar binário em tempo de execução.
- R9. Página do artista sem abas Tudo/Música/Sobre (não pedidas; o TidalFast não tem).
- R10. BTS progressivo só depois de medir a latência.
- R11. Implementação e revisão por Muse Spark 1.3 `xhigh` (pedido do autor, substitui rulings
  anteriores de modelo no ledger).
- R12. Sem merge em `main` sem o OK do autor.
