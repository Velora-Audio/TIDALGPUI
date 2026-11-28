# F5 Sistema — revisão final (fresh reviewer, read-only, sem builds)

Fase: `git diff 1daa2f7..HEAD` (~15 commits). Lidos: plano F5, ledger, recon §1–5,
8 task reports, e o código citado. O orquestrador já validou ao vivo no KDE Wayland
(MPRIS, tray, exclusivo `hw:0,0` com reserva tomada/devolvida, compact).

## Vereditos por área

- **T1 instância única: OK.** Claim antes de qualquer janela (`main.rs:84`); segunda
  execução entrega o verbo e sai sem MPRIS/tray. `ControlCommand` esconde payloads
  no `Debug` (`instance.rs:106`); log só do verbo (`:468`). Listener só enfileira.
- **T2 handoff/opener/tidal://: OK c/ ressalva MINOR-2.** Allowlist http(s)+host,
  erro nunca repete o endereço. `.desktop` atômico + compare-before-write, Nix
  wrapper desembrulhado.
- **T3 MPRIS: OK c/ ressalva MINOR-1.** Epoch descarta comando de faixa velha,
  `SetPosition` filtra trackid+faixa, `Can*` honestos, `Seeked` no seek, posição
  ao vivo extrapolada com clamp. Servidor em thread própria, sem join, sem tocar
  GPUI (snapshot em Mutex + canais).
- **T4 bandeja: OK, mas IMPORTANT-1 e IMPORTANT-2.** SNI+dbusmenu em zbus puro,
  `shown` = watcher + host, regra close-esconde correta no caminho do WM.
  Defesa do exit documentada (sem `mem::forget`, zbus não panica com bus morta).
- **T5 exclusivo+reserva: OK c/ ressalva MINOR-3.** Blueprint TidalFast honrado:
  reserve→open→probe, PRIORITY=10, `RequestRelease=false`, EBUSY 4×150ms,
  EACCES→audio-group, pause=drain+close+release, resume re-reserva sem zerar.
- **T6 seletor+fallback: OK.** `FallbackFactory` tenta `hw:` a cada start, recusa
  tipada → compartilhada com motivo no `OutputReport`, nunca mudo; `Failed`
  propaga. Status nunca mente (só "Bit-perfect" com prova).
- **T7 autostart+energia: OK, mas IMPORTANT-1.** XDG atômico/idempotente,
  `supported()` respeita Flatpak/perfil; inibidor `delay` só tocando; suspend em
  2 fases com `Ack`. Oclusão = regra pura sem fio (GPUI 0.2.2 não expõe evento).
- **T8 compacto: OK c/ ressalva IMPORTANT-2.** Swap abre-nova-antes-de-fechar
  (nunca sem janela; falha mantém a velha e reverte settings); `WindowSlot`
  seguido por MPRIS/bandeja/handoff; `guard_close` religado por janela.

## IMPORTANT (bloqueiam o fechamento)

### I1. Logout/shutdown: close recusado + nenhum caminho de save na saída da sessão
- Onde: `crates/app/src/tray.rs:599` (`close` → `Hide`), `crates/app/src/power.rs`
  (só `PrepareForSleep`), `crates/app/src/player.rs:955` (`on_app_quit`).
- Por quê: com a bandeja à vista, o pedido de close do gerenciador de sessão é
  recusado (minimiza). O app não assina `PrepareForShutdown` nem trata SIGTERM, e
  o GPUI não fala XSMP. No logout o processo é morto: `save_queue_session` e o
  flush do play report nunca rodam (a fila em disco sobrevive e envia no próximo
  boot, mas a sessão de fila perde a janela do debounce). De quebra, o inibidor
  `delay` segurado enquanto toca atrasa o desligamento até `InhibitDelayMaxSec`.
- Fix (1 linha de intenção): assine `PrepareForShutdown` com o mesmo padrão
  `Ack` do suspend (salva a sessão, confirma, solta o inibidor, `cx.quit()`) —
  o que também consome o `Ack::wait` hoje morto (ver K4).

