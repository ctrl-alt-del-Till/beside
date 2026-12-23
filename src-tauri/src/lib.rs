mod autoeq;
mod db;
mod db_backup;
pub mod errors;

/// Sent to every web service. MusicBrainz and ListenBrainz ask for a way to contact the app's
/// authors: the project page.
pub const USER_AGENT: &str = concat!("BeSide/", env!("CARGO_PKG_VERSION"), " ( https://github.com/ctrl-alt-del-Till/beside )");
mod scrobble;
mod radio;
mod library;
mod media_keys;
mod navidrome;
mod mini_player;
mod open_files;
mod playback;
mod player_commands;
mod updates;
mod util;

use library::{Library, covers, scanner::Scope};
use playback::{Player, PlayerEvent};
use tauri::http::{Response, StatusCode};
use tauri::{Emitter, Manager};
use tauri_plugin_window_state::StateFlags;

/// What the window-state plugin remembers. Not visibility: `mini_player` decides which window shows.
pub const WINDOW_STATE_FLAGS: StateFlags = StateFlags::all().difference(StateFlags::VISIBLE);

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Must come first: a second start hands its files to the running app and quits.
        .plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
            let files = open_files::files_from_args(argv.into_iter().skip(1), std::path::Path::new(&cwd));
            if files.is_empty() {
                mini_player::focus(app);
            } else {
                open_files::open_files(app, files);
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_opener::init())
        // Window size, position and maximized state survive a restart.
        .plugin(tauri_plugin_window_state::Builder::new().with_state_flags(WINDOW_STATE_FLAGS).build())
        // Serves cached cover thumbnails: `cover://localhost/<key>_<size>.jpg`
        // (on Windows `http://cover.localhost/...`). Build URLs with `convertFileSrc(name, "cover")`.
        .register_uri_scheme_protocol("cover", |ctx, request| {
            let name = request.uri().path().trim_start_matches('/');
            let lib = ctx.app_handle().state::<Library>();
            let bytes = covers::is_valid_file_name(name)
                .then(|| std::fs::read(lib.cover_dir.join(name)).ok())
                .flatten();
            match bytes {
                Some(bytes) => Response::builder()
                    .header("Content-Type", "image/jpeg")
                    .header("Cache-Control", "public, max-age=31536000, immutable")
                    .body(bytes),
                None => Response::builder().status(StatusCode::NOT_FOUND).body(Vec::new()),
            }
            .expect("valid response")
        })
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            let cover_dir = app.path().app_cache_dir()?.join("covers");
            std::fs::create_dir_all(&data_dir)?;
            std::fs::create_dir_all(&cover_dir)?;
            // A pending restore, and a copy before this version upgrades the schema.
            db_backup::before_open(&data_dir.join("library.db"));
            let library = Library::open(data_dir.join("library.db"), cover_dir)?;

            let volume = library
                .setting(player_commands::SETTING_VOLUME)
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.8);
            let replay_gain = player_commands::replay_gain_config(&library);
            let handle = app.handle().clone();
            let player = Player::start(volume, replay_gain, move |event| {
                let _ = match event {
                    PlayerEvent::State(state) => {
                        media_keys::update(&handle, &state);
                        player_commands::follow_device(&handle, &state);
                        // Off the playback thread: the database may be busy with a scan.
                        let h = handle.clone();
                        tauri::async_runtime::spawn_blocking(move || save_session(&h));
                        handle.emit(playback::EVENT_STATE, state)
                    }
                    PlayerEvent::Position(ms) => handle.emit(playback::EVENT_POSITION, ms),
                    PlayerEvent::Spectrum(levels) => handle.emit(playback::EVENT_SPECTRUM, levels),
                    PlayerEvent::Played { track_id, at } => {
                        // Files from outside the library (negative ids) are only scrobbled.
                        if track_id > 0
                            && let Some(lib) = handle.try_state::<Library>()
                            && let Err(err) = lib.record_play(track_id, at)
                        {
                            eprintln!("could not record play: {err}");
                        }
                        if let (Some(info), Some(scrobbler)) = (track_info(&handle, track_id), handle.try_state::<scrobble::Scrobbler>()) {
                            scrobbler.scrobble(info, at);
                        }
                        handle.emit(playback::EVENT_PLAYED, track_id)
                    }
                    PlayerEvent::Skipped { track_id } => {
                        if track_id > 0
                            && let Some(lib) = handle.try_state::<Library>()
                            && let Err(err) = lib.record_skip(track_id)
                        {
                            eprintln!("could not record skip: {err}");
                        }
                        Ok(())
                    }
                    PlayerEvent::Started { track_id } => {
                        if let (Some(info), Some(scrobbler)) = (track_info(&handle, track_id), handle.try_state::<scrobble::Scrobbler>()) {
                            scrobbler.now_playing(info);
                        }
                        let h = handle.clone();
                        tauri::async_runtime::spawn_blocking(move || player_commands::automix_after_start(&h, track_id));
                        Ok(())
                    }
                };
            });

            let scrobbler = scrobble::Scrobbler::start(data_dir.join("library.db"), app.path().app_config_dir()?.join("lastfm.json"))?;

            player.send(playback::Command::Equalizer(player_commands::start_eq(&library)));
            player.send(playback::Command::Crossfade(player_commands::load_crossfade(&library)));
            player.send(playback::Command::Device(player_commands::load_device(&library)));
            player.send(player_commands::output_mode_command(player_commands::load_output_mode(&library)));
            player_commands::restore_session(&library, &player);
            navidrome::commands::load(&library);
            app.manage(library);
            app.manage(player_commands::SessionSaver::default());
            app.manage(updates::PendingUpdate::default());
            app.manage(open_files::ExternalTracks::default());
            app.manage(player);
            app.manage(scrobbler);
            let lib = app.state::<Library>();
            // Catch changes made while the app was closed.
            lib.request_scan(app.handle().clone(), Scope::Full);
            lib.restart_watcher(app.handle());
            media_keys::init(app.handle());
            radio::init(app.handle());
            // Old tag backups go after 30 days (or when they take too much space).
            {
                let h = app.handle().clone();
                tauri::async_runtime::spawn_blocking(move || library::safety::prune_library(&h.state::<Library>()));
            }
            // Emergency copy of the database every 7 days.
            {
                let h = app.handle().clone();
                tauri::async_runtime::spawn_blocking(move || db_backup::weekly(&h.state::<Library>()));
            }
            // Started by opening files ("Open with"): they replace the restored queue.
            let cwd = std::env::current_dir().unwrap_or_default();
            open_files::open_files(app.handle(), open_files::files_from_args(std::env::args().skip(1), &cwd));
            // The main window starts hidden (tauri.conf.json): show it or the mini player.
            mini_player::quit_with_main(app.handle());
            mini_player::show_initial(app.handle())?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            library::library_status,
            library::list_albums,
            library::add_music_folder,
            library::remove_music_folder,
            library::rescan_library,
            library::rescan_library_full,
            library::views::get_album,
            library::views::get_track,
            library::views::get_track_credits,
            library::views::rate_track,
            library::views::set_track_comment,
            library::views::set_track_danceability,
            library::views::list_all_tracks,
            library::edit::edit_tags,
            library::edit::image_preview,
            library::edit::reveal_tracks,
            library::lyrics::lyrics_lookup,
            library::lyrics::lyrics_save,
            library::lyrics::get_lyrics,
            library::artist_info::artist_info,
            library::recommend::recommend_local,
            library::recommend::recommend_discover,
            library::covers::cover_color,
            library::recommend::recommend_open_artist,
            library::artist_info::artist_open_link,
            library::discogs::discogs_status,
            library::discogs::discogs_connect,
            library::discogs::discogs_disconnect,
            library::discogs::discogs_search,
            library::discogs::discogs_proposal,
            library::discogs::discogs_apply,
            library::edit::app_setting_get,
            library::edit::app_setting_set,
            library::views::get_artists,
            library::views::get_artist,
            library::views::get_genres,
            library::views::get_genre_tracks,
            library::views::get_folder,
            library::search::search_library,
            library::search::search_filter_options,
            library::dj::matching_tracks,
            library::stats::stats_listening,
            library::stats::stats_library,
            library::duplicates::duplicates_find,
            library::duplicates::duplicates_count,
            library::duplicates::duplicates_ignore,
            library::duplicates::duplicates_resolve,
            library::analysis::analysis_status,
            library::analysis::analysis_start,
            library::analysis::analysis_cancel,
            library::playlists::playlist_tree,
            library::playlists::playlist_create,
            library::playlists::playlist_rename,
            library::playlists::playlist_delete,
            library::playlists::playlist_set_pinned,
            library::playlists::playlist_move,
            library::playlists::playlist_folder_create,
            library::playlists::playlist_folder_rename,
            library::playlists::playlist_folder_delete,
            library::playlists::playlist_folder_move,
            library::playlists::playlist_folder_set_collapsed,
            library::playlists::playlist_get,
            library::playlists::playlist_count_present,
            library::playlists::playlist_membership,
            library::cover_search::cover_search,
            library::safety::tag_history,
            library::doctor::doctor_examine,
            library::doctor::doctor_count,
            library::doctor::doctor_ignore,
            library::doctor::doctor_unignore_all,
            library::doctor::doctor_apply,
            library::safety::tag_history_files,
            library::safety::tag_undo,
            library::safety::tag_backups_clear,
            library::safety::tag_backup_limit_set,
            updates::update_check,
            updates::update_install,
            db_backup::db_backups,
            db_backup::db_backup_now,
            db_backup::db_backup_save,
            db_backup::db_backup_restore,
            db_backup::db_backups_reveal,
            library::cover_search::cover_apply,
            library::playlists::playlist_remove_tracks,
            library::playlists::playlist_add,
            library::playlists::playlist_remove_items,
            library::playlists::playlist_move_items,
            library::playlists::album_track_ids,
            library::playlist_files::playlist_import_m3u,
            library::playlist_files::playlist_export_m3u,
            library::playlist_files::playlist_export_serato,
            library::playlists::smart_preview,
            library::playlists::smart_create,
            library::playlists::smart_update,
            player_commands::player_state,
            player_commands::player_play_album,
            player_commands::player_play_tracks,
            player_commands::player_enqueue,
            player_commands::player_toggle,
            player_commands::player_next,
            player_commands::player_previous,
            player_commands::player_seek,
            player_commands::player_set_volume,
            player_commands::player_set_replay_gain,
            player_commands::player_set_replay_gain_prefer_measured,
            player_commands::player_jump,
            player_commands::player_queue,
            player_commands::player_set_spectrum,
            player_commands::player_get_eq,
            player_commands::player_set_eq_per_device,
            autoeq::autoeq_search,
            autoeq::autoeq_load,
            library::quality::quality_status,
            library::quality::quality_start,
            library::quality::quality_cancel,
            library::quality::quality_spectrogram,
            library::loudness::loudness_status,
            library::loudness::loudness_start,
            library::loudness::loudness_cancel,
            player_commands::player_devices,
            player_commands::player_get_output_mode,
            navidrome::commands::navidrome_status,
            navidrome::commands::navidrome_connect,
            navidrome::commands::navidrome_sync,
            navidrome::commands::navidrome_disconnect,
            player_commands::player_set_output_mode,
            player_commands::player_set_device,
            mini_player::mini_player_open,
            mini_player::mini_player_close,
            mini_player::mini_player_on_top,
            mini_player::mini_player_set_on_top,
            mini_player::app_quit,
            player_commands::player_set_eq,
            player_commands::player_get_crossfade,
            player_commands::player_get_automix,
            radio::radio_list,
            radio::radio_search,
            radio::radio_add,
            radio::radio_remove,
            radio::radio_rename,
            radio::radio_play,
            radio::radio_now_title,
            player_commands::player_set_automix,
            player_commands::player_set_crossfade,
            scrobble::lastfm_status,
            scrobble::lastfm_reload,
            scrobble::lastfm_begin_auth,
            scrobble::lastfm_finish_auth,
            scrobble::lastfm_logout,
            scrobble::lastfm_set_options,
            scrobble::lastfm_open_config_folder,
            scrobble::listenbrainz_status,
            scrobble::listenbrainz_connect,
            scrobble::listenbrainz_disconnect,
            scrobble::listenbrainz_set_scrobbling,
            scrobble::open_external,
            scrobble::scrobble_flush,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| match event {
            tauri::RunEvent::Exit => save_session(app),
            // macOS hands opened files over as an event, not as arguments.
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Opened { urls } => {
                let files = urls.iter().filter_map(|u| u.to_file_path().ok()).collect();
                open_files::open_files(app, files);
            }
            _ => {}
        });
}

/// Scrobble data: from the library, or for opened files from outside it, from their tags.
fn track_info(app: &tauri::AppHandle, track_id: i64) -> Option<scrobble::TrackInfo> {
    if track_id < 0 {
        app.try_state::<open_files::ExternalTracks>()?.info(track_id)
    } else {
        app.try_state::<Library>()?.track_info(track_id)
    }
}

/// Saves queue and position (see `player_commands::SessionSaver`).
fn save_session(app: &tauri::AppHandle) {
    if let (Some(saver), Some(lib), Some(player)) = (
        app.try_state::<player_commands::SessionSaver>(),
        app.try_state::<Library>(),
        app.try_state::<Player>(),
    ) {
        saver.save(&lib, &player);
    }
}
