# F7 / Task 4 — relatório: i18n pt-BR + en

Status: **feito, com ressalvas**.
Commit: **`75e4c96`** — atenção: o conteúdo desta tarefa entrou num commit de outra sessão,
com a mensagem `docs(ledger): escopo é clone inteiro da UI TidalFast`. Eu tinha feito
`git add` (o `nix build` só vê arquivos rastreados) e, enquanto verificava, o commit de
ledger levou o índice inteiro (73 arquivos: os 72 desta tarefa + 1 linha do ledger). Por
cima vieram `97d931c` e `8f9e06d` (só ledger). O commit `feat(app): i18n com pt-BR` não
existe. Não reescrevi o histórico (há outra sessão commitando em main); separar exige
rebase dos 3 commits, a decidir por quem coordena.

## O que mudou

- `crates/app/assets/i18n/`: 16 `.po` (os 15 nomes do TidalFast + `en.po`). `en` e `pt-BR`
  completos (479 chaves). **Os outros 14: todas as chaves, `msgstr` vazio, com nota no
  cabeçalho** (mostram o inglês). Sem `.pot`: `en.po` é o modelo.
- `i18n.rs`: leitor de `.po` embutido (sem dependência nova), idioma do processo, detecção
  pelo ambiente (ordem do gettext), plural de `en` (n≠1) e `pt-BR` (n>1).
- `messages.rs`: `Message::text/fill` e `Plural::fill` (`msgid_plural`).
- **Escopo maior que o brief:** foram para o catálogo todos os textos de interface do app,
  também os anteriores à F3.5 (login, player bar, busca, Home, bandeja…). Os arquivos
  misturam os dois, e a varredura vale por arquivo.
- `error_text.rs`: erros do `tidal` e do login saem pelo catálogo (era o "PT na UI EN"
  adiado desde a F3). Letras: a tela mostrava o código `lyrics-service-busy`; agora texto.
- Ajustes > Idioma: "System language", English, Português (Brasil). **Troca sem reiniciar**
  (redesenha as janelas, refaz placeholders de busca/filtro e o menu da bandeja), gravada
  em `Settings.language`. Idiomas sem tradução não são oferecidos.
- `THIRD-PARTY.md`: uma linha sobre as frases/lista de idiomas vindas do TidalFast.

## Para o ok do autor

- **Comportamento novo:** sem escolha gravada, o app segue o idioma do sistema (como o
  TidalFast). Máquina em pt_BR passa a abrir em português.
- **Toda a copy pt-BR** é nova (parte segue o TidalFast). "música" para track e song.
- **Inglês novo:** `error.*`, `session.*`, `lyrics.error.busy/service-unreachable`,
  `settings.language.*`, `player.nothing-to-play`, `output.unsupported-platform`.
- Singular corrigido: "1 track · …" e "1 follower" (antes "1 tracks"/"1 followers").
- As listas de copy das tasks 0/1/3 agora têm chave em `messages.rs`.

## TDD (vermelho antes)

Esqueleto inerte primeiro (parser vazio, idioma fixo em inglês, `.po` só com cabeçalho).

| Teste | Vermelho |
|---|---|
| `pt_br_catalog_covers_keys` | "só 68 textos com chave"; depois, por mutação (`msgstr` vazio em `login.log-in`) → "sem tradução" |
| `no_hardcoded_ui_strings_in_new_screens` | "605 textos escritos na tela"; por mutação (`"Go online"` de volta) → acusa `offline.rs:56` |
| `language_switch_applies_at_once_and_persists` | "falta o idioma" |
| `po_parser_reads_escapes_continuations_and_plurals` | 0 entradas ≠ 2 |
| `system_language_picks_the_first_offered_one` | English ≠ PortugueseBrazil |
| `locale_tags_round_trip` | None ≠ Some(English) |
| `plural_forms_follow_the_language_shown` | "{count} tracks" sem substituição |

Testes antigos ajustados: 4 asserts de `player/tests.rs` que esperavam o erro em português
na UI inglesa, e a constante do aviso do cofre em `session/tests.rs`.

## Verificação (conteúdo igual ao de `75e4c96`)

- `cargo test -p tidalgpui`: 403 ok, 3 ignorados. `clippy --all-targets -D warnings` → 0.
- `scripts/check.sh` → 0 (886 ok, 6 ignorados). `nix build .#default -L` → 0.
- Fumaça do binário do nix, HOME/XDG_*/XDG_RUNTIME_DIR temporários (slot próprio), D-Bus
  inexistente, sway headless 1280×800: **124** nas duas, sem pânico. `LANG=pt_BR` → login,
  sidebar, busca e barra em português; com `"language":"en"` gravado → inglês. Conferidas
  por captura de tela.

## Ressalvas

1. Telas logadas (inclusive Ajustes) não conferidas a olho em pt-BR; textos mais longos
   podem truncar (na barra, "Escolha uma música, um álbum ou…" já ganha reticências).
2. Continuam sem tradução textos que nascem fora de `crates/app`: razões do motor e do
   `audio-out` (podem aparecer em português em "couldn't be played") e o `userMessage` que o
   TIDAL manda. Os nomes de placa com "Placa de som" são trocados no app.
3. Texto já guardado (aviso de falha de página, toast aberto, aviso do player) fica no
   idioma anterior até recarregar.
4. Números não são localizados (ponto decimal em GB/dB/kHz, vírgula nos seguidores).
5. A troca ao vivo da bandeja e dos placeholders de filtro (Coleção e tabelas) não tem
   teste; o da busca tem.
6. Traduzir um dos 14 idiomas pede também a regra de plural em `Locale::plural_index` e a
   entrada em `OFFERED`/`from_system_tag`.
7. Fora da varredura, por não serem telas: motivo do inibidor de energia, saída do
   controle por linha de comando, MPRIS.
