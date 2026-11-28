# UI gate checklist (adaptado de Meshcraft ADR-06 + UI-3D renderer)

Fonte: `alfu32/meshcraft` issue #21, `docs/decisions/ADR-06-gpui-raylib.md` e
`docs/UI-3D_renderer.md` (branch `work`, 2026-10-19). Aqui só o que vale para
o Tidal (sem raylib/3D): nosso "viewport" é a pipeline de `img()` + listas
virtuais + backdrop.

## Gate (rodar em cada blitz de UI, no backend real)

1. **Dono do evento pelos bounds reais** — clique/hover/teclado só dentro do
   retângulo medido, com DPI/escala e resize aplicados. Overlay respeita
   z-order e clipping. (Cobre: clique atrás da player bar.)
2. **Pipeline de imagem com gate** — backend ativo registrado, carga
   assíncrona, cache, resize, teardown limpo; sem readback por frame.
   Medir com rede lenta. (Cobre: capa ausente.)
3. **Resize/DPI registrado** — backend exato (Wayland/X11), tamanhos
   mínimo/máximo, posição dos controles de janela por plataforma.
   (Cobre: controles em posição estranha, compacto 200×200.)
4. **Foco e roteamento de teclado** — campo de texto consome antes do
   atalho; Esc com ordem fixa (diálogo → lyrics fullscreen → fullscreen →
   now playing). (Cobre: volume diferente, atalhos.)
5. **Paridade de comando** — menu, botão, atalho e "…" chamam o mesmo
   comando com o mesmo ID. (Cobre: páginas playlist/álbum, MAX vs Lossless
   enquanto for UI.)
6. **Custo parado** — app parado sem tocar fica perto de zero (referência
   deles: 57% → 2% ao sair do repaint contínuo). Medir antes/depois.

## Não se aplica

Textura GPU compartilhada, shadow-map, picking 3D, arrays densos, LOD,
culling. Nosso blur de backdrop é pré-render (filmstrip), não filtro/GPU.
