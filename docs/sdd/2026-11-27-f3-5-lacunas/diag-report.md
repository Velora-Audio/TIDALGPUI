# Diagnóstico: tabelas com altura 0 e álbum "não encontrado"

Base `4d1fee3`, 28/11/2026. Commits em `main`:

| Commit | Assunto |
|---|---|
| `5315484` | fix(app): tabela de faixas com altura nas páginas |
| `88e6c13` | fix(app): rolagem da página com a fila aberta |
| `c301696` | test(app): diagnóstico ao vivo de álbum |

## Bug 1: tabelas com altura 0

**Veredito: real, e afetava as janelas de verdade.** A causa não depende da janela de teste nem do tamanho: a `v_virtual_list` não tem altura intrínseca e estava numa coluna de altura automática (`page-column`, `flex_none h_auto`), onde o `flex_1` da área da tabela não recebe espaço. É a mesma passada de layout do app. Não foi observado numa sessão ao vivo.

**Correção:** `shell/pages/page_list.rs`, um elemento que ocupa `linhas × 48 px` na coluna, rola com a página e monta só as linhas dentro do recorte do ancestral (mais 2 de folga). O pedido de janelas ao `Pages` continua o mesmo. Saíram o `h_full` das raízes de álbum, playlist, mix, artista e rádio e os wrappers `flex_1().min_h_0()` das tabelas.

**Testes** (vermelhos antes):

- `album_table_rows_visible_in_window`: linhas visíveis, 48 px, abaixo do cabeçalho; rolagem até a linha 299; linhas fora do recorte não montadas; janela seguinte pedida.
- `liked_songs_table_rows_visible_in_window`.
- `every_route_renders_a_view`: passou a exigir a linha 0 visível em Coleção, álbum, top tracks, playlist, mix e curtidas (o vermelho parou na primeira, a Coleção).
- `rows_in_covers_the_clip_with_overscan` (unitário, escrito junto com o elemento).

Rádio usa a mesma tabela, mas não tem asserção de visibilidade própria.

### Achado ao lado: fila aberta travava a rolagem

Com o painel da fila aberto, `max_offset` era 0 em qualquer página: a coluna que reserva o painel era um `div` em bloco, e a área de conteúdo crescia até a altura da página. Trocado por `v_flex` (`shell/mod.rs`). Teste `page_scrolls_with_queue_open`, vermelho antes.

## Bug 2: álbum 77646164 com "o TIDAL não encontrou isso"

**Veredito: só esse id responde 404; o app está correto. Sem mudança de código.**

Diagnóstico: `crates/app/src/session/live.rs` (teste ignorado).

```
cargo test -p tidalgpui -- --ignored --nocapture album_pages_live
```

Lê configurações e o grant do cofre; não grava e não renova (endpoint de token morto; aborta se o token estiver vencendo). Saída da única execução:

```
país da conta: BR
album(77646164): ApiError::Status 404 subStatus=Some(2001)
album_tracks(77646164): ApiError::Status 404 subStatus=Some(2001)
favorite_albums(0): 200 "50 álbuns"
primeiro favorito: "Scorpios"
album(primeiro favorito): 200 "Scorpios"
album_tracks(primeiro favorito): 200 "10 faixas"
search: 200 "10 álbuns"
na busca: id 20115556 "Random Access Memories"
album(da busca): 200 "Random Access Memories"
album_tracks(da busca): 200 "13 faixas"
```

Além do pedido, o diagnóstico faz uma busca para achar um id que funcione: **20115556** (Random Access Memories, 13 faixas). O 77646164 vem da fixture; não apurei se ele é de outro país, se saiu do catálogo ou se nunca existiu. Como os outros álbuns respondem, não houve comparação nem teste `album_request_matches_reference_shape`.

A mensagem em português na UI inglesa ficou como está (F7).

## Verificação

- `cargo test -p tidalgpui -p tidalgpui-tidal` (no commit do Bug 1): 213 e 202 passaram, 0 falhas.
- `nix develop -c scripts/check.sh`: **0 só na 7ª tentativa** (618 passaram, 0 falhas, 6 ignorados). As 6 anteriores falharam apenas em `tidalgpui-engine player::tests::adaptive_engine_up_after_two_fast_tracks`.
- `nix build .#default -L`: 0.
- Smoke isolado (`HOME`, `XDG_*`, `XDG_RUNTIME_DIR` temporários, `WAYLAND_DISPLAY` absoluto, D-Bus inexistente), `timeout 8`: 124; slot criado no runtime temporário. No log: `update-desktop-database` ausente, fonte `.SystemUIFont` não encontrada, cofre inacessível (esperado sem D-Bus).

## Preocupações

1. **Teste instável no `engine`** (crate não tocada). Passa com `-p tidalgpui-engine` e falha na maioria das execuções do workspace. Causa provável, pela leitura do código e não reproduzida de propósito: o fetch falso termina em menos de 1 µs, `record_fetch` soma 0 e `Window::bps` exige `micros > 0`, então a sugestão de qualidade não sai.
2. **App do autor:** depois do smoke, `ps` não mostrava processo `tidalgpui` (o slot real tem um socket de 00:27). Não lancei nada sem isolamento nem enviei verbos; não apurei quando ou por que ele fechou.
3. Nenhuma das correções de layout foi conferida numa sessão ao vivo.
