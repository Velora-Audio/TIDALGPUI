# SDD ledger — plan: docs/superpowers/plans/2026-11-27-f5-sistema.md

Lei/referência: docs/recon/f5-recon-platform.md (arquivado; constantes na §5)
Rulings: blueprint exclusivo = TidalFast (reserve/ring ~verbatim; alsa.rs adaptado ao nosso Output); Linux do monorepo Talune NÃO portado (não-revisado); teclas de mídia = rota MPRIS; occlusion = só a regra; compact no fim se couber, senão F7.

## Pre-flight

| Par/Tarefa | Produz → consome | Achado | Ruling |
|---|---|---|---|
| T1→T2 | Guard/verbos | ok | — |
| T2→T3/T4 | parse_tidal_uri (F3), Player cmds | ok | — |
| T3 | zbus novo | flake: verificar se dbus/zbus precisa de lib (zbus é pure-rust c/ async-io; conferir) | ok |
| T5→T6 | StreamParams{bits,valid_bits} + Fallback + devices() | chamadas F2 imunes (defaults) | ok |
| T5 | reserve via zbus | mesmo crate do MPRIS | ok |
| T7 | autostart/power no desktop-platform + zbus login1 no app | ok | — |
| deps novas | zbus, open | workspace deps | ok |

## Tarefas
- F5 T1 dispatched: base 1daa2f7, mistral/deepseek-v4-1-flash-1017#max. Instância única ~verbatim do TidalFast.
- RULING DO AUTOR (27/nov): provider Mistral FORA daqui em diante (GLM Flash e DeepSeek Flash incluídos). Único modelo de execução/revisão: meta/muse-spark-1.3-contributor#xhigh. T1 já estava em voo no DeepSeek (despachada antes do ruling).
- Decisão do autor: T1 (DeepSeek/Mistral, em voo) termina; revisão do orquestrador; fixes e tudo daqui em diante no Muse contributor #xhigh.
- Task 1: complete (1daa2f7..5586e6d) — BOM (DeepSeek, último despacho Mistral). 17 testes; dep 'log' do workspace (ok). Notas p/ T2: PlaySearch = '<kind> <query>' (dividir no 1º espaço); OpenLink só limita 2048 (canonicalização no app); Windows sem guarda (roteiro).
- RULING DO AUTOR (27/nov): claude1/claude-haiku-5-5 e claude1/claude-sonnet-5-5 disponíveis (só a conta claude1); acompanhar consumo com 'claude-usage' (zsh -ic). Escala: Haiku = simples c/ base; Sonnet = longas c/ referência; Muse contributor #xhigh = maior peso e revisão final. Uso no ruling: sessão 13%, semana 4%.
- F5 T2 dispatched: base 1abbf32, claude1/claude-sonnet-5-5. Uso antes: sessão 13%, semana 4%.
- RULING DO AUTOR (27/nov): restam ~US$4 de cota Mistral — usar um modelo flash na próxima rodada. Escolha: T7 (autostart + energia, porta ~verbatim, escopo pequeno) em mistral/zai-glm-5-3-flash#max, logo após a T2. Se a cota acabar no meio: descartar o WIP e redespachar em claude1/haiku. Depois disso Mistral encerrado.
- Task 2: complete (1abbf32..3371639 + 49630c0) — BOM com ressalvas (Sonnet, 1ª). Orquestrador corrigiu o Exec do .desktop (apontava p/ .tidalgpui-wrapped, sem o ambiente do wrapper Nix) com teste. Ressalvas aceitas: --play a,b entrega só o 1º id na 2ª instância (play-uri é de uma faixa); ToggleSaved ignorado até a biblioteca; nowplaying sem álbum/arte/device; parte dos testes sem passo vermelho (processo). Carry-forward F8: Exec aponta p/ store path — some no GC até o próximo start.
- F5 T7 dispatched: base d3a7db0, mistral/zai-glm-5-3-flash#max (rodada final da cota Mistral, ~US$4). Se a cota acabar: descartar WIP e redespachar em claude1/haiku.
- Autor: lacunas de paridade da F3 registradas no ledger; decisão adiada para depois da F5 (terminar o plano atual primeiro).
- Autor: seguir a ordem do plano até terminar tudo. T7 (já em voo, fora de ordem) termina; depois T3 → T4 → T5 → T6 → T8 → revisão final, sem paralelo no crate app.
- Autor: Claude (claude1) só com esforço low/medium/high (o 'hard' do autor = 'high' no opencode; sondado). Padrão: Sonnet#high (longas c/ ref), Haiku#high (simples); low/medium não usados salvo pedido.
- Autor: foco em #medium para Sonnet e Haiku (substitui o padrão #high).
- Task 7: complete (5e963fb..fa22ac9) — BOM (GLM Flash #max, última rodada Mistral, 1ª). 534 testes; zbus puro Rust (já no lock via gpui). Notas: GPUI 0.2.2 sem evento de oclusão — regra Budget testada, fio no desenho = follow-up; --minimized = minimizar até a T4; Ack::wait sem uso (limpar na revisão final); flake quit_flushes_pending 1× sob carga (pré-existente, observar). Uso claude1: sessão 31%, semana 6%.
- F5 T3 dispatched: base 7005db0, claude1/claude-sonnet-5-5#medium. MPRIS via zbus no padrão da T7 (thread própria) + dreno do handoff da T2.
- Task 3: complete (7005db0..e505bde) — BOM (Sonnet#medium, 1ª). 5 pinos + teste de bus #[ignore] sob dbus-run-session; orquestrador conferiu no bus REAL do KDE: org.mpris.MediaPlayer2.tidalgpui, Identity TidalGPUI, PlaybackStatus Paused (sessão restaurada). Ressalvas: sem passo vermelho (processo); fila restaurada sem álbum/arte até re-resolver; replay da mesma faixa sem Seeked; Stop = pause+seek 0. Flake quit_flushes_pending 2ª ocorrência → corrigir na revisão final.
- F5 T4 dispatched: base 8467f4c, claude1/claude-sonnet-5-5#medium. Uso: sessão 40%, semana 7%.
- Task 4: complete (8467f4c..4565745) — BOM (Sonnet#medium, 1ª, vermelho antes). Orquestrador conferiu no Plasma real: item registrado no StatusNotifierWatcher, GetAll/GetLayout do Plasma e Activate recebidos. BÔNUS: quit entrava em pânico ('no reactor running') com play report ativo — corrigido via runtime::spawn (pode ser a causa do flake quit_flushes_pending; observar). Ressalvas: GPUI só minimiza (sem esconder de verdade); ícone desenhado em código (repo sem ícone do app — F8); REVISÃO FINAL deve checar: pedido de close do WM/logout é recusado com bandeja visível → risco de travar o logout do KDE (sair no PrepareForShutdown/fim de sessão do logind).
- F5 T5 dispatched: base 6216948, meta/muse-spark-1.3-contributor#xhigh. Máquina: sof-hda-dsp hw:0,0; WirePlumber segura ReserveDevice1.Audio0; acesso por ACL do logind (sem grupo audio).
- Task 5: complete (6216948..8d896eb) — BOM (Muse contributor #xhigh, 1ª). Orquestrador rodou o #[ignore] ao vivo no sof-hda-dsp: reserva → open hw exclusivo (48 kHz) → pause solta → resume retoma; WirePlumber (pid 2077) segura o Audio0 de volta depois. Ressalvas: ring.rs portado e SEM USO (allow(dead_code)) — contra o 'sem código morto especulativo'; decidir na revisão final (remover ou usar); set_volume com allow até a T6.
- F5 T6 dispatched: base 1a4b25f, claude1/claude-sonnet-5-5#medium. Uso: sessão 55%, semana 9%.
- Task 6: complete (1a4b25f..2072b09) — BOM com ressalvas (Sonnet#medium, 1ª). Fallback exclusivo→compartilhado com motivo (audio-out/fallback.rs); popover na barra; troca de dispositivo = snapshot → restart → restore pausado. Ressalvas: volume por hardware não ligado (diverge do TidalFast; F7) — volume<100% = não bit-perfect honesto; audio_buffer_ms e release_on_pause gravados sem uso (revisão final: ligar ou remover); popover sem conferência visual; 1 dos 4 testes escrito depois (verificado por mutação).
- F5 T8 dispatched: base 4493093, claude1/claude-haiku-5-5#medium (simples c/ base: reaproveita backdrop/now playing).
- Autor: claude2 disponível. claude-usage = claude1-usage; claude2-usage (alias). Agora: claude1 sessão 67%/semana 10%; claude2 sessão 11%/semana 9%. Regra: próximo despacho Claude vai na conta com menos uso de sessão; mesmos modelos e esforço (Sonnet/Haiku #medium).
- Task 8 (Haiku#medium, claude1): 2c04216 — orquestrador testou ao vivo (XDG temporário com compact=true + screenshot): a vista compacta desenha, mas a janela fica 960×600 — o window_min_size da janela principal (Wayland: set_min_size só na criação; gpui 0.2.2 sem setter em runtime) vence o resize. Fix round → claude2/claude-sonnet-5-5#medium: compacto vira janela própria (min 200×200) trocando de lugar com a principal (fecha a principal ao entrar, reabre ao sair — 1 entrada na barra de tarefas).
- Task 8: complete (4493093..146acd2) — BOM após 1 fix (Haiku#medium + fix Sonnet#medium claude2). Orquestrador viu ao vivo: janela compacta própria, pequena e quadrada. Ressalvas: X da barra de título da principal não segue a regra da bandeja; texto da busca some na troca; flake quit_flushes_pending 1/8 (3ª ocorrência).
- Revisão final F5 dispatched: meta/muse-spark-1.3-contributor#xhigh. Pauta: logout com bandeja, código morto (ring/set_volume/Ack::wait/settings), flake quit_flushes_pending, X da principal + troca compacta, --play a,b, foco 1-5, threads zbus, paridade F5, roteiro f5-macos-windows.md ausente.
- Revisão final F5 (Muse #xhigh): 3 IMPORTANT + 5 MINOR; código morto: KEEP os 4 (justificado). I1 logout/shutdown sem salvar; I2 X da title-bar fura a bandeja (gpui-component remove_window sem on_close_window); I3 flake = espera de relógio num runtime compartilhado. Foco 1-5 PASS. Fix → claude2/sonnet#medium: I1-I3 + M1-M4 (M4 = roteiro f5-macos-windows.md). M5 carry-forward.
- Fix final: e447a6b..6b1b868 ok (claude2 Sonnet#medium). Orquestrador: check.sh 0; inibidor 'delay shutdown' listado; SIGTERM sai 0 em 124 ms. Notas: shutdown cancelado ainda fecha o app; UI travada precisa de SIGKILL; logout real do KDE não testado. F5 FECHADA.
