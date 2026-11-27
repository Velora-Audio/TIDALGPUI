> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# SDD ledger — plan: docs/superpowers/plans/2026-11-26-f1-conta-catalogo.md

Spec: docs/superpowers/specs/2026-11-26-tidalgpui-design.md
Branch: main (autor consentiu commits em main). Antigravity desativado: N3 → mistral/mistral-large-4, N4 → mistral/zai-glm-5-3.

Ruling: credenciais OAuth = settings.json, senão ids públicos embutidos em base64 duplo — TidalFast e Talune fazem assim e login sem config exige — custo: se o autor não quiser ids embutidos, remover o fallback (1 commit).
Ruling: account_cache (cache de conta) movido de F1 para F3, quando há Home para mostrar — custo: abrir o app sem rede mostra login em vez de dados em cache até F3.

## Pre-flight

| Par/Tarefa | Produz → consome | Achado | Ruling |
|---|---|---|---|
| T1→T10,T11 | AppDirs, write_atomic | ok | — |
| T2→T11 | SecretStore, KeyringStore, MemoryStore | ok | — |
| T3→T7,T8,T9,T10,T11 | model types | AudioQuality usado em Settings (T10) e DTOs | ok |
| T4→T5,T6,T11 | ClientConfig, Endpoints, TidalGrant, AuthError, test_server | test_server feature `test-support` usada por app (T11) | ok |
| T6→T7,T8,T9,T11 | TidalApi, get_json, Base, Tokens, ApiError, HttpConfig | T10 usa tidal::HttpConfig/ClientIds: T10 depende de T4 e T6 | ok (ordem T1..T12 respeita) |
| T8→T9 | conversões dto/catalog | ok | — |
| T11→T12 | Session, AuthState | ok | — |
| T12 | teste continue_submits_pasted_address | depende de simular input GPUI; se inviável, DONE_WITH_CONCERNS | Ruling: aceitar verificação manual se o test-support não simular Input — custo: um teste a menos |
| T2 | teste live ignorado | orquestrador roda --ignored | ok |

## Tarefas
- T1 dispatched: base a6d5e72, mistral/zai-glm-5-3-flash (N2)
- Task 1: complete (a6d5e72..e9a7c22, review clean) — BOM (GLM Flash, 1ª)
- T2 dispatched: base fa83e12, mistral/mistral-large-4 (N3 reserva)
- Task 2: complete (fa83e12..e85ec23, review clean; live KWallet ok) — BOM (Mistral Large 4, 1ª)
- T3 dispatched: base dc441ad, mistral/deepseek-v4-1-flash-1017 (N1)
- Task 3: complete (dc441ad..c334028, review clean) — BOM (DeepSeek Flash, 1ª)
- T4 dispatched: base 0e4583e, mistral/mistral-large-4 (N3 reserva)
- T4 DONE ae0fff8 a004a5d ed93be5 (29 tests). Review (Opus): Important — TokenResponse e ClientIds derivam Debug com segredos. Fix round 1 → mesmo implementer. client_unique_key no refresh aceito (comportamento Talune).
- T4 fix round 1: 3160e9a; re-review ok (só Flow/Endpoints/AuthError/ClientConfig-like sem segredo derivam Debug).
- Task 4: complete (0e4583e..3160e9a, review clean após 1 fix) — BOM (Mistral Large 4)
- T5 dispatched: base d9b6ebe, mistral/mistral-large-4
- Task 5: complete (d9b6ebe..695dfda, review clean) — BOM (Mistral Large 4, 1ª)
- T6 dispatched: base 6fbfd0a, mistral/zai-glm-5-3 (N4 reserva do Neon)
- Task 6: complete (6fbfd0a..3b52108, review clean) — BOM (GLM 5.3, 1ª). Carry-forward p/ T11: PersistGrant chama o cofre (até 30 s) dentro do tokio → usar spawn_blocking no callback.
- T7 dispatched: base 0675b79, mistral/zai-glm-5-3-flash (N2)
- Task 7: complete (0675b79..03cf31b, review clean) — BOM (GLM Flash, 1ª). Criou api::testing (cfg(test)) para T8/T9.
- T8 dispatched: base b191bc3, mistral/zai-glm-5-3-flash (N2)
- T8 DONE fc608e8 ca0d529 (88 tests). Review (Opus): Important (levantado pelo próprio implementer) — has_more pelos itens filtrados erra em playlists com vídeo. Fix round 1: Page usa a janela (offset+limit<total) + next_offset.
- T10 dispatched em paralelo (crate app, sem sobreposição com o fix da T8): base ca0d529, mistral/zai-glm-5-3-flash (N2)
- T8 fix round 1: 56144da ok (janela em u64, limit da resposta). Lacuna menor (asserção has_more no nível tidal) corrigida pelo orquestrador em commit próprio. Task 8: complete (b191bc3..HEAD) — BOM (GLM Flash, 1 fix).
- T9 dispatched em paralelo com a T10 (crates distintos): base 81babd5, mistral/zai-glm-5-3-flash (N2)
- Task 10: complete (ca0d529..e7a1d18, review clean) — BOM (GLM Flash, 1ª). Carry-forward p/ T11: remover #![allow(dead_code)] de settings.rs ao ligar à sessão.
- Task 10 verdict: BOM. T11 dispatched em paralelo com a T9: base 0297757, mistral/zai-glm-5-3 (N4 reserva do Neon). Carry-forwards T11: spawn_blocking no PersistGrant; remover allow(dead_code) de settings.rs; logger do app.
- Pendência F0 (fonte): HankenGrotesk.ttf é variável (wght 100-900, padrão 400, 9 instâncias); arquivo único cobre 400/500/600/700. Se pesos não distinguirem visualmente, investigar o text system do GPUI, não os arquivos. Check visual segue no fumaça do fechamento.
- Task 9: complete (81babd5..e47635e, review clean) — BOM (GLM Flash, 1ª). 91 testes no crate tidal.

