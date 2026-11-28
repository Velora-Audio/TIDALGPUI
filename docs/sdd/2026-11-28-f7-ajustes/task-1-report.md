# F7 / Task 1 — relatório: tela de Ajustes + aparência

Status: **feito, com ressalvas**.
Commit: `73d24b5 feat(app): tela de ajustes com aparência` (main, só `crates/app`).

## O que mudou

### Ajustes
- `Route::Settings` + `shell/pages/settings.rs`: coluna de 816 com Account, Playback, Audio,
  Appearance, Language, Storage, About (um cartão por seção; sem abas nem busca).
- Reuso, sem tela duplicada: a lista de saída virou `audio_output::device_list` (popover da
  barra e Ajustes); o modo offline passa pelo mesmo `OfflineSwitch` do aviso/Downloads.
- Storage mostra as pastas e abre Downloads; About abre o cartão de atalhos.
- Language é só informativa (a Task 4 põe o seletor).
- Entradas: item "Settings" no menu da conta e `Ctrl+,` (nova linha no cartão de atalhos).

### Aparência
- `Settings::theme` (`dark` padrão, `#[serde(default)]`), `set_theme`; a shell aplica ao abrir
  e a cada mudança (`theme::apply`: tema do kit + `Palette`).
- `tokens::color::light` ao lado de `dark`; `Palette` e `ThemeConfig` saem de um macro por
  módulo (papel faltando num tema não compila). Contraste testado: texto ≥ 7, secundário ≥ 4,5,
  destaque ≥ 3.
- Cores literais saíram de `shell/`; o que fica sobre capa usa `theme::media`. Now playing e
  mini-player usam `Palette::dark()` nos dois temas.
- Prévia: miniatura clicável de cada tema, com o rádio embaixo.

### Layout estreito
- `< 900`: sidebar vira rail (botão de expandir desligado com dica; `Ctrl+B` ignorado; a
  preferência gravada não muda); margem da página 16.
- **Mínimo da janela principal: 960 → 800** (sem isso o `< 900` não era alcançável). O teste
  do compacto foi atualizado junto.
- Player bar: barra de progresso flexível, bloco da faixa até 28% com reticências; `< 1100`
  vãos e volume menores e o PiP (desligado) sai.
- Pela largura medida: tabela `< 600` fica com o título e os artistas embaixo (sem colunas de
  artista/álbum); capa do cabeçalho até 45% da coluna; ações do cabeçalho e da barra fixa
  quebram linha.

## i18n (para a Task 4)

`crates/app/src/messages.rs`: `Message { key, en }` pela macro `messages!`; `ALL` (só em
teste) lista tudo. A Task 4 troca `Message::text()` pela consulta ao catálogo (`key` =
`msgctxt`, `en` = `msgid`). Só os textos desta tarefa estão lá. A lista de saída, o aviso
offline e o cartão de atalhos (incluída a linha "Settings") seguem com texto na própria tela.
Copy nova, a confirmar com o autor: ver as chaves `settings.*` e `sidebar.needs-room`.

## TDD (vermelho antes)

Esqueleto inerte primeiro (rota vazia, `light()` = `dark()`, `apply`/`set_theme` sem efeito).

| Teste | Vermelho |
|---|---|
| `settings_route_renders_sections` | "falta a seção account" |
| `light_theme_uses_tokens_not_literals` | "o kit segue no escuro"; varredura provada por mutação (`rgb(0x1C1C1C)` na sidebar → "cores literais") |
| `narrow_layout_keeps_queue_reachable` | "mínimo 960×600"; só com o mínimo mudado: "falta o elemento sidebar-rail" |
| `saved_theme_applies_on_open` | tema do kit segue escuro |
| `theme_defaults_dark_and_persists` | Dark ≠ Light |
| `narrow_album_keeps_header_and_row_actions_visible` | "album-shuffle sai da coluna" |

Sem vermelho (escritos depois): `messages::tests::keys_are_unique` e o trecho a 800 px em
`pill_shows_actual_quality`. No teste dos Ajustes, a volta do offline passou a esperar a sonda
de rede (erro do próprio teste).

## Verificação

- `cargo test -p tidalgpui`: 387 ok, 3 ignorados. `clippy --all-targets -D warnings` → 0.
- `scripts/check.sh` → 0 (865 ok, 6 ignorados). `nix build .#default -L` → 0.
- Fumaça do binário do nix → 124, sem pânico: HOME, XDG_* e XDG_RUNTIME_DIR temporários
  (slot próprio), D-Bus inexistente, sway headless (800×600 claro, 1280×800 escuro).
- Visual: binário temporário (rota/login forçados por variável, **não commitado**) em sway
  headless: Ajustes claro 1280, e claro/escuro a 800×600 com a fila.

## Ressalvas

1. Ajustes só aparecem logado (a área de conteúdo mostra o login fora de `SignedIn`).
2. Layout estreito não conferido com dados reais; Home, Search, Collection, Downloads, History
   e Save for Later não foram revistos um a um (o conteúdo é recortado antes do painel).
3. Entre 900 e ~1000 com a fila aberta e a sidebar expandida a página fica com ~214–310 px.
4. A player bar é translúcida: o conteúdo transparece atrás dela (já era assim).
5. A 800 px o título na barra mostra poucos caracteres.
6. A paleta clara é nova (não há referência no inventário): falta o ok do autor.
7. Seletor de saída: "Padrão do sistema (compartilhado)" em português e placas repetidas
   ("sof-hda-dsp" ×5), ambos anteriores, agora visíveis nos Ajustes.
8. "Follow system" (inventário §17) não entrou: só Dark/Light.
9. `session::tests::restore_with_valid_grant_signs_in` falhou uma vez na suíte ("stale-access"
   ≠ "new-access") e passou nas repetições (15 isoladas + suítes completas); `session.rs` não
   foi tocado.
