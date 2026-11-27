# Origem do código: Talune vs TidalFast vs novo

> **Procedência:** compilado a partir da transcrição da sessão orquestradora
> `ses_de6e9a132ffeXOkoje0yXYPY8P` ("Recriar TidalFast em GPUI-KIT com Rust"),
> minerada do banco SQLite do opencode (`~/.local/share/opencode/opencode.db`,
> tabelas `session_message`/`session_part`), em 2026-11-27. Conteúdo extraído
> das mensagens do orquestrador; tabela consolidada na versão publicada no
> fechamento da F2 (o registro por tarefa segue no `docs/superpowers/ledger.md`
> e nos relatórios SDD, hoje arquivados em `docs/sdd/`).

O projeto não é "full TidalFast" nem "port do Talune" — é uma mistura
deliberada: **a melhor base para cada parte**. O código do Talune (do próprio
autor) entra sem créditos; o do TidalFast é reescrito a partir dele, e cópia
substancial (dados/fixtures) exige o aviso MIT no `THIRD-PARTY.md`.

## Tabela consolidada por fase

### F0 — Fundação

| Parte | Talune | TidalFast | Novo |
|---|---|---|---|
| Workspace, crates, Nix, toolchain | — | pin da toolchain (Rust 1.98.0) | estrutura toda, flake, `check.sh` |
| Tema/tokens/janela | — | valores do `tidal-ui-spec` (spec, não código) | todo o código GPUI |
| Fonte + ícones | — | arquivos copiados (Hanken OFL, Lucide/Feather) | carregamento `rust-embed` |

### F1 — Conta e catálogo

| Parte | Talune | TidalFast | Novo |
|---|---|---|---|
| Diretórios + gravação atômica | — | ideia (fastframe-file) | implementação |
| Cofre de segredos | trait `SecretStore` (formato) | comportamento (thread dedicada, 30 s, conferência por releitura) | implementação com `keyring` |
| Tipos do domínio | — | URL de capa, formatos | código todo |
| Auth: grant, PKCE, refresh | **portado**: servidor de teste, `TokenResponse`, POST do token, leitura do `?code=` | **reescrito**: tabela de erros, manter campos no refresh, ids públicos embutidos | sem loopback/IPC |
| Device code | **portado**: polling, backoff, cancelamento | **reescrito**: esquema da URI, padrões, recuo de 5 s no 429 | — |
| Pipeline HTTP | base 429/401 do `v1.rs` | **reescrito**: cabeçalhos, país, semáforo 6, retries, 401 por subStatus, socks5h | arquitetura `Tokens`/`TidalApi` |
| Conta, catálogo, busca | — | **fixtures** (JSON capturado) + comportamento (pular vídeos, prioridade do nome) | código todo |
| settings.json | — | campos de client id | código todo |
| Sessão/restauração | **descartado** (sem `LoginManager`/IPC; a sessão vira entidade GPUI) | regras de restauração/logout e interface otimista | código todo |
| Tela de login + conta no topo | — | **estrutura** do `ui/login.rs` (estados, textos) | código GPUI todo |

### F2 — Tocar

| Parte | Talune | TidalFast | Novo |
|---|---|---|---|
| T1: traits de saída + fake | **portado** do `talune-player/output.rs` | — | — |
| T2: ALSA Linux | **portado** do output ALSA (EPIPE→prepare, pausa libera dispositivo) | — | — |
| T3: decode + anel | **portado**: pipeline symphonia+rusty_aac, corte gapless `elst`/`iTunSMPB`, `PcmRing` | fixtures de áudio | teto 256 MiB tipado |
| T4: playbackinfo + manifestos | — | **reescrito**: endpoints v1 + OpenAPI, regras de recusa DRM, downgrade visível, fixtures de manifesto | sem latch `manifests_protected` |
| T5: engine do player | **base**: thread de comandos, gapless por segmento, volume 150 ms, `SegmentReader` | **política**: preload a 15 s, segurar-rede (2 s→15 s) vs pular-permanente, UX | — |
| T6–T7: ponte no app, player bar | — | política de qualidade exibida | entidades e telas GPUI |

### F3 — Navegação e F4 — Reprodução completa

Não houve tabela consolidada publicada nessas fases: a origem de cada tarefa
fica nos vereditos do `docs/superpowers/ledger.md` e nos relatórios SDD
(`docs/sdd/2026-11-27-f3-navegacao/` quando arquivado;
`docs/sdd/2026-11-27-f4-reproducao-completa/` arquivado). Padrão mantido: o
TidalFast fornece comportamento de referência e fixtures; o Talune não entrou
na navegação; na F4, os seams `Fetch`/`Resolver` do engine têm a mesma forma
dos traits do `talune-player` (que originou o porto) — **TIDAL-free por
design**, prontos para a viagem de volta.

### Resumo em uma frase

O **Talune** é o esqueleto técnico do que roda por baixo: auth, servidor de
teste, engine de áudio, decode e saída. O **TidalFast** é o dicionário de
comportamento e aparência: regras da API, fixtures, política de erros, telas.
A **arquitetura em volta** (entidades GPUI, monorepo, runtime tokio, cofre via
`keyring`, zero IPC) é nova.

## Decisão de toolkit: gpui-kit vs GPUI-CE

Avaliado no início da F1 (2026-11-26), contra a pergunta "deveríamos usar o
GPUI-CE?":

