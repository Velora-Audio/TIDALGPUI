# R1 — Configurações: chave "Allow explicit content" + inventário da página do TidalFast

Levantamento somente-leitura. Repositórios: alvo `/home/gusmunix/Developer/TidalGPUI/source`
(TidalGPUI), referência `/home/gusmunix/Developer/TidalGPUI/labs/TidalFast` (TidalFast).
Escopo: item 1 do pedido (`/tmp/opencode/tidal-recon/pedido.md`).

---

## A. Por que "Allow explicit content" não aparece no TidalGPUI

### A.1 Comprovado no código e na máquina

**1. A chave EXISTE no TidalGPUI, na aba Playback (2ª fileira da seção).**
`crates/app/src/shell/pages/settings.rs:605-621`: dentro de `playback()`, logo após o
modo offline, o `setting()` com `messages::ALLOW_EXPLICIT` ("Allow explicit content"),
`ALLOW_EXPLICIT_HELP`, e `Switch::new("settings-explicit")` ligado a
`ContentFilter { explicit, .. }` via `set_content()` (`settings.rs:300-310` →
`settings.set_content_filter(explicit, ai)` → `settings.rs:395-407` grava o arquivo).
O teste `crates/app/src/shell/pages/settings/tests.rs:181-194` prova render + persistência:
clica em `settings-tab-playback`, acha `settings-explicit`, alterna e confere
`Settings::load(&dirs).allow_explicit`. Tradução existe: `messages.rs:113-114` e
`crates/app/assets/i18n/pt-BR.po:41-47` ("Permitir conteúdo explícito" /
"Desativado, as músicas explícitas ficam esmaecidas e fora da reprodução e da fila.").

**2. A causa mais provável: a chave mora na aba Playback, e o app abre em General.**
`SettingsTab::default()` é `General` (`settings.rs:70-72`; `new()` em `:165` não muda).
`sections_of()` (`settings.rs:975-1005`) só monta a seção `playback` quando
`tab == SettingsTab::Playback`. Quem abre Ajustes e olha a primeira tela (Aparência,
Idioma, Avançado) nunca vê a chave. O próprio teste de abas documenta:
"Abre na aba General; as seções da Reprodução vêm pela aba" (`tests.rs:64`).
Na aba Playback a página ainda é longa (seções `playback` + `audio` + `video`,
`settings.rs:991-995`) dentro da rolagem da shell (`shell/mod.rs:1017-1042`,
`overflow_y_scroll` com `track_scroll(&handle)`), então mesmo na aba certa é preciso
rolar — a chave é a 2ª fileira da 1ª seção, mas em janela baixa ela pode estar abaixo
da dobra.

**3. Armadilha comprovada: a busca NÃO acha a chave.**
`render()` (`settings.rs:1193-1237`, filtro em `:1197-1214`) filtra por
**título da seção** (`title.text().to_lowercase().contains(&needle)`); o cabeçalho do
arquivo já admite: "a busca casa só o título da seção" (`settings.rs:11`).
Buscar "explicit"/"explícito" não casa "Playback"/"Reprodução" → `empty == true` →
"No settings match your search." (`SETTINGS_NO_MATCH`, `messages.rs:173`). No TidalFast
a busca casa fileira+título+descrição (`row_matches`, `settings.rs:20-26`;
`section_matches`, `:61-64`). Ou seja: o caminho "buscar explicit" falha por desenho,
não por falta da chave.

**4. Binário: o atalho roda o debug do repo; não há "pacote do sistema".**
`~/.local/share/applications/tidalgpui.desktop:7`:
`Exec="/home/gusmunix/Developer/TidalGPUI/source/target/debug/tidalgpui" %u`.
Comprovado em execução: processo 720539, `exe → …/source/target/debug/tidalgpui`,
cwd `/home/gusmunix/Developer/TidalGPUI/source` (via `/proc`). O binário (1,4 GB,
05:02) é **mais novo que o fonte** (`settings.rs` 03:06 do mesmo dia), então contém a
chave — rusticidade de "binário velho sem a chave" descartada.
"Pacote do sistema": **não existe** — `/usr/share/applications` nem existe nesta
máquina, `dpkg -l | grep -i tidal` vazio, nada em `/usr/bin|/usr/local/bin`, e o único
flatpak é o `com.mastermindzh.tidal-hifi` (o TIDAL Hi-Fi oficial, outro app). Há um
`target/release/tidalgpui` (54 MB, 26/11) parado, mas nada aponta para ele. Ambos leriam
o mesmo `settings.json`, de todo modo.

