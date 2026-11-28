# F7 / Task 3 — relatório: filtro de conteúdo + bloqueados na UI

Status: **feito, com ressalvas**.
Commit: `f8700f5 feat(app): filtro de conteúdo e bloqueados` (main, só `crates/app`).

## O que mudou

### Settings > Blocked
- `Route::Blocked` + `shell/pages/blocked.rs`, aberta pelo botão "View" da seção Playback.
- Listas Artists e Songs com Unblock. A linha some no clique (estado otimista do `Blocks`);
  a recusa a devolve ao mesmo lugar e o `Player` mostra o toast (também para Block/Unblock
  vindos dos menus, que antes só logavam). "Don't play this" não mudou.
- Os nomes são pedidos por id, 6 de cada vez; o que falha mostra "Unknown artist/song" + id e
  é pedido de novo na próxima abertura.
- Abrir relê as listas; falha sem lista mostra "Retry". Falha numa releitura mantém o que há.

### Filtro explícito/IA
- Dois switches em Playback; gravam e chegam ao player pela `Shell::settings_changed`.
- `Player::set_content_filter` manda ao motor, no `SetBlocked`, os bloqueios + as faixas
  conhecidas que o filtro barra: saem de Next up, shuffle e fila manual na hora e voltam ao
  religar. A faixa corrente barrada passa na hora (como "Don't play this").
- **Caminho online:** o `resolve_one` já filtrava, mas o `LibraryResolver` (resolução do motor
  na hora de tocar) não filtrava, nem na cópia local. Agora filtra antes de qualquer manifesto;
  com o filtro restritivo isso custa um `GET tracks/{id}` por resolução.
- Resoluções em voo, autoplay e restauração usam o filtro vigente, não o do começo.

### Gerações
- `block_era` no player: leitura/escrita de uma conta que saiu é descartada.
- `Blocks`: leitura que cruzou com uma escrita é descartada.
- Página: nomes com `era` por conta. Estado GPUI só é tocado via `WeakEntity::update`.

## i18n (para a Task 4)
Chaves novas em `messages.rs`: `settings.playback.explicit[.help]`, `settings.playback.ai[.help]`,
`settings.playback.blocked.open`, `blocked.*`. A copy é nova: confirmar com o autor.
O `accessibility_label` do Unblock concatena "Unblock" + nome (a Task 4 pode querer um
placeholder). As razões de recusa do `ContentFilter` seguem fora do catálogo (anteriores).

## TDD (vermelho antes)
Esqueleto inerte primeiro (rota vazia, `start_refresh` sem guarda, resolver sem usar o filtro).

| Teste | Vermelho |
|---|---|
| `blocked_list_unblocks_and_restores` | "falta a entrada dos bloqueados nos Ajustes" |
| `explicit_filter_greys_and_skips` (estendido) | "barrada fora da fila" |
| `unnamed_start_skips_blocked` (já existia, F4/T7) | passa sem mudança; vermelho só por mutação (sem `sync_blocked` em `set_blocked`) |
| `explicit_grey_and_skipped_everywhere` (nome do plano) | timeout: a barrada corrente não passava |
| `content_switches_apply_at_once` | "falta o explícito" |
| `the_engine_resolver_applies_the_content_filter` | "a faixa barrada resolveu" |
| `a_filter_change_during_resolution_still_holds` | next_up `[3, 1]` ≠ `[1]` (repetido por mutação) |
| `a_stale_block_answer_never_touches_the_next_account` | o bloqueio da conta que saiu ficava |
| `a_failed_block_read_offers_retry` | sem o Retry |
| `a_refresh_that_crossed_a_write_is_discarded` | "uma de cada vez"; a guarda de escrita por mutação |

## Verificação
- `cargo test -p tidalgpui`: 397 ok, 3 ignorados (repetido 4×).
- `cargo clippy -p tidalgpui --all-targets -- -D warnings` → 0; `scripts/check.sh` → 0.
- `nix build .#default -L` → 0.
- Fumaça do binário do nix → 124, sem pânico: HOME, XDG_* e XDG_RUNTIME_DIR temporários
  (slot próprio), D-Bus inexistente, sway headless 1280×800. Fica na tela de login.

## Ressalvas
1. Página nova sem checagem visual e sem virtualização (o teto das listas é 5000 ids).
2. Faixa sem rótulo (fila manual restaurada ou arrastada) não some da fila ao ligar o filtro;
   é recusada na vez dela, com aviso. Se já estava pré-carregada no instante da troca, toca.
3. Faixas barradas já no carregamento de um contexto não voltam ao religar sem tocar de novo.
4. Pular a faixa corrente ao desligar o filtro é decisão desta tarefa (o plano não diz).
   Pausado, o motor avança mas a barra só atualiza no Play (comportamento do Next atual).
5. Alguns testes antigos comparam `request.path` exato, que inclui a query (ex.: a checagem
   final de `local_playback_applies_the_content_filter` passa sempre). Não mexi.
