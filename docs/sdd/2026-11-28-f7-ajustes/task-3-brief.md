# Task 3 brief — filtro de conteúdo + bloqueados na UI (F7)

Base: main atual. Só `crates/app` (motor e API já existem da F4/T7: ContentFilter, BlockedSet, blocks CRUD, Command::SetBlocked).

1. Página/diálogo de gerenciamento: lista de artistas e faixas bloqueados com Unblock, linha oculta durante in-flight, restaura em recusa (padrão F4/T7); "Don't play this" já existe — manter.
2. Filtro explícito/IA: toggle nas Ajustes com efeito imediato (cinza nas listas, fora do play/shuffle/queue-add, incluindo reprodução local — T9 da F6 já cobre o local; checar o caminho online).

Testes (vermelho antes): `blocked_list_unblocks_and_restores`, `explicit_filter_greys_and_skips`, `unnamed_start_skips_blocked`.

Processo: `nix develop -c cargo test -p tidalgpui`, clippy `-D warnings`, `scripts/check.sh` → 0, build + smoke isolado 124. Commit PT: `feat(app): filtro de conteúdo e bloqueados`.
