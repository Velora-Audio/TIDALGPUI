# Task 1 — `desktop-platform`: instância única com protocolo de verbos

## Status

DONE.

- Commit: `5586e6d feat(platform): instância única com protocolo de verbos` (main; pai `8d905d9`).
- Worktree limpo depois do commit.

## Implementado

- `crates/desktop-platform/src/instance.rs` (novo, 939 linhas, sem GPUI/TIDAL):
  - `pub fn claim(app: &str, profile: &str) -> Option<Guard>` — primeiro claim ganha
    o lock; segundo entrega `show` ao listener da primeira instância e devolve `None`.
  - `pub fn send(app: &str, profile: &str, request: &str) -> io::Result<Reply>` —
    cliente de verbos (`show`, `next`, `nowplaying`, …), necessário para o handoff
    de `--play`/links da Task 2.
  - `pub enum ControlCommand` com a tabela pedida: Show, PlayPause, Play, Pause,
    Next, Previous, SeekBy(f64), VolumeBy(f64), SetVolume(f64), ToggleMute,
    ToggleShuffle, SetShuffle(bool), CycleRepeat, SetRepeat(String), SeekTo(f64),
    ToggleSaved, PlayUri(String), PlaySearch(String), OpenLink(String).
  - `pub enum Reply { Ok, NowPlaying(String) }`, `pub const NOTHING_PLAYING`.
  - `pub struct Guard { pub commands: Receiver<ControlCommand>, now, wake, _lock }`
    com `Guard::now_playing(&str)` e `Guard::set_waker(impl Fn() + Send + Sync)`.
  - Lock: arquivo `instance.lock` em diretório privado por usuário/perfil,
    `0700` no diretório e `0600` no lock; `std::fs::File::try_lock` (o SO solta
    no fim do processo, inclusive após crash). Linux: `$XDG_RUNTIME_DIR/tidalgpui`
    ou `tidalgpui-<profile>`; Flatpak: `$XDG_RUNTIME_DIR/app/$FLATPAK_ID`.
    macOS: `std::env::temp_dir()/…` documentado pelo limite de 104 bytes do
    socket. Windows: sem transporte por enquanto, roda sem guarda (roteiro).
  - Socket Unix `instance.sock` `0600`, socket velho de execução encerrada é
    removido, listener em thread própria com limites de 16 KiB / 1 s por pedido
    e 5 s de resposta; handover espera até 3 s pela primeira instância iniciar.
  - Protocolo `tidalgpui:<verbo>` → `ok` / `now <snapshot>`; verbo desconhecido
    ou argumento inválido fecha a conexão sem resposta.
  - Validação na fronteira: uri `tidal:` ≤128 bytes + `[A-Za-z0-9:_.%+-]`, id de
    recurso ≤64 `[A-Za-z0-9-]`; busca ≤200 caracteres sem controles, tipo
    `track|album|artist|playlist`; OpenLink ≤2048 bytes sem espaço/controle
    (regra do plugin-link da referência); números finitos, volume 0–100.
  - Thread do listener só enfileira + chama o waker; `nowplaying` lê o snapshot.
    Estado da aplicação nunca é tocado por ela.
- `lib.rs`: declara `pub mod instance;`.
- `Cargo.toml`: adiciona `log = { workspace = true }` (já era dependência do
  workspace; nenhuma crate externa nova).
- `Cargo.lock`: uma linha (`log` em `desktop-platform`).

## TDD

### Red

Com o módulo esqueleto (`todo!`) e todos os testes escritos antes:

```
test result: FAILED. 8 passed; 9 failed; 1 ignored
```

Falhas: `second_claim_hands_over_and_show_focusses_first`,
`verbs_validate_at_boundary`, `guard_queues_and_wakes`, `profile_slot_names`,
`status_returns_now_snapshot`, `parses_every_control_verb`,
`rejects_lines_that_are_not_ours`,
`refuses_arguments_that_are_not_shaped_like_tidals_own`,
`open_link_carries_plugin_links_within_their_limit`.
Log: `/tmp/opencode/f5-task1-red.log`.

### Green

```
nix develop -c cargo test -p desktop-platform
test result: ok. 17 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out
```

O ignorado é o teste live do keyring já existente. Rodei a suíte de
`instance::tests` 5× seguidas: 9/9 verdes em todas.

