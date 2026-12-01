# Triagem da revisão final — Auditoria v1 → onda de correção F1–F5

Entradas: `final-review/r1-findings.md` … `r6-paridade-texto.md` (HEAD b6691ec). A integração seguiu até o HEAD atual de `feat/auditoria-v1`, já com a limpeza A1–A4 e `ABOUT_CREDIT` mesclados, e os lotes descrevem cada achado pelo símbolo. Os achados citados por uma revisão só foram conferidos no código nesta triagem.

## Contagem por lote e severidade

| Lote | Critical | Important | Minor | Total |
|---|---:|---:|---:|---:|
| F1 motor/rede/testes | 3 | 8 | 5 | 16 |
| F2 capa animada | 1 | 3 | 0 | 4 |
| F3 cromo | 0 | 8 | 6 | 14 |
| F4 páginas | 0 | 14 | 6 | 20 |
| F5 configurações e texto | 0 | 3 | 11 | 14 |
| **Total** | **4** | **36** | **28** | **68** |

Backlog versionado: `docs/reviews/auditoria-v1-backlog.md`, com **131** itens.

### Deduplicações principais

| Defeito | Revisões | Ficou em |
|---|---|---|
| Cache BTS em `CachingFetch::get_range`/`junta_janela` | r1, r2, r5 | F1.1 |
| `RangeReader::busca_para` com pedidos minúsculos | r1, r2, r5 | F1.5 |
| `CachingFetch` com o arquivo inteiro em RAM, mais o lock durante o `store` | r1, r2 | F1.7 |
| DASH lido inteiro (`read_to_end`) | r1, r5 | F1.8 |
| 429 sem teto e sem `Retry-After` no motor | r1, r5 | F1.4 |
| 200 que ignora o `Range` | r1, r5 | F1.10 |
| Seek HLS, mais o `video_slot`/`video_now` | r1, r5 | F1.9 |
| `Retry-After` dos downloads | r2, r5 | F1.12 |
| Testes intermitentes | r2, r5, controlador | F1.11 |
| B5: demux MP4/AVCC | r1, r3, r5 | F2.1 |
| Cores R↔B (`RenderImage` é BGRA) | r4 | F2.4 (now playing e barra) e F4.7 (playlist e vídeo), cada lote nos seus arquivos |
| C4 `open_settings_tab` e o filtro dos Ajustes | r3, r4, r5, r6 | F3.1 |
| `about_scroll` | r3, r5 | F3.4 |
| Submenu da Coleção que não fecha | r3, r5 | F3.5 |
| C7 capa de playlist, mix e artista | r3, r5, r6 | F3.6 |
| Abas da Home presas no esqueleto | r2, r4, r5 | F4.1 |
| Atalhos e seções finais em todas as abas | r4, r6 | F4.2 |
| Vídeos quadrados (Coleção e Salvar) | r4, r6 | F4.3 |
| Chip Offline (`keeps`, `kick_album_tracks`) | r2, r4 | F4.8 |
| E4 grid que não estica (`profile_columns`) | r4, r6 | F4.12 |
| Altura interna do `cover_backdrop` | r4, r5 | F4.15 |
| Falha e piscada do borrado da playlist | r4, r6 | F4.16 |
| D7 em UTC | r2, r4 | F4.17 |
| "Seleções dos Editores" | r4, r6 | F5.3 |
| `hide_uploads_tab` com default `true` | r4, r6 | F5.2 |
| Rótulo invertido de conexões limitadas | r6 (A e B) | F5.1 |

### Reclassificações (com motivo)

- **D2, fundo `Sharp` a 320 px** (r6 Important) → Minor F4.19: é qualidade visual de uma linha, sem defeito funcional.
- **429 na via de bytes / teto do `Expired` na carga** (r5 Minor) → fundidos no Important F1.4 (r1), que é o mesmo defeito.
- **200 que ignora o `Range`** (r5 Minor) → Important F1.10 (r1): regressão em relação à main, onde a faixa tocava.
- **Teste de latência e os outros intermitentes** (r5 Important e Minor, r2 Sugestão, controlador) → F1.11 com severidade Important: o aceite da spec é a suíte verde.
- **Itens Important da r6 de paridade pura** → backlog pela regra 4 (paridade visual ou melhoria não pedida). Passaram para lá:
  - grid da barra de reprodução;
  - medidas e rótulo da pílula de qualidade (queixa literal do autor, mas a spec C4 tratou só o modal: confirmar com o autor);
  - abas do Tocando agora;
  - tamanho da letra;
  - X do compacto;
  - PiP sem vídeo;
  - estrutura dos resultados da busca, filtro em grade, sugestões no dropdown, uploads na busca e clique na faixa recente;
  - retrato do artista como fundo;
  - subtítulo dos cards da discografia;
  - botão Baixar do álbum;
  - Músicas sem Tocar e Aleatório;
  - "Baixados" no submenu;
  - ajuste "Coleção na barra lateral".
