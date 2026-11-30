# Fumaça 1–18 — mapa teste → item + checklist humano

Origem: pedido original com 18 itens visuais de paridade contra o TIDAL
desktop. Para cada item, o(s) teste(s) automatizado(s) que o cobre(m) e o
resultado observado nesta sessão (binário `target/debug/deps/…-3aad43853c2404f1`,
`NO_PROXY=127.0.0.1,localhost`): **75/75 verdes**. O que só roda com backend
real vira item de checklist humano (§2).

## 1. Mapa item → teste (todos verdes nesta sessão)

| # | Item do pedido | Teste(s) automatizado(s) |
|---|---|---|
| 1 | explícito | `player::tests::explicit_filter_greys_and_skips`, `explicit_grey_and_skipped_everywhere`, `shell::top_bar::tests::dropdown_rows_show_kind_explicit_and_more` |
| 2 | fundo capa | `shell::pages::cover_backdrop::tests::backdrop_covers_the_top_with_450px_in_dark`, `backdrop_absent_without_cover`, `backdrop_absent_in_light_theme`, `blurred_cover_is_ready_off_thread`, `each_style_has_its_own_veil` |
| 3 | ordem disco | `player::tests::queue_album_adds_all_pages_in_order`, `shell::pages::track_table` (ordena por `(volume_number, track_number)`; cabeçalhos "Volume N") — sem teste dedicado de volumes; ver §2 |
| 4 | latência | `player::tests::latencia_spans_em_ordem_com_atraso_configuravel` (+ `docs/recon/t41-medicao-latencia.md`) |
| 5 | créditos | `shell::pages::album_credits::tests::credits_page_shows_three_track_cards`, `info_tab_shows_review_and_general_credits`, `info_tab_without_review_shows_general_credits`, `track_card_menu_opens`, `shell::pages::header::tests::album_credits_opens_route`, `pages::store::tests::album_credits_loads_review_and_track_cards`, `album_credits_review_404_keeps_general_credits` |
| 6 | artista | `pages::store::tests::artist_page_sections_render`, `shell::pages::artist::tests::followers_format_like_the_desktop`, `bio_clamp_cuts_on_chars_not_bytes`, `top_tracks_shows_exactly_five`, `top_tracks_meta_uses_the_shared_duration`, `header_and_sticky_action_ids_are_distinct`, `shell::pages::header::tests::artist_top_tracks_section_shows_five_with_covers`, `shell::tests::artist_top_tracks_page_numbers_each_row_with_cover` |
| 7 | aba Música | `shell::sidebar::tests::sidebar_nav_follows_tidal_order` (ordem Música, Feed, Explorar, Coleção; `nav-music` presente), `upload_row_shows_when_hide_uploads_is_off` |
| 8 | sem ouvidos | `shell::pages::home::tests::home_top_artists_section_gone` (Home sem seção de histórico/ouvidos mesmo com "Your listen history"), `shell::activity_tests::activity_offline_keeps_local_numbers` (estado `activity-local-empty`) |
| 9 | aspect featured | `shell::explore_feed_tests::home_promo_cards_keep_550_by_400` (+ `home_final_sections_render`, `home_because_header_shows_kicker_title_and_cover`) |
| 10 | vídeos | `shell::pages::video::tests::video_card_plays_from_collection`, `video_card_play_resolves_and_starts`, `video_screen_opens_from_route`, `pip_window_is_small_and_on_top`, `pip_closes_when_audio_starts`, `pip_closes_with_session` |
| 11 | curtidas | `shell::like::tests::like_toggles_optimistically`, `heart_state_follows_ids_cache`, `favorites_load_from_cache_without_network`, `follow_button_toggles_artist`, `playlist_and_mix_headers_keep_state_in_app`, `shell::sidebar::tests::liked_songs_lead_the_list_without_a_pin`, `library::tests::liked_songs_lead_the_sidebar_without_a_pin` |
| 12 | ordem sidebar | `shell::sidebar::tests::sidebar_sort_persists_per_account`, `recently_played_history_orders_the_sidebar`, `library::tests::sidebar_sort_lists_all_supported_orders` |
| 13 | barra opaca | `shell::player_bar::tests::player_bar_bg_is_opaque` |
| 14 | blur | `shell::now_playing::backdrop::tests::prepare_builds_a_full_turn_of_frames_with_a_bright_tint`, `invalid_bytes_are_not_a_backdrop`, `rotation_keeps_the_frame_filled` (+ `BackdropStyle::Blurred` no item 2) |
| 15 | fonte áudio | `shell::audio_output::tests::picker_lists_devices_and_selects`, `picker_marks_the_saved_device_even_when_unplugged`, `status_names_bit_perfect_and_fallback_reason`, `hardware_volume_keeps_bit_perfect`, `bit_perfect_off_when_volume_below_100` |
| 16 | compacto=PiP | `shell::compact::tests::compact_geometry_matches_constants` (320×320, mínimo 200×200), `shell::player_bar::tests::bar_sem_pip_morto`, `pip_vive_na_rota_de_video`, `shell::pages::video::tests::pip_window_is_small_and_on_top` |
| 17 | volume popup | `shell::player_bar::tests::volume_icon_toggles_mute`, `volume_popup_opens_on_hover`, `volume_popup_click_commits_live`, `volume_popup_drag_sets_half`, `volume_popup_wheel_steps`, `volume_popup_arrow_keys`, `volume_popup_closes_after_leave`, `shell::volume_popup::tests::arrows_step_by_sign` |
| 18 | playlist tidalfast | `shell::pages::playlist::tests::playlist_table_renders_before_recs`, `playlist_page_renders_items_and_recommendations` (tabela antes das recs, como no egui) |

Cobertura extra rodada junto (contexto): `header_has_shuffle_like_share_more`,
`quality_badge_shows_actual_quality`, `search_pills_filter_state`,
`explore_renders_sections`, `shelf_arrows_page_without_wheel_steal`,
`activity_page_shows_tops` — todos verdes.

## 2. Checklist humano (só com backend/conta real)

- [ ] 1. Abrir faixa explícita com filtro ligado: cinza + pula (conta real).
- [ ] 2. Capa de álbum real estica os 450 px do topo no tema escuro; some
  sem capa e no tema claro.
- [ ] 3. Álbum multi-disco: títulos "Volume N" na ordem do disco.
- [ ] 4. Medidor de latência: comparar com `t41-medicao-latencia.md` ao vivo.
- [ ] 5./6. Créditos e página do artista com dados reais (reviews, bios).
- [ ] 7./12. Nav Música→Feed→Explorar→Coleção; sort persiste entre contas.
- [ ] 8. Home sem bloco de ouvidos para conta nova/sem histórico.
- [ ] 9. Cards featured 550×400; porque-ouviu com capa.
- [ ] 10. Vídeo toca, PiP pequeno/no-topo, fecha ao tocar áudio.
- [ ] 11. Coração otimista; rollback na recusa; offline usa cache.
- [ ] 13./14. Barra 100% opaca; blur do backdrop igual ao desktop.
- [ ] 15. Trocar saída (DAC hw:) mostra bit-perfect/exclusivo real.
- [ ] 16. Janela compacta 320×320 (mín. 200×200); PiP só na rota de vídeo.
- [ ] 17. Popup de volume: hover abre, wheel ±5, setas, fecha ao sair.
- [ ] 18. Playlist: tabela de faixas antes das recomendações.
