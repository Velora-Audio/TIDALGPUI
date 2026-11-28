# F5: roteiro de teste no macOS e no Windows

A F5 (Sistema) foi escrita e vista só no Linux (KDE/Wayland). **Nada deste
roteiro foi rodado no macOS nem no Windows**, e a F5 não foi compilada para
eles: os "esperado" abaixo saem da leitura do código. O que diverge é
resultado, não erro do roteiro.

**Regra de ouro:** nunca prints do conteúdo do cofre, do `settings.json` com
client ids preenchidos, nem do log com um link de login (`tidaluna://…?code=…`).

## O que existe em cada sistema

| Item | macOS | Windows |
|---|---|---|
| Instância única | no código (socket Unix) | **NÃO IMPLEMENTADA** |
| `tidal://` pela linha de comando | no código | no código, sem repasse à primeira |
| `tidal://` registrado no sistema | **NÃO IMPLEMENTADO** | **NÃO IMPLEMENTADO** |
| Barra de menus / bandeja | **NÃO IMPLEMENTADA** | **NÃO IMPLEMENTADA** |
| Teclas de mídia (Now Playing / SMTC) | **NÃO IMPLEMENTADAS** | **NÃO IMPLEMENTADAS** |
| Thumbbar | não se aplica | **NÃO IMPLEMENTADA** |
| Áudio compartilhado | **NÃO IMPLEMENTADO** | **NÃO IMPLEMENTADO** |
| Exclusivo (CoreAudio hog / WASAPI) | **NÃO IMPLEMENTADO** | **NÃO IMPLEMENTADO** |
| Autostart | **NÃO IMPLEMENTADO** | **NÃO IMPLEMENTADO** |
| Inibidor de sono, salvar ao suspender | **NÃO IMPLEMENTADO** | **NÃO IMPLEMENTADO** |
| Salvar ao encerrar por SIGTERM | no código | não se aplica |
| Modo compacto | no código | no código |

Sem backend de áudio, nenhum teste daqui ouve som: tocar uma faixa não sai do
`Loading`. As F2/F5 deixaram isso pendente (ver `f2-notas.md`).

Referências dos roteiros: `docs/recon/f5-recon-platform.md` (citado abaixo
como "recon §").

## Preparar

- Igual à F1: Rust 1.98.0 (Xcode CLT no macOS; VS 2022 Build Tools + MSVC no
  Windows) e login feito pelo roteiro da F1.
- `cargo build -p tidalgpui` na raiz. Se não compilar, mande a saída: é o
  primeiro resultado do roteiro.
- Rode o binário direto (`target/debug/tidalgpui`, no Windows
  `target\debug\tidalgpui.exe`) com `RUST_LOG=info` num terminal.

## macOS

### Instância única e links

1. Abra o app. Num segundo terminal, rode o binário de novo. Esperado: o
   segundo processo sai na hora, a janela do primeiro vem para a frente e não
   aparece uma segunda.
2. Com o app aberto: `target/debug/tidalgpui tidal://album/77646168`.
   Esperado: a página do álbum abre na primeira janela.
3. Com o app fechado, o mesmo comando: abre já na página do álbum.
4. Com o app aberto e logado: `target/debug/tidalgpui --play 77646168,77646169`.
   Esperado: a primeira instância assume a lista (sem som, ver acima); confira
   a fila.
5. Estado pelo canal:
   `printf 'tidalgpui:nowplaying\n' | nc -U "$TMPDIR/tidalgpui/instance.sock"`.
   Esperado: `tidalgpui:now …`.
6. `ls -ld "$TMPDIR/tidalgpui"` e `ls -l "$TMPDIR/tidalgpui"`: diretório
   `0700`, socket e lock `0600`.
7. Mate o app com `kill -9`, abra de novo: sobe normalmente (o socket velho é
   substituído).
8. Clicar num link `tidal://` no navegador **não** abre o app (não há
   registro). Confirme.

### Fechar, sair e salvar

9. Botão vermelho da janela. Pelo código não há barra de menus nem
   minimizar-para-a-bandeja, e o GPUI no macOS não sai sozinho ao fechar a
   última janela: anote se o processo continua vivo, se o ícone fica no Dock e
   se clicar nele ou rodar o binário de novo traz uma janela de volta.
