use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use tauri::{
  menu::{Menu, MenuItem, PredefinedMenuItem},
  tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
  Emitter, Manager, WindowEvent,
};

// Хранит настройку «сворачивать в трей при закрытии окна». По умолчанию включено.
struct CloseToTray(Mutex<bool>);

// ── Папка музыки ─────────────────────────────────────────────
// Все аудиофайлы лежат в <Музыка>/DEMusic/Tracks, обложки — в Covers.
// Пользователь может кидать файлы прямо в папку — приложение их подхватывает.

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MusicDirInfo {
  base: String,
  tracks: String,
  covers: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ScannedFile {
  file_name: String,
  path: String,
  size: u64,
  modified: u64,
}

const AUDIO_EXTS: [&str; 10] = [
  "mp3", "wav", "ogg", "oga", "m4a", "flac", "aac", "opus", "wma", "webm",
];

fn music_root(app: &tauri::AppHandle) -> Result<PathBuf, String> {
  let base = app
    .path()
    .audio_dir()
    .or_else(|_| app.path().home_dir().map(|h| h.join("Music")))
    .map_err(|e| e.to_string())?;
  Ok(base.join("DEMusic"))
}

fn ensure_dirs(app: &tauri::AppHandle) -> Result<(PathBuf, PathBuf, PathBuf), String> {
  let root = music_root(app)?;
  let tracks = root.join("Tracks");
  let covers = root.join("Covers");
  fs::create_dir_all(&tracks).map_err(|e| e.to_string())?;
  fs::create_dir_all(&covers).map_err(|e| e.to_string())?;
  Ok((root, tracks, covers))
}

#[tauri::command]
fn get_music_dir(app: tauri::AppHandle) -> Result<MusicDirInfo, String> {
  let (root, tracks, covers) = ensure_dirs(&app)?;
  Ok(MusicDirInfo {
    base: root.to_string_lossy().into_owned(),
    tracks: tracks.to_string_lossy().into_owned(),
    covers: covers.to_string_lossy().into_owned(),
  })
}

#[tauri::command]
fn open_music_folder(app: tauri::AppHandle) -> Result<(), String> {
  let (root, _, _) = ensure_dirs(&app)?;
  #[cfg(target_os = "windows")]
  {
    Command::new("explorer")
      .arg(&root)
      .spawn()
      .map_err(|e| e.to_string())?;
  }
  #[cfg(target_os = "macos")]
  {
    Command::new("open")
      .arg(&root)
      .spawn()
      .map_err(|e| e.to_string())?;
  }
  #[cfg(all(unix, not(target_os = "macos")))]
  {
    Command::new("xdg-open")
      .arg(&root)
      .spawn()
      .map_err(|e| e.to_string())?;
  }
  Ok(())
}

#[tauri::command]
fn scan_music_folder(app: tauri::AppHandle) -> Result<Vec<ScannedFile>, String> {
  let (_, tracks_dir, _) = ensure_dirs(&app)?;
  let mut out = Vec::new();
  for entry in fs::read_dir(&tracks_dir).map_err(|e| e.to_string())?.flatten() {
    let path = entry.path();
    if !path.is_file() {
      continue;
    }
    let ext = path
      .extension()
      .and_then(|s| s.to_str())
      .unwrap_or("")
      .to_lowercase();
    if !AUDIO_EXTS.contains(&ext.as_str()) {
      continue;
    }
    let md = entry.metadata().map_err(|e| e.to_string())?;
    let modified = md
      .modified()
      .ok()
      .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
      .map(|d| d.as_millis() as u64)
      .unwrap_or(0);
    out.push(ScannedFile {
      file_name: entry.file_name().to_string_lossy().into_owned(),
      path: path.to_string_lossy().into_owned(),
      size: md.len(),
      modified,
    });
  }
  out.sort_by(|a, b| b.modified.cmp(&a.modified));
  Ok(out)
}

// «name.mp3» → «name (1).mp3», если такой файл уже есть в целевой папке.
fn unique_path(dir: &Path, file_name: &str) -> PathBuf {
  let target = dir.join(file_name);
  if !target.exists() {
    return target;
  }
  let p = Path::new(file_name);
  let stem = p
    .file_stem()
    .map(|s| s.to_string_lossy().into_owned())
    .unwrap_or_else(|| "file".into());
  let ext = p
    .extension()
    .map(|s| format!(".{}", s.to_string_lossy()))
    .unwrap_or_default();
  for i in 1..1000 {
    let candidate = dir.join(format!("{} ({}){}", stem, i, ext));
    if !candidate.exists() {
      return candidate;
    }
  }
  target
}

fn copy_into(dir: &Path, source_path: &str) -> Result<String, String> {
  let src = Path::new(source_path);
  if !src.is_file() {
    return Err("Файл не найден".into());
  }
  // Файл уже лежит в нужной папке — копировать не нужно.
  if src.parent() == Some(dir) {
    return Ok(src.to_string_lossy().into_owned());
  }
  let name = src
    .file_name()
    .ok_or_else(|| "Некорректное имя файла".to_string())?
    .to_string_lossy()
    .into_owned();
  let target = unique_path(dir, &name);
  fs::copy(src, &target).map_err(|e| e.to_string())?;
  Ok(target.to_string_lossy().into_owned())
}

#[tauri::command]
fn import_audio(app: tauri::AppHandle, source_path: String) -> Result<String, String> {
  let (_, tracks_dir, _) = ensure_dirs(&app)?;
  copy_into(&tracks_dir, &source_path)
}

#[tauri::command]
fn read_audio_file(app: tauri::AppHandle, path: String) -> Result<Vec<u8>, String> {
  let (_, tracks_dir, _) = ensure_dirs(&app)?;
  let target = Path::new(&path);
  if !target.starts_with(&tracks_dir) {
    return Err("Читать можно только аудиофайлы из папки DEMusic/Tracks".into());
  }
  if !target.is_file() {
    return Err("Аудиофайл не найден".into());
  }
  let ext = target
    .extension()
    .and_then(|s| s.to_str())
    .unwrap_or("")
    .to_lowercase();
  if !AUDIO_EXTS.contains(&ext.as_str()) {
    return Err("Неподдерживаемый аудиофайл".into());
  }
  fs::read(target).map_err(|e| e.to_string())
}

#[tauri::command]
fn import_cover(app: tauri::AppHandle, source_path: String) -> Result<String, String> {
  let (_, _, covers_dir) = ensure_dirs(&app)?;
  copy_into(&covers_dir, &source_path)
}

// Удаляет файл только внутри папки DEMusic — чужие файлы не трогаем.
#[tauri::command]
fn delete_library_file(app: tauri::AppHandle, path: String) -> Result<bool, String> {
  let (root, _, _) = ensure_dirs(&app)?;
  let target = Path::new(&path);
  if !target.starts_with(&root) {
    return Err("Удалять можно только файлы из папки DEMusic".into());
  }
  if target.is_file() {
    fs::remove_file(target).map_err(|e| e.to_string())?;
    return Ok(true);
  }
  Ok(false)
}

#[tauri::command]
fn open_external(url: String) -> Result<(), String> {
  if !(url.starts_with("https://") || url.starts_with("http://")) {
    return Err("Разрешены только безопасные веб-ссылки".into());
  }
  #[cfg(target_os = "windows")]
  {
    Command::new("rundll32")
      .args(["url.dll,FileProtocolHandler", &url])
      .spawn()
      .map_err(|e| e.to_string())?;
  }
  #[cfg(target_os = "macos")]
  {
    Command::new("open").arg(&url).spawn().map_err(|e| e.to_string())?;
  }
  #[cfg(all(unix, not(target_os = "macos")))]
  {
    Command::new("xdg-open").arg(&url).spawn().map_err(|e| e.to_string())?;
  }
  Ok(())
}

// Фронтенд сообщает, закрывать приложение полностью или сворачивать в трей.
#[tauri::command]
fn set_close_to_tray(state: tauri::State<CloseToTray>, value: bool) {
  *state.0.lock().unwrap() = value;
}

#[tauri::command]
fn set_autostart(app: tauri::AppHandle, value: bool) -> Result<(), String> {
  use tauri_plugin_autostart::ManagerExt;
  let manager = app.autolaunch();
  if value {
    manager.enable().map_err(|e| e.to_string())
  } else {
    manager.disable().map_err(|e| e.to_string())
  }
}

#[tauri::command]
fn get_autostart(app: tauri::AppHandle) -> Result<bool, String> {
  use tauri_plugin_autostart::ManagerExt;
  app.autolaunch().is_enabled().map_err(|e| e.to_string())
}

// Показать и сфокусировать главное окно (из трея или при повторном запуске).
fn show_main(app: &tauri::AppHandle) {
  if let Some(window) = app.get_webview_window("main") {
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
  }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
  tauri::Builder::default()
    .plugin(tauri_plugin_autostart::init(
      tauri_plugin_autostart::MacosLauncher::LaunchAgent,
      Some(vec!["--minimized"]),
    ))
    .plugin(
      tauri_plugin_global_shortcut::Builder::new()
        .with_handler(|app, shortcut, event| {
          use tauri_plugin_global_shortcut::{Code, Shortcut, ShortcutState};
          if event.state() != ShortcutState::Pressed {
            return;
          }
          let ev = if *shortcut == Shortcut::new(None, Code::MediaPlayPause) {
            "tray-playpause"
          } else if *shortcut == Shortcut::new(None, Code::MediaTrackNext) {
            "tray-next"
          } else if *shortcut == Shortcut::new(None, Code::MediaTrackPrevious) {
            "tray-prev"
          } else {
            return;
          };
          let _ = app.emit(ev, ());
        })
        .build(),
    )
    .plugin(tauri_plugin_dialog::init())
    .manage(CloseToTray(Mutex::new(true)))
    .invoke_handler(tauri::generate_handler![
      open_external,
      set_close_to_tray,
      set_autostart,
      get_autostart,
      get_music_dir,
      open_music_folder,
      scan_music_folder,
      import_audio,
      read_audio_file,
      import_cover,
      delete_library_file
    ])
    .setup(|app| {
      // ── Меню трея ─────────────────────────────────────────────
      let show = MenuItem::with_id(app, "show", "Показать DEMusic", true, None::<&str>)?;
      let prev = MenuItem::with_id(app, "prev", "⏮  Предыдущий", true, None::<&str>)?;
      let playpause =
        MenuItem::with_id(app, "playpause", "⏯  Пауза / Продолжить", true, None::<&str>)?;
      let next = MenuItem::with_id(app, "next", "⏭  Следующий", true, None::<&str>)?;
      let quit = MenuItem::with_id(app, "quit", "Выход", true, None::<&str>)?;
      let sep1 = PredefinedMenuItem::separator(app)?;
      let sep2 = PredefinedMenuItem::separator(app)?;
      let menu = Menu::with_items(
        app,
        &[&show, &sep1, &prev, &playpause, &next, &sep2, &quit],
      )?;

      TrayIconBuilder::with_id("main-tray")
        .icon(app.default_window_icon().unwrap().clone())
        .tooltip("DEMusic")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
          "show" => show_main(app),
          "quit" => app.exit(0),
          "prev" => {
            let _ = app.emit("tray-prev", ());
          }
          "playpause" => {
            let _ = app.emit("tray-playpause", ());
          }
          "next" => {
            let _ = app.emit("tray-next", ());
          }
          _ => {}
        })
        .on_tray_icon_event(|tray, event| {
          if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
          } = event
          {
            show_main(tray.app_handle());
          }
        })
        .build(app)?;

      // ── Глобальные медиаклавиши (⏯ ⏭ ⏮) ──────────────────────
      {
        use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Shortcut};
        let gs = app.global_shortcut();
        let _ = gs.register(Shortcut::new(None, Code::MediaPlayPause));
        let _ = gs.register(Shortcut::new(None, Code::MediaTrackNext));
        let _ = gs.register(Shortcut::new(None, Code::MediaTrackPrevious));
      }

      // Запуск в свёрнутом виде (автозапуск при входе в Windows).
      if std::env::args().any(|a| a == "--minimized") {
        if let Some(window) = app.get_webview_window("main") {
          let _ = window.hide();
        }
      }
      Ok(())
    })
    .on_window_event(|window, event| {
      if let WindowEvent::CloseRequested { api, .. } = event {
        if window.label() == "main" {
          let hide = *window.state::<CloseToTray>().0.lock().unwrap();
          if hide {
            api.prevent_close();
            let _ = window.hide();
          }
        }
      }
    })
    .run(tauri::generate_context!())
    .expect("error while running DEMusic");
}