**5. `allow_explicit: false` — quem gravou.**
`~/.config/tidalgpui/settings.json:13` tem `"allow_explicit": false` (permissão 0600,
compatível com `Settings::save`, `settings.rs:364-372`).
- Padrão é **true**: `settings.rs:104-105` (`#[serde(default = "default_true")]`) e
  `:233`; arquivo antigo sem o campo também carrega `true`.
- `git log -S 'allow_explicit: false'` vazio: nenhum commit jamais teve o default
  desligado.
- Único escritor no código é `set_content_filter()` (`settings.rs:395-407`), chamado
  só pelo interruptor da tela (`pages/settings.rs:300-310`); `shell/mod.rs:885-887`
  só propaga para o player, não grava. Testes usam dirs temporários.
- **O TidalFast não pode ter gravado**: usa outro arquivo,
  `ProjectDirs::from("rocks","tidalfast","tidalfast")` (`labs/TidalFast/src/paths.rs:87`)
  contra `for_app("com","tidalgpui","TidalGPUI")` (`source/.../main.rs:113`); ambos os
  arquivos existem e são distintos (`~/.config/tidalfast/settings.json`, 2711 bytes,
  inclusive com o TidalFast rodando agora — PID 750217 — e lá `allow_explicit: true`).
Conclusão comprovada: o `false` foi gravado **pelo próprio TidalGPUI via interruptor
"settings-explicit"** (ou edição manual do JSON). Note o corolário: para estar `false`,
alguém em algum momento ABRIU a aba Playback e desligou a chave.

### A.2 Hipóteses (não comprovadas, precisam de runtime)