Testes obrigatórios, com os nomes exatos:
`second_claim_hands_over_and_show_focusses_first`, `verbs_validate_at_boundary`
(uri 129 → sem resposta; search 201; id com `*`), `guard_queues_and_wakes`,
`profile_slot_names`, `status_returns_now_snapshot`.

## Gate

```
nix develop -c bash scripts/check.sh
EXIT:0
```

Inclui `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --
-D warnings` e `cargo test --workspace` (11+17+159+119+4+16+193 testes etc.,
0 failed). Clippy local de `desktop-platform` também limpo.

Log: `/tmp/opencode/f5-task1-check2.log`.

## Arquivos

- `crates/desktop-platform/src/instance.rs` (novo)
- `crates/desktop-platform/src/lib.rs`
- `crates/desktop-platform/Cargo.toml`
- `Cargo.lock`

## Portado ~verbatim vs adaptado

Portado da referência (`labs/TidalFast/src/single_instance.rs` via
`fastframe-instance` v0.5.1):

- Mecanismo lock + socket privado, permissões 0700/0600, remoção de socket
  órfão, fallback “roda sem guarda” quando não dá para travar/escutar.
- Limites e timeouts (16 KiB, 1 s, 5 s, 3 s), handover com retry.
- Fila + snapshot + waker; listener nunca toca o app; `nowplaying` responde
  do snapshot; `stopped` como `NOTHING_PLAYING`.
- Tabela de verbos e validações (uri, busca, repeat/shuffle explícitos,
  `save-toggle`, `open-link`), inclusive rejeitar `repeat-set` desconhecido em
  vez de virar `off`.
- Diretório por perfil (`tidalgpui-<profile>`), caso Flatpak e a nota de
  macOS/tmpdir.
- Log só do verbo (nunca do payload).

Adaptado:

- Prefixo `tidalgpui:`; sem `!declined` — verbo inválido fecha sem resposta,
  como pede a tarefa.
- `fastframe_instance::{Slot, Claim, Outcome}` → `claim -> Option<Guard>` +
  `Reply` + `send`, com `std::sync::mpsc` e `std::fs::File::try_lock` (std).
- `SeekBy`/`VolumeBy`/`SetVolume`/`SeekTo` em `f64` (referência: inteiros).
- `SetRepeat(String)` validado em `off|context|track` (referência usava
  `RepeatMode` do player; o crate não conhece o player).
- `PlaySearch(String)` guarda `"<tipo> <palavras>"` validado (a enum da tarefa
  usa `String`; a referência usava `{kind, query}`). A Task 2 divide no
  primeiro espaço.
- `PluginLink` não existe como variante; `OpenLink(String)` aceita TIDAL e
  `tidaluna://`, com a regra de ≤2048 da referência. Canonicalização TIDAL
  fica no app (este crate não conhece TIDAL).
- `acquire(waker, link)` → `claim` sem waker + `Guard::set_waker`; handover
  fixo em `show` (links/`--play` usam `send` na Task 2).
- Windows/TCP+token não portado; fora do Unix roda sem guarda (documentado).

## Self-review

- Testes cobrem exatamente os nomes pedidos; validação de verbos tem também a
  tabela completa e rejeições da referência.
- Nenhum payload de usuário aparece em `Debug` de `ControlCommand` nem em log;
  testes só imprimem o verbo.
- Snapshot de resposta tem `\n` trocado por espaço, como na referência.
- Lock é liberado no drop do `Guard`; o listener destacado continua até o fim
  do processo (comportamento da referência). Testes limpam seus diretórios.
- `profile_slot_names` usa APIs públicas (`claim`/`slot_dir`/`slot_name`) e
  perfis distintos coexistem de fato.

## Concerns

1. `PlaySearch(String)`: por fidelidade à enum da tarefa, o payload é
   `"<tipo> <palavras>"`. Se o revisor preferir o shape da referência
   (`{kind, query}`), é melhor trocar agora, antes da Task 2.
2. `OpenLink` valida só a fronteira (≤2048, sem espaço/controle); a
   canonicalização e o limite de id TIDAL ≤64 ficam no app (Task 2), porque
   `desktop-platform` não pode depender da TIDAL.
3. Windows segue sem single-instance (roda sem guarda); macOS usa o mesmo
   código Unix e o tmpdir, mas só Linux foi executado.
4. `send` foi adicionado além da API listada — a Task 2 precisa dele para
   entregar `--play`/links sem depender de `claim` (que sempre manda `show`).
5. `log` entrou como dependência do crate (já no workspace); não é crate nova.