- Ruling: manter gpui-kit (=0.11) pela F1-F2; reavaliar no fechamento da F2 (release oficial do GPUI pelo Zed anunciado em 23/nov/2026 + para onde o gpui-component aponta). Migração barata pela fachada única gpui_kit::.
- Task 11: complete (0297757..ff77a17, review clean) — BOM (GLM 5.3, 1ª). 10 testes de sessão + 2 de runtime; guarda de geração nos dois lados. Carry-forward p/ T12: Shell recebe Entity<Session> (fim do SessionGlobal e do allow(dead_code) em session.rs); espera fixa 600 ms no teste tardio (minor).
- Task 12: complete (069c027..1e0084b, review clean) — BOM (Mistral Large 4, 1ª). Teste com janela real + teclas; SessionGlobal removido; allows restantes são pontuais e anotados.
- Fumaça ao vivo: o autor fará na próxima vez que abrir o app (login PKCE + device, restauração, logout, pesos da fonte). Pendente para fechar o épico. Verificação do orquestrador já verde: check.sh 0, 131 testes, KWallet live ok, nix build 0, run 8s sem pânico.
- Revisão final de épico (revisor fresco, mistral-large-4): 1 IMPORTANT + 4 MINOR. IMPORTANT verificado pelo orquestrador: TOCTOU cofre x geração (save em voo termina após o delete do sign_out e ressuscita o grant). Fix round → implementer da T11 (GLM 5.3): mutex único do cofre com checagem de geração DENTRO da seção crítica + teste late_vault_save_after_sign_out_is_dropped. MINORs: write_private no settings.json e allow obsoleto no mesmo fix; Settings::load na thread da UI RECUSADO com razão (leitura única no boot); nota de correção do has_more no plano aplicada pelo orquestrador.
- Fix da revisão final: 158c2b1 (TOCTOU: trava única do cofre, geração conferida DENTRO; teste late_vault_save_after_sign_out_is_dropped RED no código velho) + aa7914c (settings.json 0600 via write_private; allow obsoleto removido). Revisão do orquestrador: 5/5 caminhos de mutação serializados. Verificação final: check.sh 0, 132 testes no workspace.
- F1 implementação COMPLETA (12/12 tarefas + revisão final de épico corrigida). Pendente para fechar o épico: fumaça ao vivo do autor (próxima abertura do app) — passos 1-6 de docs/testing/f1-macos-windows.md. Depois: apagar este workspace SDD, veredito final no ledger, plano da F2.