- **gpui-kit** (Longbridge) é uma "distribuição sombra": republica os crates
  do GPUI do Zed como `gpui-pre` no próprio namespace, com a fachada
  `gpui-kit` sobre `gpui-base` + `gpui-component` + `gpui-fast`. Cadência de
  releases semanal (0.7.0 em 28/set → 0.11.0 em 23/nov), 808 mil downloads.
- **GPUI-CE** é o fork comunitário com governança própria (`gpui-ce` 0.3.0,
  out/2026, ~11 mil downloads/mês). O fork deles do `gpui-component` tem
  atividade bem menor que o upstream (20 stars, atualizado 27/out vs 23/nov).
- Trocar para GPUI-CE **não elimina** a dependência dos componentes:
  usaríamos o fork do mesmo `gpui-component` que o gpui-kit entrega — só que
  mais atrasado. Ganho de governança no core; a camada que **mais** usamos
  (componentes, 60+, 96 mil linhas) ficaria em manutenção mais fraca. E o
  timing era ruim: o Zed anunciara (3 dias antes) repositório próprio +
  release oficial do GPUI no crates.io "nas próximas semanas".

**Decisão:** ficar no `gpui-kit` (fixado `=0.11.0`) pela F1 e F2 e
**reavaliar no fechamento da F2**, quando se saberia (i) se o crate oficial
do Zed saiu e para qual core o `gpui-component` migraria, (ii) se o fork do
GPUI-CE passou a acompanhar o upstream. Se a aposta certa fosse GPUI-CE ou o
oficial, a migração "cabe numa tarde de trabalho" (a fachada isola o `gpui::`
direto — nenhuma linha usa `gpui::` fora dos re-exports). Registrado no
ledger SDD. O fechamento da F2 ocorreu sem troca registrada; o pin
`gpui-kit = "=0.11.0"` segue no workspace — reavaliação reaberta se o crate
oficial do Zed se estabelecer.

## Auditoria de licenças (resumo)

Varredura completa dos **909 pacotes** do `Cargo.lock` em 2026-11-27 (campo
`license`, `license-files` via API do crates.io, arquivos LICENSE do registro
local): **nenhuma GPL/AGPL/LGPL estrita**. ~880 pacotes permissivos (MIT,
Apache-2.0, Zlib, BSD, ISC, Unicode-3.0, 0BSD, Unlicense); 8 com copyleft
fraco **por arquivo** (MPL-2.0 — symphonia e afins), compatível com
distribuição fechada: a obrigação só existe se modificarmos o código do crate.
Os 3 "GPL" da varredura automática eram falsos positivos de licença dupla
(`r-efi`, `self_cell` — braço MIT/Apache é o usado). Avisos vigentes no
`THIRD-PARTY.md` (symphonia, rusty_aac, alsa, OFL, ISC, MIT do TidalFast).
Detalhe completo: `docs/reference/auditoria-licencas.md`.

## Ruling de backport (TidalGPUI → Talune)

Registrado no ledger em 2026-11-27 (`5cc338f`, ajustado em `976aa1b`): a
direção inversa é oficial — o TidalGPUI alimenta o Talune no futuro.

| Peça do TidalGPUI | Backport para o Talune |
|---|---|
| **Engine da F4** (crossfade, limiter, adaptativo) | Já é TIDAL-free por design — os seams `Fetch`/`Resolver` têm a mesma forma dos traits do `talune-player` (origem do porto); viagem de volta natural. É exatamente a lista de gaps deles (sem crossfade, nem adaptativo, nem limiter) |
| **Regras de fila + queue engine** | Puro e testado (24+ pinos); o Talune não tem nada disso |
| **Letras** (T12) | LRCLIB + cache + parse LRC — módulo autocontido, sem tipos GPUI na camada de dados, para migrar inteiro |
| **GPUI** | `docs/reference/egui-para-gpui.md`, tokens de tema e padrões do shell viram a referência da migração Svelte→GPUI do Talune |

**Contrato vigente:** (1) **código** — zero ônus nos briefs: nenhum
requisito extra de portabilidade nas tarefas; o autor colhe o código direto
quando quiser; (2) **docs/specs** — sempre salvos e em dia (obrigação
contínua: design, roteiros, ledger, recons arquivados em `docs/`); (3)
**decisões de portar** — futuras, do autor, com o mapa completo na mão. Sem
compromissos cruzados: cada projeto otimiza interfaces para si mesmo.

---

## Fontes do Talune (atualização 2026-11-27)

O Talune agora tem DUAS casas válidas — ambas em
`/home/gusmunix/Developer/Velora Audio/`:

1. **Monorepo mesclado (NOVO, preferir daqui em diante):**
   `labs/monorepo-candidate/talune/` — as partes que estavam espalhadas
   consolidadas em `audio/` (saída ALSA etc.), `client/`, `core/` e `src/`
   num só workspace (ADR 0006, fusão documentada no ledger da fusão).
   Referência de futuros ports: **esta árvore**.
2. **Repositórios separados (históricos, ainda válidos):**
   `talune-core/` (talune-api, talune-player, talune-playback, talune-library,
   talune-protocol…), `talune-audio/`, `talune-client/`, `talune-app/`,
   `talune-design/` — foram as bases dos ports da F0–F4 e continuam sendo a
   procedência citada nos levantamentos arquivados em `docs/recon/`.

Portado até aqui veio dos separados; a partir da F5 (áudio exclusivo WASAPI/
CoreAudio/ALSA hw:) o caminho canônico é o monorepo. Briefs e levantamentos
futuros apontam para lá; os históricos citam os caminhos antigos que
permanecem verdadeiros.