10. Cmd+Q: anote se sai (o app não registra atalho nem menu "Quit").
11. Com uma fila montada, `kill -TERM <pid>`. Esperado: o processo sai sozinho
    e o arquivo em
    `~/Library/Application Support/com.tidalgpui.TidalGPUI/queue/` tem a data
    de agora; ao reabrir, a fila volta.
12. Repita saindo pelo Dock (Quit), por logout e por desligamento. Anote em
    quais a data do arquivo mudou.
13. Suspenda e retome o Mac com o app aberto: sem travar nem perder a fila.

### Modo compacto

14. Botão "Compact mode" da player bar, e Ctrl+Shift+M (é Ctrl, não Cmd). A
    janela principal é trocada por uma de 320×320; fica uma janela só.
15. **Semáforos:** a compacta usa a mesma posição deles que a principal
    (16, 20) e o botão Expand fica em (12, 12). Anote se se sobrepõem (print).
16. Arrastar pelo fundo move a janela; os botões continuam clicáveis.
17. Redimensione (mínimo 200×200; até 280 de largura o título encolhe), saia e
    entre de novo: o tamanho volta.
18. Botão X da compacta: esperado sair do app. Reabra: abre compacto. Expand
    devolve a principal no tamanho de antes.

## Windows

19. Abra o app e rode o `.exe` de novo. Esperado **hoje**: abre uma segunda
    janela independente (aviso "instância única só está implementada no Unix"
    no log).
20. `tidalgpui.exe tidal://album/77646168` com o app fechado: abre na página do
    álbum.
21. X da barra de título: o app sai. Reabra: a fila e o tamanho compacto
    voltaram?
