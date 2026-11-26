# F0: roteiro de teste no macOS e no Windows

Código de plataforma da F0 que só foi visto no Linux (KDE/Wayland): janela com
decoração client-side, barra de título desenhada pelo app e área de arrasto.

## Preparar

- macOS 15+: Xcode Command Line Tools e Rust 1.98.0 (`rustup toolchain install 1.98.0`).
- Windows 10+: Visual Studio 2022 Build Tools (Desktop development with C++), CMake no PATH,
  Rust 1.98.0 MSVC.
- No repositório: `cargo run -p tidalgpui`.

## Conferir

1. A janela abre em 1440x900, centralizada, sem barra de título do sistema.
2. Fundo preto, texto em Hanken Grotesk; "Music" selecionado na sidebar.
3. **macOS:** os três semáforos ficam sobre a sidebar, à esquerda, centrados na linha
   superior (y por volta de 20), sem cobrir a marca "TIDAL". Anote se precisam subir,
   descer ou se afastar (valor atual: `traffic_light_position = (16, 20)` em
   `crates/app/src/main.rs`).
4. **Windows:** minimizar, maximizar e fechar aparecem no fim à direita da linha superior,
   depois do avatar, e funcionam.
5. Arrastar a janela pela linha superior funciona tanto sobre a coluna principal quanto
   sobre o topo da sidebar (ao lado de "TIDAL"). O botão de recolher a sidebar não arrasta.
6. Duplo clique na linha superior maximiza ou restaura (comportamento do sistema).
7. Redimensionar pelas bordas funciona; a janela não fica menor que 960x600.
8. Player bar na base, largura total, sem cortes.

Mande print das telas e o que divergir.