### I2. X da barra de título da janela principal ignora a regra da bandeja
- Onde: `crates/app/src/shell/mod.rs:659` (`TitleBar::new()` sem `on_close_window`);
  prova externa: `gpui-component-0.11.0/src/title_bar.rs:98,278` — no Linux o X
  chama `window.remove_window()` direto salvo `on_close_window` configurado, e
  `remove_window` programático não passa pelo `on_window_should_close` do
  `tray.rs:589`. O próprio relatório da T8 confessa ("comportamento anterior").
- Por quê: com a bandeja à vista, o X fecha o app em vez de minimizar — viola a
  regra da T4 por um caminho que o usuário usa todo dia. Sem perda de dados
  (`on_app_quit` salva), mas comportamento errado.
- Fix: configure `.on_close_window(...)` no `TitleBar` para rotear pelo mesmo
  `tray.close` (minimiza com bandeja à vista, senão sai).

### I3. Flake `play_report::tests::quit_flushes_pending` — causa-raiz e fix
- Onde: `crates/app/src/play_report/tests.rs:542` (falha: "a fila em disco não
  apareceu"), produção em `crates/app/src/play_report.rs:1151,1200`.
- Causa-raiz: o teste depende de latência de escalonamento entre runtimes. Os
  três `observe()` sempre geram o `Msg::Listen` (o `ListenTracker` termina a
  listen no `Stopped`; canal unbounded nunca descarta) e o `save()` só roda na
  tarefa do **runtime estático compartilhado** (`crate::runtime::spawn`, 2
  workers). Sob `cargo test --workspace` em paralelo, esses 2 workers saturam
  e a mensagem não é processada dentro da janela fixa de 5 s do poll — por isso
  falha ~1 em 4–8 runs cheios e nunca isolada. Não é bug de produção.
- Fix: handshake determinístico em vez de poll de parede — adicione mensagem
  de `Ping` com ack só para teste; como o canal é FIFO por remetente, o ack
  prova que o `Listen` já foi processado, e aí o arquivo é conferido sem loteria.

## MINOR

- **M1.** `crates/app/src/mpris.rs:788` loga `{:?}` do `Command`, cujo
  `SetPosition { track, .. }` carrega string vinda do cliente D-Bus — inconsistente
  com o `Debug` redigido do `ControlCommand`. Fix: redigir `track` no `Debug` ou
  logar só o nome da variante.
- **M2.** Segunda instância com `--play a,b` entrega só o primeiro id
  (`crates/app/src/handoff.rs:247` pega o primeiro; a primeira execução em
  `main.rs:41` toca todos). Fix: emitir um verbo `play-uri` por id (o protocolo
  aceita verbos repetidos) ou documentar o limite da flag de desenvolvimento.
- **M3.** `Reservation::drop` dá `join` na thread da reserva
  (`crates/audio-out/src/exclusive/reserve.rs:52`), que antes faz um round-trip
  `release_name` no bus; um bus travado (cenário de logout!) prende
  pause/stop/quit. Fix: remover o `release_name` explícito (o nome solta sozinho
  ao dropar a conexão) ou limitá-lo com timeout.
- **M4.** Critérios de saída pendentes: `docs/testing/f5-macos-windows.md` não
  existe (SMTC/thumbbar/WASAPI/CoreAudio/menu/notch/TouchBar seguem só como
  roteiros); workspace SDD ainda não arquivado em `docs/sdd/`.
- **M5.** Compacto (carry-overs já documentados na T8, não bloqueiam): sem capa,
  scrim de 2 stops vs 7 do TIDAL, sem fade/heart/lyrics/seek na barra, texto da
  busca renasce vazio na troca; oclusão segue regra sem fio.

## Itens conhecidos — vereditos

1. **Logout (T4): IMPORTANT I1** — sem `PrepareForShutdown`/SIGTERM, close
   recusado atrasa e depois morre sem salvar. Fix acima.
2. **Dead code — veredito KEEP para os 4** (todos documentados e testados):
   - `exclusive/ring.rs` (`mod.rs:28`): primitiva portada verbatim, 4 testes
     verdes, custo zero em runtime — **manter** para o futuro caminho com thread.
   - `ExclusiveAlsaOutput::set_volume` (`alsa_hw.rs:773`): **manter**; fiar exige
     método novo no `Output` + motor + mixer do usuário → F7.
   - `Ack::wait` (`power.rs:103`): **manter e consumir agora** no fix I1.
   - `audio_buffer_ms` / `release_on_pause` (`settings.rs:112,123`): gravados e
     clampados, sem efeito ainda — comentários já avisam que a F7 fia.
     **Manter** (migração-segura; sem UI ninguém é induzido ao erro).
3. **Flake: IMPORTANT I3** — causa-raiz acima + fix determinístico.
4. **Title-bar X: IMPORTANT I2** — confirmado na fonte do `gpui-component`;
   swap compacto em si é seguro (abre-antes-de-fechar, `WindowSlot` seguido,
   `guard_close` religado em `rebind_window`).
5. **`--play a,b` segunda instância: MINOR M2** — aceitável (flag de dev), mas o
   fix de um verbo-por-id é trivial; sem ele a 1ª e a 2ª execução divergem.

## Review Focus 1–5 (ponta a ponta)

1. **Segunda instância: PASS.** Claim antes de janela/MPRIS/tray; handover com
   retry; desconhecido fecha sem resposta. Sem duplicação.
2. **Reserva: PASS.** `RequestRelease=false`, prio 10; pausa/drop/quit liberam
   (testes com FakeBus + ao vivo `hw:0,0` devolvido ao WirePlumber); timeout sem
   bus → abre sem reserva (`Unavailable`), nunca trava.
3. **Recusa → fallback: PASS.** `InUse/NotAllowed/NoDevice/Unsupported` com
   mensagens (grupo de áudio nomeado); `Failed` nunca vira fallback; motivo
   sempre no status; resume recusado cai para a compartilhada somando frames.
4. **Pause/resume: PASS.** `close_locked` drena+fecha+libera; `played` congela;
   resume re-reserva/reabre os mesmos params; frames somados primária+compartilhada.
5. **MPRIS honesto: PASS.** Geração descarta faixa velha; `SetPosition` confere
   trackid e faixa; `Can*` exigem faixa (seek exige tocando/pausado); `Stop` =
   pause+seek(0) documentado; `Fullscreen=false`, sem `OpenUri`/TrackList (ok).

## Threads e segredos

- MPRIS/tray: threads terminam ao soltar o `Handle` (queda do canal, sem join);
  instância e `PrepareForSleep`: destacadas até o fim do processo (padrão
  documentado da referência); reserva: join limitado a 1 round-trip (M3).
  Nenhuma toca estado GPUI fora da thread do GPUI (átomos/canais/snapshot).
- Segredos: verbos/links/buscas nunca em log (`Debug` redigido, `log_key`
  `search:*`, opener nunca ecoa endereço, settings sem conteúdo de arquivo);
  exceção: M1.

## Tabela de paridade (linha F5 do roadmap)

| Item | Estado |
|---|---|
| `single_instance` | done (`instance.rs`) |
| `link` | done (validação na fronteira + `parse_tidal_uri` da F3 reutilizado) |
| `opener` | done (`opener.rs`) |
| `autostart` | done (`autostart.rs`) |
| `power` | done (regra `Budget` + inibidor + suspend com ack) |
| `occlusion/` | **partial** (regra testada, sem fio no desenho — GPUI não expõe evento) |
| `thumbbar/` | **deferred-by-ruling** (roteiro Windows; doc F5 ausente — M4) |
| `tray_exit` | done (analisado; sem `mem::forget` com zbus, documentado) |
| `notch`, `mac_links`, `mac_menu`, `mac_notch`, `mac_touchbar_crash_guard` | **deferred-by-ruling** (roteiros macOS; doc F5 ausente — M4) |
| `exclusive/{alsa,reserve,ring}` | done (alsa + reserve fiados; ring primitiva keep — K) |
| `exclusive/wasapi` | **deferred-by-ruling** (roteiro; doc F5 ausente — M4) |
| `ui/audio_output` | done (seletor + status honesto; volume de hardware → F7) |
| `ui/compact` | done c/ ressalvas (I2 + M5) |

F5 precisa de correções: I1 (save no logout/shutdown), I2 (X da title-bar pela regra da bandeja), I3 (flake com handshake determinístico)
