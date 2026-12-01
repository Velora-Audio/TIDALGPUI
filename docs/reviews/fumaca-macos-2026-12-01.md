# Fumaça macOS 2026-12-01 — triagem

Origem: sessão de teste com a conta real (log em `tool-outputs/01a23240...`).
Legenda: ✅ corrigido · 🔍 investigado, falta confirmar · ❓ precisa de info · ⏳ na fila.

## P0 — som e estabilidade

- ✅ `icons/volume-2.svg` inexistente (11 mil erros no log, FPS 3–5 com música tocando): era o indicador de "tocando". `lucide()` apontava para fora do set embutido do kit; `pencil/trash/pin/pin-off` tinham o mesmo defeito latente. SVGs oficiais vindos para `tidal/icons/`, 6 usos trocados, helper `lucide()` removido.
- ✅ `write` sem teto (mac e win): se o callback/dispositivo parasse de consumir, o motor travava em silêncio. Agora: rechecagem de `alive` + teto de 5 s sem progresso → `NoDevice` (o motor surfaceia em vez de congelar).
- 🔍 "Parou de tocar durante os testes": no log não há nenhum erro de reprodução/engine/saída — só o spam do ícone e loads lentos (abaixo). Hipóteses restantes: stall coberto acima, ou dispositivo trocado no meio. Falta o sintoma exato.
- 🔍 "Lento conforme navega / limite do TIDAL": no log, `album header-join` de 5–19 s e `feed` de 9 s, mais 403 em capas `resources.tidal.com`. Sem 429 no período. A investigar: pool/timeout/retry do HTTP e joins em série do álbum.

## P1 — reprodução e telas

- ⏳ Clipes tocam áudio mas não mostram vídeo (decoder indisponível no log: `video_cover`).
- ⏳ Capa animada no cheia (clique na capa via player bar) e no compacto.
- ⏳ Player bar: fundo deveria ser a capa com blur forte; modos cor/desfoque não aplicam nela; pill de qualidade com fundo semi em vez de sólido.
- ⏳ Capa do álbum/página não ocupa o espaço (sem center/center); capa da playlist com bordas pretas.
- ⏳ Página do álbum: meta "9MÚSICAS·56:13" sem separadores; cabeçalho da tabela em 12 px; faixa selecionada sem arredondamento.
- ⏳ Clicar no título da player bar não leva à faixa no álbum (paridade Talune + 3 linhas).
- ⏳ Playlists: título/artista levam para posição no disco/artista; Liked Songs = Coleção>Músicas (mesma tela + Reproduzir/Ordem aleatória/Filtrar).
- ⏳ Minha atividade + recentes dedicados (backend, sem sidebar dinâmica), melhor espelho do tidalfast.
- ⏳ Capa do álbum → créditos → popup da capa.

## P2 — janelas e overlays

- ⏳ Logo mac vs referências (ver pergunta 1): estados aberto/fechado.
- ⏳ Now playing: dois ícones iguais; busca interage por baixo no cheia; botões ativar/desativar sem desfazer; semáforos sob o sair-do-cheia; sem deslize sob a letra.
- ⏳ Compacto: semáforos sob ícone; X minimiza em vez de fechar.
- ❓ "Botão offline na coleção, mal localizado aplicado": sem interpretação segura.
- ⏳ Capa cheia (clique na capa via player bar e compacto para capa animada) — ver P1.