22. Encerre pelo Gerenciador de Tarefas, faça logoff e desligue com o app
    aberto: anote em quais o arquivo em
    `%LOCALAPPDATA%\tidalgpui\TidalGPUI\data\queue\` foi atualizado
    (`WM_QUERYENDSESSION` não é tratado pelo app).
23. Modo compacto: repita os passos 14 e 16 a 18; confira o redimensionamento
    pelas bordas sem a barra de título e que fica uma entrada só na barra de
    tarefas.
24. Seletor de saída: só "System default (shared)".

## A construir, e como verificar depois

Nenhum item desta seção existe. Cada um diz o que construir e o que conferir
quando existir.

### Áudio compartilhado (pré-requisito dos demais)

- Backend CoreAudio e backend WASAPI em `audio-out`, no contrato `Output`:
  `pause` drena e solta o dispositivo e congela o relógio; `resume` reabre com
  os mesmos parâmetros sem zerar `played_frames`.
- Verificar: tocar, pausar, buscar, trocar de faixa e trocar o dispositivo
  padrão tocando.

### Teclas de mídia: Now Playing (macOS) — NÃO IMPLEMENTADO (recon §3)

- Publicar estado, faixa, posição, volume, shuffle e repeat a cada mudança;
  receber play, pause, próxima, anterior e busca; capa a partir de um **arquivo
  local** (uma imagem remota que falha derruba o processo, na referência);
  anunciar a faixa da última sessão ao abrir.
- Verificar: teclas F7–F9, Central de Controle e fones Bluetooth comandam o
  app em segundo plano; título, artista, capa e posição batem; arrastar a barra
  de lá busca; um comando de faixa já trocada é ignorado.

### Teclas de mídia: SMTC (Windows) — NÃO IMPLEMENTADO (recon §3 e §1.7)

- Mesmo estado e comandos pelo SystemMediaTransportControls, numa janela oculta
  própria (sobrevive à janela visível); capa por arquivo local; filtrar a busca
  pela faixa corrente.
- Verificar: teclas de mídia e o overlay de volume com o app minimizado;
  metadados e capa; botões desabilitados sem faixa.

### Thumbbar (Windows) — NÃO IMPLEMENTADA (recon §1.7)

- `ITaskbarList3`: três botões de ids fixos 2, 3 e 4 (anterior, play, próxima),
  adicionados uma única vez após `TaskbarButtonCreated` e depois só
  atualizados; o do meio mostra o que o clique fará; ícones no tamanho pedido
  pelo sistema e na cor do tema **do sistema**; COM por thread. Dirigida pelo
  mesmo estado do SMTC.
- Verificar: passar o mouse no ícone da barra de tarefas; claro, escuro e alto
  contraste; desabilitados sem faixa; reiniciar o Explorer (os botões voltam);
  objetos GDI estáveis no Gerenciador de Tarefas após muitas trocas.

### Exclusivo WASAPI (Windows) — NÃO IMPLEMENTADO (recon §1.11 e §2.1)

- Exclusivo por evento; provar formatos com `IsFormatSupported` (extensible
  primeiro); nunca menos bits que a música; realinhar o buffer em
  `BUFFER_SIZE_NOT_ALIGNED`; MMCSS "Pro Audio"; volume do endpoint restaurado ao
  soltar; abertura com teto de 5 s; recusas tipadas com queda para o
  compartilhado e o motivo no status.
- Verificar: o DAC mostra a taxa da faixa (44,1, 96, 192 kHz) e outro programa
  fica mudo enquanto toca; pausar devolve o dispositivo; desmarcar "Permitir que
  aplicativos assumam controle exclusivo" mostra o motivo e toca compartilhado,
  nunca mudo; remover o DAC tocando não trava; "Bit-perfect" só com prova.

### Exclusivo CoreAudio hog (macOS) — NÃO IMPLEMENTADO (recon §2.1)

- Tomar o hog mode e só considerar tomado se o pid dono é o nosso; negociar o
  formato físico; soltar o hog em toda falha, na pausa, no stop e na saída;
  ouvir a remoção do dispositivo. O próprio Talune marca o hog no macOS 13+ como
  pouco exercitado.
- Verificar: o Audio MIDI Setup acompanha a taxa da faixa; outro app não toca
  no mesmo dispositivo; pausar, sair e matar o processo devolvem o dispositivo;
  com outro app já em hog, queda para o compartilhado com o motivo.

### Barra de menus, bandeja e Dock — NÃO IMPLEMENTADOS (recon §1.8 e §1.9)

- Ícone com Show/Hide, Play/Pause, Next, Previous, separador e Quit; fechar só
  esconde se o ícone está de fato à vista, senão sai. No macOS, ícone template,
  menu completo e menu do Dock.
- Verificar: cada item; fechar pelo botão da janela, pelo X do app e pelo
  mini-player; Quit salva a fila; reiniciar o Explorer no Windows.

### Instância única no Windows e registro de links — NÃO IMPLEMENTADOS (recon §1.1 e §1.2)

- Windows: porta de loopback com arquivo de token no lugar do socket Unix.
- macOS: `CFBundleURLTypes` (`tidal`, `tidaluna`) e o evento de URL, registrado
  antes do laço de eventos (conferir se o `on_open_urls` do GPUI basta).
- Windows: `HKCU\Software\Classes\tidal` com `URL Protocol`; desinstalar só
  apaga o que é nosso.
- Verificar: passos 1 a 8 nos dois sistemas e um clique no link no navegador,
  com o app aberto e fechado.

### Autostart — NÃO IMPLEMENTADO (recon §1.4)

- Windows: valor em `HKCU\…\CurrentVersion\Run` com o caminho entre aspas e
  `--minimized`, reescrito a cada início.
- macOS: a referência não cobre; o mecanismo (item de login) está por decidir.
- Verificar: ligar, reiniciar a sessão (abre minimizado), mover o executável,
  abrir uma vez e reiniciar; desligar apaga a entrada.

### Notch e Touch Bar (macOS) — NÃO IMPLEMENTADOS (recon §1.9)

- Painel do notch com as regras e medidas da referência; conferir se fechar
  janelas num Mac com Touch Bar derruba o app antes de portar a guarda.

## Registrar para cada sistema

- Compilou (sim/não + saída).
- Instância única, links e `--play` (passo a passo).
- O que fechar, Cmd+Q, logout, desligamento e SIGTERM fizeram e se a fila foi
  salva.
- Modo compacto, com prints (semáforos, redimensionamento, barra de tarefas).

Mande os resultados; o que divergir vira issue com o print anexado.
