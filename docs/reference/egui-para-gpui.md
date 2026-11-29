# Migração egui → GPUI (com GPUI-KIT)

> Guia de referência para migrar apps egui/eframe para GPUI + GPUI-KIT.
> Nasceu da migração do TidalFast (egui) para o TidalGPUI; os exemplos vêm
> dos dois. Escrito para engenheiros e agentes — cada seção diz o que muda
> na prática, não só o equivalente nominal.

Fontes de verdade: código deste repo (`crates/app/src/{shell,theme}`,
`session.rs`, `runtime.rs`), docs do GPUI-KIT em
`labs/GPUI-KIT/website/docs/` (`entity.md`, `task.md`, `style.md`,
`action.md`, `focus.md`, `comparison.md`) e o TidalFast em
`labs/TidalFast/src/` como contraponto egui.

## 1. A mudança de modelo mental

| egui/eframe | GPUI |
|---|---|
| `App::update` roda **todo frame** (60–120×/s) | `Render::render` roda **só depois de `cx.notify()`** |
| Estado do widget morre no fim do frame (o que sobra vive em `Memory`/`Id`) | Estado vive em **entidades** (`Entity<T>`), fora da árvore de elementos |
| `ctx` global clonável e `Send` — qualquer thread pode `request_repaint` | Sem contexto global mutável: mudanças via `Entity::update` na thread da UI |
| Widgets chamados em ordem = ordem de desenho | Árvore de elementos declarativa; foco/overlay/z-index explícitos |

A regra que mais quebra migração: **no GPUI o render é uma descrição, não um
comando**. `if ui.button(...).clicked() { self.login() }` vira um handler
(`cx.listener`, `.on_click`) que atualiza a **entidade** e chama
`cx.notify()`. Nunca mude estado dentro de `render`.

Consequências:
- egui redesenha continuamente "de graça"; no GPUI, esqueceu o `notify()` =
  tela congelada. Animação usa a API de animação do GPUI, não `request_repaint`.
- Leitura de estado custa pouco em egui (você já está rodando); no GPUI a
  tela observa entidades (`cx.observe`) e re-renderiza quando elas mudam.

## 2. Estrutura do app

```rust
// eframe
fn main() { eframe::run_native("App", opts, Box::new(|cc| MyApp::new(cc))) }
impl eframe::App for MyApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::TopBottomPanel::bottom("player").show(ctx, |ui| self.player(ui));
        egui::CentralPanel::default().show(ctx, |ui| self.content(ui));
    }
}

// GPUI + GPUI-KIT
fn main() {
    application().run(|cx: &mut App| {
        gpui_kit::init(cx);            // tema, assets
        theme::init(cx);               // paleta do app
        cx.open_window("main", options, |win, cx| {
            Shell::new(/* entidades */, cx).into()
        });
    });
}
impl Render for Shell {
    fn render(&mut self, _win: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex().child(self.player_bar(cx)).child(self.content(cx))
    }
}
```

- Painéis egui (`TopBottomPanel`/`SidePanel`/`CentralPanel`) viram **flexbox**:
  `div().flex().flex_col()` (com alturas/larguras fixas nos elementos de
  barra) — não existe conceito de painel.
- Decoração client-side (botões da janela, arrastar, resize) = `TitleBar`
  do gpui-kit; no egui isso era viewport do eframe.
- Exemplo real: `crates/app/src/shell/` (sidebar, top bar, player bar).

## 3. Tabela de correspondência de widgets

| egui | GPUI-KIT / GPUI | Nota |
|---|---|---|
| `ui.label`, `RichText` | `div().child("…")` + text styles; `StyledText` p/ rico | Texto retido em `SharedString` |
| `ui.button` (pílula/secundário) | `Button` + `ButtonVariants` (`primary`/`secondary`/`ghost`), `Sizable` | botões de ícone = `Icon` dentro |
| `ui.text_edit_singleline` | `Input` (gpui-kit) | valor em entidade; submit via handler |
| `ui.checkbox` | `Switch` | |
| `ui.spinner` | `Spinner` | |
| `ui.add(egui::Image…)`, `TextureHandle` | `img("https://…")` | assíncrono com cache; não existe textura manual |
| `ui.painter()` | `canvas()` element | pinta direto por frame |
| `ScrollArea` | `Scrollable` / `ScrollableElement` | |
| `ComboBox` | `Dropdown` | |
| menu/popup/context | `Popover` / `ContextMenu` / `Modal` | egui: `egui::menu`, `Popup` |
| janela flutuante | janela nativa (`open_window`) ou `Modal` | egui: `ViewportBuilder` |
| `egui_extras::TableBuilder` | `DataTable` (linhas+colunas virtualizadas, redimensionáveis) | |
| lista longa (`ScrollArea` + slice) | `uniform_list` (core) / `VirtualList` (gpui-kit) | **nunca** mil filhos num `Scrollable` |
| tooltip (`Response::on_hover_text`) | `Tooltip` / `.tooltip()` | |
| `DragValue`/`Slider` | verificar catálogo atual do gpui-kit; senão, controle próprio | |
| fonts custom (`FontDefinitions`) | `AssetSource` + `rust-embed` + text styles com peso | exemplo: `theme/` deste repo |
| atalhos (`ui.input`, `ctx.input`) | **actions** + `bind_keys` + `key_context` | ver seção 6 |

