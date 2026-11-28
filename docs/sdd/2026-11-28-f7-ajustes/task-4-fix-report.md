# F7 / Task 4 — rodada de correção: catálogos semeados do TidalFast

Commit: `c22dcaa feat(app): catálogos semeados das traduções do TidalFast` (15 `.po` + 1 teste).

## Origem por idioma

`../labs/TidalFast/assets/i18n/<idioma>.po`, casando `msgid` (+ `msgid_plural`) exato,
sem entradas fuzzy (não há). Licença: projeto do mesmo autor, MIT.

| Idioma | Não vazias antes → depois (de 479) |
|---|---|
| de-DE, es, fr, it, ja, nl, pl, pt-PT, ru, sv, tr, uk, zh-Hans, zh-Hant | 0 → 284 cada |
| pt-BR | 479 → 479 (283 do TidalFast, 196 nossas) |
| en | intacto (msgstr = msgid) |

`grep -c 'msgstr "[^"]'` dá 279: as outras 5 são plurais (`msgstr[n]`).

**Por que não ~800:** o TidalFast tem ~959 entradas, mas só 284 têm `msgid` igual a um dos
nossos. Chave que o código não declara é recusada pelo teste ("chave morta"). As 195
restantes seguem vazias (inglês).

O `Plural-Forms` de cada idioma veio do cabeçalho do TidalFast.

## msgid repetido com contextos diferentes

Escolhido o `msgctxt` do nosso uso: Dark/Light → `theme` (não o "Leve" do crossfeed),
Following → `artist`, Space → `key`, Blur/Color → `player background`, All → `filter`.
Artist, Follow e Unfollow → a entrada sem contexto.

## pt-BR

Frase nossa mantida num caso: `downloads.toast.done` fica "Download concluído" (o
TidalFast reusa o título "Baixados" no aviso; aqui são chaves separadas).

41 frases passaram a ser as do TidalFast:

| Chave | Antes | Depois |
|---|---|---|
| settings.playback.offline.help | Toca só os seus downloads e não faz solicitações ao TIDAL até você desativar. | Reproduzir apenas seus downloads e não fazer solicitações ao TIDAL até você desativar. |
| settings.playback.blocked.open | Ver | Exibir |
| settings.audio.output.help | Os alto-falantes ou fones em que o som toca. | Os alto-falantes ou fones onde tocar. |
| blocked.help | Veja e edite o conteúdo que você bloqueou. | Veja e edite seu conteúdo bloqueado. |
| equalizer.presets | Predefinições | Presets |
| common.filter-tracks | Filtrar músicas | Filtrar faixas |
| kind.track | Música | Faixa |
| kind.tracks | Músicas | Faixas |
| kind.mixes-and-radio | Mixes e rádios | Mixes e rádio |
| menu.go-to-track-radio | Ir para a rádio da música | Ir para a rádio da faixa |
| menu.dont-play | Não tocar esta música | Não tocar isto |
| dialog.folder.hint | Dê um nome à nova pasta | Dê um nome à sua nova pasta |
| dialog.cover.selected | Capa escolhida para a playlist | Capa da playlist selecionada |
| dialog.delete-playlist.body | Excluir esta playlist? Esta ação não pode ser desfeita. | Tem certeza de que deseja excluir esta playlist? Esta ação não pode ser desfeita. |
| dialog.duplicate.title.one | A música já está nesta playlist | Música já está nesta playlist |
| dialog.duplicate.title.many | As músicas já estão nesta playlist | Músicas já estão nesta playlist |
| shortcuts.mute | Silenciar ou restaurar o som | Silenciar ou ativar o som |
| shortcuts.like | Adicionar ou remover a música atual da Minha coleção | Adicionar ou remover a faixa atual de Minha coleção |
| shortcuts.shuffle | Ligar ou desligar a ordem aleatória | Ativar ou desativar a ordem aleatória |
| login.paste | Cole o endereço mostrado no navegador | Cole o endereço do seu navegador |
| login.reopen | Não abriu? Abra a página de login de novo | Não abriu? Abra a página de login novamente |
| now-playing.tab.similar | Músicas semelhantes | Faixas semelhantes |
| now-playing.track-radio | Rádio da música | Rádio da faixa |
| now-playing.suggested | Músicas sugeridas | Faixas sugeridas |
| offline.banner.lost | Você está offline. Só as músicas baixadas tocam até a conexão voltar. | Você está offline. Só as faixas baixadas tocam até reconectar. |
| offline.hint.manual | Isso precisa de conexão. Desative o modo offline para usar o TIDAL de novo. | Isso precisa de conexão. Desative o modo offline para usar o TIDAL novamente. |
| collection.create-a-playlist | Criar uma playlist | Criar playlist |
| collection.mixes.empty.help | Os mixes e rádios que você adicionar à coleção aparecem aqui. | Mixes e rádios que você adicionar à sua coleção aparecem aqui. |
| header.play.disabled | Nenhuma música reproduzível aqui | Nenhuma música reproduzível nesta visualização |
| header.shuffle.disabled | Nenhuma música reproduzível aqui | Nenhuma música reproduzível nesta visualização |
| home.recently-played | Tocadas recentemente | Reproduzidos recentemente |
| history.cleared | Histórico de reprodução apagado | Histórico de reprodução limpo |
| history.clear.action | Apagar histórico | Limpar histórico |
| history.empty | Nada tocado recentemente | Nenhuma reprodução recente |
| history.empty.help | As músicas tocadas aparecem aqui. | As músicas reproduzidas aparecem aqui. |
| downloads.retry-failed | Repetir os que falharam | Tentar novamente as que falharam |
| downloads.empty.help | Use Baixar em um álbum, playlist ou mix para ouvir sem conexão. | Ative Baixar em um álbum, playlist ou mix para ouvir sem conexão. |
| downloads.toast.no-space | Não há espaço em disco para {name}. São necessários cerca de {needed}, e há {free} livres. | Não há espaço em disco suficiente para {name}. São necessários cerca de {needed} e há {free} livres. |
| queue.playing-from | Tocando de | Reproduzindo de |
| queue.empty | Nada na fila | Nenhuma música na fila |
| playlist.menu.move | Mover para pasta | Mover para a pasta |

## Teste

- Antes (script de conferência fora do repo, `check`): 0 não vazias nos 14, 4017
  divergências, saída 1. Depois: 0 divergências, saída 0.
- Única mudança fora dos `.po`: `plural_forms_follow_the_language_shown` usava o alemão
  como idioma vazio e falhou (`["0 Songs", "1 Song"]`). Agora confere o alemão semeado e a
  reserva em inglês com uma chave ainda vazia (`count.removed-tracks`). A cobertura de
  `en`/`pt-BR` não mudou.
- `cargo test -p tidalgpui`: 403 ok, 3 ignorados. `clippy --all-targets -D warnings` → 0.
  `scripts/check.sh` → 0 (886 ok, 6 ignorados). `nix build` e fumaça não repetidos.

## Ressalvas

1. **As traduções dos 14 não aparecem pela interface:** o seletor e a detecção do sistema
   só oferecem `en` e `pt-BR` (`OFFERED`, `from_system_tag`). Mudar isso é código.
2. Só com `"language"` posto à mão no `settings.json` um deles é usado, em mistura com o
   inglês, e o plural sai errado em parte deles: o app só conhece duas formas (pl, ru, uk
   usam a segunda para qualquer n ≠ 1) e ja/zh, com uma forma só, caem no inglês quando
   n ≠ 1.
3. O pt-BR mistura "faixa" (TidalFast) e "música" (nossas), e "Presets" convive com
   "predefinições" na ajuda do equalizador.
4. A linha do `THIRD-PARTY.md` cita só frases do pt-BR; agora os 15 catálogos derivam do
   TidalFast.