- H1: o autor abriu Ajustes, ficou na aba General (ou buscou "explicit" e viu "sem
  resultado") e concluiu que a opção não existe; o `false` no JSON veio de um teste
  anterior do próprio autor na aba Playback. Verificação: abrir Ajustes → aba
  Playback (2ª aba) → rolar ao topo; ou buscar "reprodução" (título da seção) em vez
  de "explicit".
- H2 (fraca): confusão com o TidalFast rodando lado a lado (PID 750217) — páginas
  parecidas, abas iguais; a chave no TidalFast fica na seção "Playback on this
  computer", no fim da lista (fileiras 10–11 de 12), também exigindo rolagem.

### A.3 Efeito real do `false` (comprovado)

Com `allow_explicit: false`, `ContentFilter::from_settings` (`blocks.rs:329-336`)
barra E: `refusal_of` devolve `messages::EXPLICIT_OFF` (`blocks.rs:355-363`), faixas E
ficam cinzas nas listas e fora de play/fila/shuffle (`settings.rs:101-104`,
`player.rs:3222-3229`, `downloads.rs:620`, `:1560`). É exatamente o "não toca conteúdo
explícito" do item 1. Ligar o interruptor resolve as duas metades do item.

---

## B. Inventário completo da página de Configurações do TidalFast

Fonte: `labs/TidalFast/src/ui/settings.rs` (2479 linhas). Textos PT-BR de
`labs/TidalFast/assets/i18n/pt-BR.po` (entradas `src/ui/settings.rs`; "—" = sem
tradução, cai para o EN).

### B.1 Abas e barra

5 abas, ordem fixa (`settings.rs:220-228`, `285-291`): **General / Playback /
Downloads / Account / About** ("Geral / Reprodução / Downloads / Conta / Sobre").
Tab bar custom (`tabs_row`, `:270-369`): fileiras de 35 pt, rótulo 14 pt semibold,
`item_spacing.x = 24`, hairline 1 pt `palette.hairline()` sob as abas, sublinhado 2 pt
da aba aberta com animação 0,1 s; busca à direita com largura `min(240)`. Ao filtrar,
nenhuma aba fica selecionada (`:292`); clicar numa aba **limpa o filtro** (`:337-340`).
`open_on(tab)` (`:234-236`) permite abrir direto numa aba (ex.: pill de qualidade abre
Playback). Env `TIDALFAST_SETTINGS_TAB` (builds demo) escolhe a aba inicial (`:240-250`);
normal abre em General.

### B.2 Moldura

Coluna 816 centralizada (`COLUMN_WIDTH`, `:215`, `:252-266`). Título "Settings" /
"Configurações", headline 28 (`:371-383`); espaçamentos: 19 acima do título, 11 até as
abas, 44 até o primeiro heading (comentário `:373-375` cita 64/52/84 contando offset da
página). Seção (`section`, `:179-194`): heading 16/24 w600 com indent 16 da borda do
cartão, 17 de respiro, cartão borda 1 pt `#18181b` cantos 16, margem interna (16, 16)
(`SETTING_CARD_MARGIN_X = 16`, `SETTING_ROW_PADDING = 16`, `widgets.rs:6524-6526`),
**48 antes do próximo heading**. Fileira (`widgets.rs:6367-6431`): título 14/20 w600 +
descrição 12/18 w500 (`#afafb6` no dark), hairline entre fileiras (primeira sem),
controle à direita em faixa reservada de **260** (`SETTING_CONTROL_WIDTH`,
`widgets.rs:6360`); texto mínimo 140 antes de o controle cair para a linha de baixo
(`:6364`). Switch 42×26, knob r9 (`widgets.rs:6321-6356`). Sem resultado: empty state
com a query (`"No settings for “{query}”"` / `"Nenhuma configuração para “{query}”"`)
+ `"Try fewer words…"` / `"Tente menos palavras…"` (`:2006-2015`).

### B.3 Seções e fileiras (ordem de render; `page`, `:371-2022`)

Mapeamento aba→seção (`:385-389` + guards): General = Appearance, Window and tray,
Plugins, Advanced(colapsado), Proxy; Playback = Audio quality, Video quality,
Playback on this computer, Blocked, Equalizer; Downloads = Downloads, Storage;
Account = Account; About = About, Updates. Com filtro, seções de todas as abas que
casarem aparecem juntas.

| # | Seção (EN / PT) | Fileira (EN / PT) | Controle (medida) |
|---|---|---|---|
| 1 | Account / Conta (`:402-444`, só `account_tab`) | avatar 56 redondo + nome 16 w600 + plano 13 (`HIFI→"TIDAL HiFi"`, `FREE→"TIDAL Free, playback needs a subscription"`/`"TIDAL Free, a reprodução exige uma assinatura"`) + **Sign out** / **Sair da conta** | pill button à direita; avatar `pick_image(…, 56)` |
| 2 | Audio quality / Qualidade do áudio (`:446-546`) | 4 escolhas radio custom 42 pt (`quality_choice`, `:2245-2296`): **Low**/Baixa — "AAC 96 kbps, the least data"/"…o menor consumo de dados"; **High**/Alta — "AAC 320 kbps"; **Lossless**/Sem perdas — "16-bit, 44.1 kHz"/"16 bits, 44,1 kHz"; **Max**/Máx. — "Up to 24-bit, 192 kHz"/"Até 24 bits, 192 kHz"; nota "Max plays hi-res FLAC…" — | radio círculo + nome 14 w600 + detalhe 12; hover 12 r |
| | | **Adaptive streaming** / Streaming adaptável — "Automatically adjust…" — | switch |
| | | **Bit-perfect (exclusive mode)** / Bit-perfect (modo exclusivo) — texto de 3 frases (mutex com EQ/normalização/crossfade) — | switch; + `audio_output::details` inline |
| 3 | Video quality / Qualidade de vídeo (`:548-576`) | **Auto**/Automático — "The best that fits the window"/"A melhor que cabe na janela"; demais `VideoQuality::ALL` (só rótulo) | mesmos radios 42 pt |
| 4 | Playback on this computer / Reprodução neste computador (`:600-817`) | **Status: {status}** — Ready/Pronto, Connecting/Conectando, Unavailable/Indisponível, Not signed in/Não conectado + detalhe; ação **Reconnect**/Reconectar ou **Try again**/Tentar novamente | pill/soft à direita |
| | | **Normalize volume** / Normalizar volume — "Set the same volume level…"/"Defina o mesmo nível…" | switch (marca `playback_dirty`, exige Apply) |
| | | **Crossfade** / Crossfade — "Adjust the length…"/"Ajuste a duração…" | slider 0..max passo 0,5 + caixa valor pill r14 (`Off`/Desativado ou `x.x s`); largura reservada **300**; desabilitado com bit-perfect |
| | | **Output device** / Dispositivo de saída — "The speakers…"/"Os alto-falantes…" | combo **240** (System default/Padrão do sistema + lista lida em thread, skeleton enquanto carrega) |
| | | **Report plays to TIDAL** / Informar reproduções ao TIDAL — "Tell TIDAL…"/"Informa ao TIDAL…" | switch (aplica na hora via `SetPlayReporting`) |
| | | **Autoplay** / Reprodução automática — "Keep playing…"/"Continue reproduzindo…" | switch (dirty) |
| | | **Gapless playback** / Reprodução sem intervalos — "Play tracks…"/"Reproduz as faixas…" | switch (dirty) |
| | | **Output buffer** / Buffer de saída — "More buffering…" — (só Windows) | botões 50/100/200 ms |
| | | **Allow explicit content** / Permitir conteúdo explícito — "When on, music labeled with the E badge…" — | switch (salva direto, sem restart) |
| | | **Allow AI content** / Permitir conteúdo de IA — "When on, music labeled with the AI badge…" — | switch direto |
| | | rodapé: **Apply and restart playback** + nota, ou "Playback settings applied."/"Configurações de reprodução aplicadas." | pill só quando `playback_dirty` |
| 5 | Blocked / Bloqueados (`:819-836`) | **Blocked** — "View and edit your blocked content."/"Veja e edite seu conteúdo bloqueado." | soft **View**/Exibir → `ShowBlocked` |
| 6 | Appearance / Aparência (`:838-1145`) | **Theme**/Tema — "Follow system…" — | combo **200** (System/Sistema + `ThemeChoice::ALL`) |
| | | **Player background**/Fundo do player — "Choose your preferred look…"/"Escolha a aparência…" | picker Color/Blur (Cor/Desfoque), `PICKER_WIDTH` |
| | | **Language**/Idioma — "System follows…"/— | combo (System/Sistema + nomes nativos, altura 1000 = "tantas quantas cabem antes de rolar") |
| | | **Colour from album art**/Cor da capa do álbum — "Use the current cover's…" (só macOS) | switch |
| | | **Interface zoom**/Zoom da interface — atalho Ctrl/Cmd+Plus… | botões +/−, rótulo `nn%`, passo 0,1 (0,5–2,5) |
| | | **Use Tidalfast's title bar**/Usar a barra de título do Tidalfast (+ nota desktop) — Linux/semper controles | switch |
| | | **Animated covers**/Capas animadas — "Play TIDAL's moving…" | switch (desligar para `video_cover`) |
| | | **Audio metadata**/Metadados de áudio — "Show additional fields (e.g. BPM)…" | switch |
| | | **Hide Uploads tab**/Ocultar a aba Uploads — "Hide the Uploads tab…" | switch |
| | | **Show collection in sidebar**/Mostrar a coleção na barra lateral — "Show all collection items…" — | switch |
| 7 | Window and tray / Janela e bandeja (`:1147-1244`) | **Keep music playing…**/Continuar tocando… (+ nota tray/Ctrl+Q) | switch |
| | | **MacBook notch widget**/Widget do notch… — "Show interactive…" — (só macOS) | switch |
| | | **Launch at login**/Iniciar ao entrar… — "Open Tidalfast…" | switch (se `autostart::supported()`) |
| | | **Start minimized**/Iniciar minimizado — "When Tidalfast opens…" — | switch (idem) |
| 8 | Plugins (TidaLuna) (`:1246-1283`) | **Enable TidaLuna plugins**/Ativar plugins… — "Run TidaLuna plugins…" — | switch + soft **Manage**/Gerenciar → página Plugins |
| 9 | Advanced / Avançado + Proxy (`:1285-1482`, colapsado `▸ Advanced`, abre com filtro) | **Middle-click autoscroll**/Rolagem automática… — "Middle-click a list…" (só Linux) | switch |
| | | **TIDAL client**/Cliente do TIDAL — "Optional: a TIDAL client…"/— | 3 campos 220 (Client ID, Client secret [senha], Browser sign-in client ID (Max)) |
| | | **Proxy**/Proxy — "Mode, host, port…"/"Modo, host, porta…" + "Off, System, HTTP…" — | 4 botões Off/System/HTTP/SOCKS5 + form manual + **Apply settings**/Aplicar configurações + notas ("Not using…"/"Sem proxy.", "Using the system proxy."/"Usando o proxy do sistema.") |
| 10 | Equalizer / Equalizador (`:1484-1531`) | switch + **conteúdo inline** (`equalizer::contents`; keywords Presets/Preamp/Bands/Parametric /Paramétrico/Headphone correction (AutoEQ)/Correção de fones) | switch `ToggleEq` + sliders inline |
| 11 | Downloads / Downloads (`:1533-1678`) | **Offline mode**/Modo offline — "Play only your downloads…"/— (primeira fileira) | switch |
| | | **Download quality**/Qualidade de download — "Downloads are kept…"/— | combo (Same as streaming/Igual ao streaming + 4) |
| | | **Download over metered connections**/Baixar em conexões limitadas — "Off: downloads wait…"/— | switch |
| | | **Downloads at once**/Downloads simultâneos — "How many tracks…"/"Quantas faixas…" | combo **80** (1–6) |
| | | **Remove all downloads**/Remover todos os downloads — uso offline | soft **Remove all**/Remover tudo + ícone Trash |
| 12 | Storage / Armazenamento (`:1680-1828`) | **Artwork cache**/Cache de capas — "Stored in {folder}"/"Armazenado em {folder}" | soft **Clear artwork**/Limpar capas + tamanho (thread, placeholder) |
| | | **Audio cache**/Cache de áudio — idem | switch + 4 GB/1 GB/512 MB + tamanho |
| | | **Play history**/Histórico de reprodução — "Tracks played here…"/"As faixas tocadas aqui…" | soft **Clear history**/Limpar histórico |
| | | **Downloaded**/Baixados — "Stored in {folder}" | soft (uso) → página Downloaded; + Apply/restart se `playback_dirty` |
| 13 | About / Sobre (`:1830-1911`) | logo 40 + "Tidalfast {ver}" + "Tidalfast is not affiliated…"/"O Tidalfast não é afiliado…" + créditos (Spotifast/MIT, OpenH264/Cisco — exigência de licença) | fileira de botões: **Check for updates**/Verificar atualizações (vira **Checking…**), **What's new**/Novidades, **Keyboard shortcuts**/Atalhos de teclado, **Source code**/Código-fonte, **Licenses**/Licenças |
| 14 | Updates / Atualizações (`:1913-2004`) | **Automatic update checks**/Verificar atualizações automaticamente — "Checks for a new version…"/— | switch |
| | | **Download updates automatically**/Baixar atualizações automaticamente — "Downloads in the background…"/"Baixa em segundo plano…" | switch |
| | | **Update channel**/Canal de atualização — "Stable gets tested…"/— | Stable/Estável, Beta, Dev |

Persistência: qualquer `changed` → `Action::SettingsChanged` (`:2019-2021`); proxy/
saída/zoom disparam ações próprias (`RestartEngine`, `ApplyProxy`, …).

### B.4 Tradução (pt-BR)

16 catálogos em `assets/i18n/` (en é o código-fonte; `de-DE es fr it ja nl pl pt-BR
pt-PT ru sv tr uk zh-Hans zh-Hant`). O pt-BR cobre as 167 entradas de settings com
~12 descrições ainda em EN (ex.: "Automatically adjust audio quality…", "Off, System,
HTTP or SOCKS5…", "Follow system uses your desktop's…", "Show all collection items…",
"Show interactive Now Playing…", "When Tidalfast opens at login…",
"Checks for a new version once a day…", "Max plays hi-res FLAC…", "Optional: a TIDAL
client…", "TIDAL client", título "Streaming quality" traduzido só via uso).
Nomes de seção/aba 100% traduzidos.

---

## C. TidalGPUI × TidalFast — o que falta ou difere para clonar

Estrutura TidalGPUI (`crates/app/src/shell/pages/settings.rs`): mesmas 5 abas/mesma
ordem (`:70-107`); coluna máx 816 centralizada (`:1216-1220`); título `PAGE_TITLE`
32/40 w700 (`theme/tokens.rs:288-294`); `TabBar` underline do kit + filtro 240 com
ícone e clear (`:1008-1056`); seção = título `HEADING_20` 19/26 w700 + cartão p16
(`space::SCALE[4]`) r16 (`radius::FLOATING_PANEL`) borda `divider_20` (`:1165-1191`);
fileira `setting()` = nome `HEADING_10` 14/22 w700 + ajuda `PARAGRAPH_20` 14/22,
rótulo mín 240, valor mín 72 (`:52-58`, `:1098-1143`); lista de saída larg 360
(`:59`); previews de tema 144×88 (`:61`).

| Área | TidalGPUI hoje | No TidalFast (clonar) |
|---|---|---|
| Busca | só título da seção (`:1202-1211`) | casar fileira (título+descrição) e seção; desselecionar aba ao filtrar; empty state com a query |
| Playback | offline, explicit, AI, quality 4 radios s/ detalhe, report, crossfade **−/+ 1 s**, autostart, blocked | + status **Reconnect**, **Normalize**, crossfade **slider 0,5 + caixa** (incompatível c/ bit-perfect), **Output device combo 240 c/ lista em thread**, **Autoplay**, **Gapless**, **Output buffer** (win), fluxo **Apply/restart** (dirty); qualidade com detalhes + nota hi-res + **Adaptive** + **Bit-perfect**; **mover autostart p/ Window**; textos de report/help divergem |
| Appearance | tema radios + preview, fundo radios, idioma radios | + **zoom +/−**, **animated covers**, **audio metadata**, **hide uploads**, **collection in sidebar**, **custom titlebar**, **accent from art** (macOS); theme/language em **combo 200**; player-background picker |
| Novas seções | — | **Window and tray** (keep playing, launch at login, start minimized, notch), **Plugins (TidaLuna)** + Manage, **Advanced colapsável** (middle-click, 3 client ids **editáveis**), **Proxy editor** completo, **Equalizer inline** (hoje só botão p/ rota), **Downloads** (quality/metered/at-once/remove-all), **Storage** novo (art/audio/history/downloaded c/ tamanhos em thread), **Updates** (auto-check, download auto, channel), **About** novo (logo, créditos Cisco/Spotifast, 5 botões), **Account** com avatar 56 + plano |
| Storage atual | 3 pastas texto + cache (lyrics/home/library) + free + Clear + Open Downloads | trocar pelo modelo art/audio/history/downloaded |
| Updates atual | source somente-leitura + check manual | auto-check + download auto + channel (+ manter source?) |
| Advanced atual | leitura (proxy texto, custom/built-in) | editável + colapsável |
| Vídeo | radios desabilitados, só leitura (`:894-912`) | selecionável (Auto + qualidades) |
| Conta | nome ou "signed out" + Log out | avatar + nome + plano + Sign out |
| Padrões que divergem | `allow_ai: true` (`settings.rs:109`), quality `Lossless`, buffer −/+ 10 ms (20–500) | `allow_ai: false`, quality `"LOSSLESS"`, buffer 50/100/200 (win) |
| i18n | só en + pt-BR (`i18n.rs:86`), cobertura total exigida por teste | 16 locales; ~12 descrições sem pt-BR (listadas em B.4) |
| Medidas a alinhar | heading 19/26 w700; fileira 14 w700 + ajuda 14; cartão borda `divider_20` | heading **16/24 w600 indent 16**; fileira **14/20 w600 + 12/18 w500**; cartão borda **1 pt `#18181b`**; reserva de controle **260**; switch **42×26**; seção gap **48** |

---

## D. Proposta de tarefas (clone da página)

Ordem sugerida (cada uma com teste). Arquivos-base: `crates/app/src/shell/pages/settings.rs`
(UI), `crates/app/src/settings.rs` (modelo), `crates/app/src/messages.rs` + 
`crates/app/assets/i18n/{en,pt-BR}.po` (textos), `crates/app/src/shell/pages/settings/tests.rs`.

- **T1 — Busca por fileira (pré-requisito, pequeno).** Em `render()` (`settings.rs:1193-1237`)
  filtrar por seção **ou** fileira (título+ajuda), como `row_matches`/`section_matches`
  do Fast (`settings.rs:20-64`); desselecionar aba com filtro; empty state com a query
  (nova chave `settings.search.none-query`). Teste: buscar "explicit" mostra a seção
  Playback; buscar "xyz" mostra o empty.
- **T2 — Fileiras Playback: normalize/autoplay/gapless/status.** Novos campos
  `normalisation: bool = false`, `autoplay: bool = true`, `gapless: bool = true` em
  `settings.rs` (+ `set_*` seguindo `set_report_plays`, `:453-459`); chaves
  `settings.playback.{normalize,autoplay,gapless}[.help]`; fileiras com `Switch`
  (`settings.rs:587-666`, padrão do Fast `:693-764` incl. `playback_dirty` + rodapé
  Apply/restart); status local (Ready/Connecting…) pode vir depois — prever
  `fn status_row()`. Testes: render na aba Playback + round-trip no JSON (como
  `tests.rs:223-265`).
- **T3 — Crossfade slider + buffer por SO.** Trocar −/+ por slider GPUI (checar se
  `gpui_kit` tem slider; se não, spike) passo 0,5 + caixa `Off/x.x s`; buffer: manter
  −/+ no Linux, presets 50/100/200 no Windows. Chaves de valor já existem
  (`CROSSFADE_VALUE`, `BUFFER_VALUE`).
- **T4 — Qualidade: adaptive + bit-perfect + detalhes.** Campos `adaptive_streaming`
  (default true), `bit_perfect` (existe, `:134-137` — só expor); detalhes por opção;
  nota hi-res; `audio_output::details` equivalente (saída exclusiva) — pode ser T4b.
- **T5 — Appearance completa.** `zoom: f32`, `animated_covers`, `audio_metadata`,
  `hide_uploads_tab`, `collection_in_sidebar`, `custom_titlebar` (+ `accent_from_art`
  macOS); combos 200 p/ tema/idioma ou manter radios (decisão: radios já cumprem o
  TIDAL; priorizar as chaves novas). Cada uma: campo + `set_*` + chave + fileira +
  teste de persistência.
- **T6 — Window and tray; mover autostart.** Nova seção General; **mover** o autostart
  de Playback p/ cá (`set_autostart` já existe, `:486-492`); `launch_at_login`/
  `start_minimized`/`keep_playing_in_background` (checar `autostart::supported()`).
- **T7 — Advanced editável + Proxy.** Transformar seção Advanced em colapsável;
  3 client ids editáveis (hoje leitura, `:917-972`); editor de proxy (modo/host/porta/
  user) + Apply (hoje `http_config`, `settings.rs:677-700`, sem senha). Maior tarefa;
  sugerir quebrar em T7a (client ids) / T7b (proxy).
- **T8 — Downloads + Storage + Updates + About + Account.** Downloads: `download_quality`
  (existe, `:163-165`), `download_metered`, `download_concurrency` (existe, `:168-169`
  — expor combos); mover `offline_mode` p/ Downloads (igual ao Fast; atualizar teste
  `tests.rs:87-95`); Storage no modelo Fast (medir em thread como `folder_bytes`,
  `:1078-1090`); Updates: `check_for_updates`, `download_updates_automatically`,
  `update_channel`; About: logo, créditos, 5 botões; Account: avatar + plano
  (dados de `AuthState`/assinatura já existem na sessão).
- **T9 — Equalizer inline (decisão).** Fast embute `equalizer::contents` na página;
  GPUI tem rota própria — clonar = embutir o mesmo conteúdo ou manter botão. Requer
  decisão do autor antes.

Testes-padrão (seguir `tests.rs:39-115`, janela 1200×3600 p/ seções sem rolagem):
render por aba (`settings-section-*`), clique persiste (`Settings::load`), tradução
(`i18n` recusa chave sem `en`+`pt-BR` — `messages.rs:5`, `i18n/tests.rs:83`).