- **Itens Important da r6 mantidos como Important** porque são defeitos funcionais ou requisitos explícitos da spec:
  - clique em vídeo não toca (F4.4);
  - quadro do vídeo transborda (F4.5);
  - grade compacta toca uma faixa só (F4.14);
  - criador da playlist abre o próprio perfil (F4.13);
  - D3 nos créditos (F4.11);
  - E4 (F4.12);
  - C7 no cabeçalho (F4.10);
  - C7 no menu da faixa (F3.7);
  - D10 (F3.8);
  - D1 (F4.2, F5.2, F5.3);
  - conexões limitadas (F5.1).
- **Minors que viraram correção** por serem bugs funcionais baratos ou texto de UI pedido:
  - `Retry-After` dos downloads, 416 no fim, `attempts` que nunca zera, `.so.2`, teste B3;
  - `drop_image`/blur velho/Color (F3.9), barra de rolagem, gatilho da barra fixa, arraste no Repetir tudo, realce do drop, teste tautológico do C1;
  - D9 (altura e falha do borrado), D7 UTC, C8 por estágio, separador de milhar;
  - todos os itens de texto do F5.

## Descartados (não procede)

- **r4 Minor E7, "nas Músicas, a contagem com o chip desligado só considera as janelas carregadas"**: o `view_changed` da `TrackTable` pede todas as janelas e a contagem converge (a r5 já tinha verificado). A metade dos Álbuns procede e foi para o backlog.
- **r6 Important E1, "falta Baixados no submenu" como regressão do E1**: não procede como regressão. Na main o submenu também não tinha Downloads e o comentário do código diz que é de propósito. Ficou no backlog como paridade, para confirmar com o autor.
- **r6 B1 `ABOUT_CREDIT` visível**: já resolvido. A onda A1–A4 (Task 33) removeu a constante, o `.child` e as entradas `.po` no HEAD atual.
- **Itens que a própria r5 marcou como resolvidos ou não procede**, confirmados e não reabertos:
  - B6 `OnceCell` com seguidores pendurados (`get_or_init` devolve a permissão quando o futuro do líder cai);
  - B4a guarda de passo / `rgb.len()`;
  - B5 gate e limpeza por URL;
  - C3 Minors 2–3 da Task 8;
  - D10 Task 9;
  - C9 filtro de log;
  - D7 `feed.last-month` obsoleto e datas futuras;
  - E3 Task 25;
  - E7/E5 Task 27 (`offline_empty` em Músicas);
  - B4b Task 29;
  - D2 conteúdo sem `relative`;
  - D4 ordem do pt-PT.
- **r2 "conferido sem achado"** (C9, catálogo i18n completo, "Informação" em pt-BR e pt-PT, fase 1 paralela, dedupe `ResolveInflight`, E3 `video_view`): conferido, sem item.

## Deixados para a onda A1–A4 (já mesclada; não entram nos lotes)

- Menções a TidalFast em comentários e nomes de teste (r5):
  - `shell/pages/album.rs`;
  - bloco `decode_error` de `engine/src/source.rs`;
  - `settings/tests.rs`;
  - `track_table.rs`.
- Referências `(Tnn)`, `FIX-DASH`, `(F8)`, `r7 §n` e narração de processo em comentários:
  - `shell/pages/artist.rs`;
  - `player.rs` (`(T41)`, `(T42)`, `(T43)`, `(T45)`).
- `ABOUT_CREDIT` (r6 B1): removido na Task 33.
- A3, letter-spacing e caixa alta visível. Inclui `role_label` dos créditos em caixa mista, que é `with_text_style` ignorando o `uppercase` de `CAPITAL_DEMI` (r5, r6 Minor créditos).
- A4, raio pill de botões e chips (r6 cita raio 2 × 3 na barra: só a parte de botões; superfícies ficaram no backlog).
- Cabeçalhos `# Semeado de ... do TidalFast` dos `.po` e o comentário do topo do `pt-BR.po` (r6 B1).

Se algum desses itens ainda aparecer no HEAD depois da onda, ele volta como achado da onda A, não dos lotes F.

## Observações para o controlador

- **Arquivos compartilhados entre lotes, com limites explícitos nos `.md`:**
  - `shell/pages/video.rs`: F1 edita só `drain_frames`/`tick_frames`; F4 edita o resto.
  - `shell/pages/settings/mod.rs`: F3 edita só `open_settings_tab`; F5 edita o resto.
  - `downloads.rs`: F4 só acrescenta `offline_ready` logo após `keeps`; F1 edita o resto.
  - `crates/tidal/src/dto/feed.rs`: F4 edita só `date`.
  - `pages/mix.rs` e `pages/activity.rs`: F3 edita só os literais `Subject::Mix {` e `Subject::Artist {`.
  - `activity.rs`: F5 edita só `tab_label`.
- **Ordem de merge sugerida:** F1 → F2 → F4 → F3 → F5. O F5 por último porque toca `.po` que os outros podem acrescentar (só chaves novas).
- **Testes que dependem de texto antigo** ("Escolhas da equipe", "Salvar para depois" etc.) quebram no F5. O F5 deve ajustá-los, mesmo que estejam em arquivos de teste de outro lote: só a string esperada.