Onde o egui não tinha nada pronto e o GPUI-KIT tem: i18n, temas preset,
editor de código, markdown, dock. Onde o egui é mais direto: desenho
imperativo pontual (`ui.painter`) e binário menor (~5 MB vs ~12 MB).

## 4. Estado: entidade por "tela"

egui: o `App` é um struct gigante mutado dentro do `update`. GPUI: crie uma
entidade por área de estado (`Entity<Session>`, `Entity<Player>`, …), a view
as observa e os handlers as atualizam.

```rust
// view observando
struct Shell { session: Entity<Session>, /* … */ }
Shell::new(session /* … */, cx) { cx.observe(&session, |_, _, cx| cx.notify()); /* … */ }

// handler atualizando
fn sign_out(&mut self, _win: &mut Window, cx: &mut Context<Self>) {
    self.session.update(cx, |s, cx| s.sign_out(cx));
    cx.notify();
}
```

- O que em egui era `ctx.data_mut::<T>(id)` (estado por `Id`) vira campo da
  entidade; `Id` manual some.
- Elemento interativo precisa de identidade: `.id("player-bar")` (egui gerava
  `Id` automático). Ver `element_id.md` do GPUI-KIT.
- Interação do usuário nunca é lida por polling (`ui.input`); é evento:
  `.on_click`, `.on_hover` (pseudo-classes de estilo), actions.

## 5. Rede e threads

O padrão egui típico (o do TidalFast: runtime tokio numa thread, `Command`
por canal mpsc, `ctx.request_repaint` no fim) **não deve ser portado**. O
padrão GPUI (o deste repo, ver `runtime.rs`/`session.rs` e `task.md`):

1. runtime tokio `static` (`LazyLock`) criado no app;
2. a UI pede: `cx.spawn(async move { let r = runtime::spawn(work).await; … })`;
3. o resultado volta com `session.update(cx, |s, cx| { s.aplicar(r); cx.notify() })`
   usando `WeakEntity` para não ressuscitar tela fechada;
4. **nada** da UI é tocado de dentro do tokio; work blocking (keyring, disco)
   vai em `spawn_blocking`;
5. interface otimista: resposta atrasada de geração antiga é descartada.

## 6. Tema, fonte, unidades

- egui `Visuals`/`Style` → `Theme`/`ThemeMode` do gpui-kit; cores do produto
  numa **paleta global** (aqui: `ActiveTidalTheme::tidal()` via `cx.tidal()`).
- Fonte custom embutida: `rust-embed` + registro no `AssetSource`; pesos são
  propriedades do text style. (Nota 2026-11: a Hanken variável foi trocada por 4 pesos estáticos da Geist — o GPUI 0.3.14 não interpola variável e desenhava tudo no peso padrão.)
- Unidades: `Vec2::new(12.0, 8.0)` vira `px(12.)`/`rem(0.5)`; espaçamentos
  via `gap_2()`/`p_4()` (nomes Tailwind) e flexbox no lugar do layout
  automático do egui.
- Hover/press: em egui você repinta manualmente; no GPUI são estilos
  pseudo-classe (`.hover:bg(...)`) — o framework aplica.

## 7. Checklist de armadilhas

1. Render puro: sem mutação, sem I/O, sem `println` de debug por frame.
2. Sem `notify` = sem atualização; animações pela API do GPUI.
3. Estado de widget (scroll, foco, valor de input) pertence à entidade —
   ele **não** sobrevive no elemento.
4. Lista grande = `uniform_list`/`VirtualList`; `ScrollArea` cheio de filhos
   era aceitável em egui e é erro aqui.
5. Imagens: `img()` remoto, sem baixar textura à mão.
6. Atalhos globais = actions + keybinds com `key_context`, não leitura de
   `ui.input` por frame.
7. Foco é explícito (`FocusHandle`); sem isso, teclado não chega.
8. Todo texto retido em `SharedString`.
9. Teste de UI existe e é headless: `#[gpui_kit::test]` + `TestAppContext`
   (egui não tinha equivalente — aproveite, não deixe a UI sem teste).
10. egui desenha na ordem das chamadas; GPUI desenha a árvore — popovers e
    menus devem ser declarados como tais (senão ficam por baixo).

## 8. Receita de migração

1. Mapear telas → entidades (o `App` do eframe é o gabarito: cada campo
   vira entidade ou vai para uma).
2. Mapear painéis → flexbox da shell; portar decoração com `TitleBar`.
3. Portar tema: cores → paleta global; fonte → embed + text styles.
4. Trocar o runtime de rede pelo padrão da seção 5 (runtime tokio +
   `cx.spawn` + geração p/ descartar resposta velha).
5. Portar tela por tela, começando pela de login (texto, botão, input,
   spinner — o conjunto mínimo de widgets).
6. Cada tela: teste `#[gpui_kit::test]` de comportamento antes do visual.
7. Por último: atalhos, foco e acessibilidade (actions, `FocusHandle`).

Ferramenta de contraste: `labs/GPUI-KIT/website/docs/comparison.md`
(matriz egui × GPUI-KIT com notas do que cada um faz melhor).
