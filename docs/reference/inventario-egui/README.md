# Inventário egui do TidalFast

Tudo o que o TidalFast desenha na tela, por superfície: medidas, textos
exatos, estados, interações, condições de visibilidade e movimento, com
`arquivo:linha` em `labs/TidalFast/src/`. Gerado em 2026-11-27 por 4
agentes Muse Spark contributor (`#xhigh`) em paralelo, somente leitura.
Fora de escopo: Luna/plugins, `theme_*`, `look_dump`, `anchor_look`,
`css_motion`, `motion_events`.

| Fatia | Arquivo | Superfícies | Cobre |
|---|---|---|---|
| A | [a-shell.md](a-shell.md) | 23 | `mod`, `widgets`, `titlebar`, `topbar`, `sidebar`, `cursor`, `skeleton`, `keys` |
| B | [b-paginas.md](b-paginas.md) | 43 | `collection`, `artist`, `home`, `home_feeds`, `search`, `library`, `album_extras`, `album_credits`, `page_options`, `sticky`, `scroll_anchor`, `backdrop`, `cover_tilt` |
| C | [c-reproducao.md](c-reproducao.md) | 23 | `player_bar`, `quality_pill`, `player_utility`, `queue`, `now_playing`, `player_background`, `lyrics`, `lyrics_follow`, `radio`, `compact`, `audio_output`, `menus`, `dialogs` |
| D | [d-conta.md](d-conta.md) | 56 | `login`, `profile`, `settings`, `equalizer`, `blocked`, `downloads`, `save_later`, `activity`, `explore`, `feed`, `uploads`, `purchases`, `videos`, `now_playing_video`, `release_notes`, `update` |
| + | [complemento.md](complemento.md) | — | o que caiu entre as fatias: constantes de `motion`, rótulos de `SearchFilter`, padrões de `settings`, menu de compartilhar, textos do offline |

Uso: os briefs das tarefas de UI citam a seção da fatia correspondente; a
revisão final de cada fase de UI confere a tela contra este inventário.
