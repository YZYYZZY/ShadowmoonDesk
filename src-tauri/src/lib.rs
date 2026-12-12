/* Shadowmoon Desk · Rust 后端
 *
 * v0.1 只做一件事：**一个格子映射一个真实文件夹**。
 * 所以这一层只有四个动作——读目录、取图标、打开、记住位置。
 *
 * 底线（设计文档第 1 节）：不接管资源管理器、文件始终是普通文件。
 * 这里的每一行都只是「读」，除了打开文件，不改任何东西。
 */

use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tauri::Manager;
use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, DrawIconEx, HICON, DI_NORMAL};

/* ================= 目录读取 ================= */

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct FsEntry {
    name: String,
    path: String,
    is_dir: bool,
    size: u64,
    /// 修改时间（Unix 秒），0 表示取不到
    modified: u64,
    ext: String,
}

/// 读一层目录。不递归——格子只显示直接子项。
#[tauri::command]
fn folder_read(folder: String) -> Result<Vec<FsEntry>, String> {
    let dir = Path::new(&folder);
    let iter = fs::read_dir(dir).map_err(|e| format!("读不到目录：{e}"))?;

    let mut items: Vec<FsEntry> = Vec::new();
    for entry in iter.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        // 跳过隐藏项（.git、desktop.ini 这些不该出现在格子里）
        if name.starts_with('.') || name.eq_ignore_ascii_case("desktop.ini") {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let ext = path
            .extension()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default();

        items.push(FsEntry {
            name,
            path: path.to_string_lossy().to_string(),
            is_dir: meta.is_dir(),
            size: meta.len(),
            modified,
            ext,
        });
    }

    // 目录在前，再按名称（忽略大小写）
    items.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(items)
}

/* ================= 图标 =================
 * 文件图标只能问 Shell 要：SHGetFileInfoW 给 HICON，
 * 再画到 32 位 DIB 上取 RGBA（和 Dock 用的是同一套链路）。
 * 缓存按「扩展名」而不是按路径——同一类文件图标完全一样。
 */

static ICON_CACHE: std::sync::Mutex<Option<std::collections::HashMap<String, Option<String>>>> =
    std::sync::Mutex::new(None);

fn rasterize_icon(icon: HICON, size: i32) -> Option<Vec<u8>> {
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
    };

    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    unsafe {
        let hdc = CreateCompatibleDC(None);
        if hdc.is_invalid() {
            return None;
        }
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let hbmp = CreateDIBSection(Some(hdc), &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let old = SelectObject(hdc, HGDIOBJ(hbmp.0));

        if DrawIconEx(hdc, 0, 0, icon, size, size, 0, None, DI_NORMAL).is_err() {
            let _ = SelectObject(hdc, old);
            let _ = DeleteObject(HGDIOBJ(hbmp.0));
            let _ = DeleteDC(hdc);
            return None;
        }

        let count = (size * size) as usize;
        let src = std::slice::from_raw_parts(bits as *const u8, count * 4);
        let mut out = Vec::with_capacity(count * 4);
        let mut any_alpha = false;
        for i in 0..count {
            let (b, g, r, a) = (src[i * 4], src[i * 4 + 1], src[i * 4 + 2], src[i * 4 + 3]);
            if a != 0 {
                any_alpha = true;
            }
            out.extend_from_slice(&[r, g, b, a]);
        }

        let _ = SelectObject(hdc, old);
        let _ = DeleteObject(HGDIOBJ(hbmp.0));
        let _ = DeleteDC(hdc);

        if !any_alpha {
            for px in out.chunks_exact_mut(4) {
                px[3] = 255;
            }
        }
        Some(out)
    }
}

fn encode_png(rgba: &[u8], size: u32) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut buf, size, size);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }
    Some(buf)
}

/// 取一个路径的系统图标，返回 data URL。失败返回 None（前端回退到首字母色块）。
fn icon_of(path: &str, size: i32) -> Option<String> {
    use base64::Engine;

    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let mut info = SHFILEINFOW::default();
    let flags = SHGFI_ICON | SHGFI_LARGEICON;
    let ok = unsafe {
        SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            flags,
        )
    };
    if ok == 0 || info.hIcon.is_invalid() {
        return None;
    }

    let rgba = rasterize_icon(info.hIcon, size);
    unsafe {
        let _ = DestroyIcon(info.hIcon);
    }
    let png_bytes = encode_png(&rgba?, size as u32)?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(png_bytes);
    Some(format!("data:image/png;base64,{b64}"))
}

/// 按「目录 / 扩展名」缓存图标，避免每个文件都问一次 Shell。
#[tauri::command]
fn icon_for(path: String, is_dir: bool, ext: String) -> Option<String> {
    let key = if is_dir {
        "@dir".to_string()
    } else if ext.is_empty() {
        "@file".to_string()
    } else {
        format!("@{ext}")
    };

    let mut guard = match ICON_CACHE.lock() {
        Ok(g) => g,
        Err(e) => e.into_inner(),
    };
    let cache = guard.get_or_insert_with(std::collections::HashMap::new);
    if let Some(hit) = cache.get(&key) {
        return hit.clone();
    }

    // 用真实路径问 Shell；纯扩展名拿不到图标时才回退
    let value = icon_of(&path, 64);
    cache.insert(key, value.clone());
    value
}

/* ================= 打开 ================= */

#[tauri::command]
fn shell_open(path: String) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let op = windows::core::w!("open");
    let result = unsafe {
        ShellExecuteW(
            None,
            op,
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW 返回值 > 32 才算成功
    if result.0 as isize <= 32 {
        Err("打不开这个文件".into())
    } else {
        Ok(())
    }
}

/* ================= 格子配置 ================= */

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase", default)]
struct DeskSettings {
    /// 映射的真实文件夹
    folder: String,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Default for DeskSettings {
    fn default() -> Self {
        Self {
            folder: default_desktop(),
            x: 120.0,
            y: 120.0,
            w: 340.0,
            h: 300.0,
        }
    }
}

/// 桌面目录：优先 `%USERPROFILE%\Desktop`，不存在则退回用户目录。
fn default_desktop() -> String {
    let Ok(profile) = std::env::var("USERPROFILE") else {
        return String::new();
    };
    let desktop = PathBuf::from(&profile).join("Desktop");
    if desktop.exists() {
        desktop.to_string_lossy().to_string()
    } else {
        profile
    }
}

fn settings_path() -> PathBuf {
    if let Ok(dir) = std::env::var("SHADOWMOON_DATA_DIR") {
        return PathBuf::from(dir).join("desk.json");
    }
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".into());
    PathBuf::from(base).join("Shadowmoon").join("desk.json")
}

#[tauri::command]
fn desk_get() -> DeskSettings {
    let Ok(text) = fs::read_to_string(settings_path()) else {
        return DeskSettings::default();
    };
    serde_json::from_str::<DeskSettings>(text.trim_start_matches('\u{feff}')).unwrap_or_default()
}

#[tauri::command]
fn desk_save(s: DeskSettings) -> Result<DeskSettings, String> {
    let normalized = DeskSettings {
        folder: s.folder,
        x: s.x.max(-10_000.0),
        y: s.y.max(-10_000.0),
        w: s.w.clamp(220.0, 2000.0),
        h: s.h.clamp(160.0, 2000.0),
    };
    let path = settings_path();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(&normalized).map_err(|e| e.to_string())?;
    fs::write(path, text).map_err(|e| e.to_string())?;
    Ok(normalized)
}

/* ================= 共享偏好 ================= */

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(default)]
struct Prefs {
    theme: String,
    locale: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Self { theme: "dark".into(), locale: "zh".into() }
    }
}

fn prefs_path() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".into());
    PathBuf::from(base).join("Shadowmoon").join("prefs.json")
}

#[tauri::command]
fn prefs_get() -> Option<Prefs> {
    let text = fs::read_to_string(prefs_path()).ok()?;
    serde_json::from_str::<Prefs>(text.trim_start_matches('\u{feff}')).ok()
}

#[tauri::command]
fn prefs_set(prefs: Prefs) -> Result<(), String> {
    let normalized = Prefs {
        theme: match prefs.theme.as_str() {
            "light" | "system" => prefs.theme.clone(),
            _ => "dark".into(),
        },
        locale: if prefs.locale == "en" { "en".into() } else { "zh".into() },
    };
    let path = prefs_path();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(&normalized).map_err(|e| e.to_string())?;
    fs::write(path, text).map_err(|e| e.to_string())
}

/* ================= 入口 ================= */

/* ---------------- 年度整活契约 ---------------- */
// 状态存在 %LOCALAPPDATA%\Shadowmoon\covenant.json，15 个应用共用一份。
// crate 零依赖，这里用一个 view 结构补上 serde 序列化。

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CovenantView {
    launches: u32,
    answered: bool,
    accepted: bool,
    never_ask: bool,
    should_ask: bool,
    first_seen: String,
}

impl From<shadowmoon_covenant::Covenant> for CovenantView {
    fn from(c: shadowmoon_covenant::Covenant) -> Self {
        Self {
            launches: c.launches,
            answered: c.answered,
            accepted: c.accepted,
            never_ask: c.never_ask,
            should_ask: c.should_ask(),
            first_seen: c.first_seen,
        }
    }
}

#[tauri::command]
fn covenant_launch() -> CovenantView {
    shadowmoon_covenant::bump_launch().into()
}

#[tauri::command]
fn covenant_answer(accepted: bool, never: bool) -> CovenantView {
    shadowmoon_covenant::answer(accepted, never).into()
}

/// 主动开始拖动（无边框窗口唯一的移动方式）。
#[tauri::command]
fn win_start_drag(window: tauri::Window) -> Result<(), String> {
    window.start_dragging().map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let window = app.get_webview_window("main").ok_or("找不到主窗口")?;

            // 恢复上次的位置与尺寸
            let s = desk_get();
            let _ = window.set_size(tauri::LogicalSize::new(s.w, s.h));
            let _ = window.set_position(tauri::LogicalPosition::new(s.x, s.y));

            let client = shadowmoon_bus::Client::new("desk", "Desk", &["desk"]);
            std::thread::spawn(move || {
                let _ = client.hello();
                let _ = client.publish("desk.ready", serde_json::json!({ "v": 1 }));
            });
            Ok(())
        })

        .invoke_handler(tauri::generate_handler![
            win_start_drag,
            folder_read,
            icon_for,
            shell_open,
            desk_get,
            desk_save,
            prefs_get,
            prefs_set,
            covenant_launch,
            covenant_answer
        
        ])
        .run(tauri::generate_context!())
        .expect("error while running Shadowmoon Desk");
}

/* ================= 单元测试 ================= */

#[cfg(test)]
mod tests {
    use super::*;

    /// 串行锁：SHADOWMOON_DATA_DIR 是进程级环境变量
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn temp_dir(tag: &str) -> (std::sync::MutexGuard<'static, ()>, PathBuf) {
        let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(".test-tmp")
            .join(format!("{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        std::env::set_var("SHADOWMOON_DATA_DIR", &dir);
        (guard, dir)
    }

    #[test]
    fn folder_read_lists_dirs_first() {
        let (_g, dir) = temp_dir("list");
        fs::write(dir.join("a.txt"), b"x").unwrap();
        fs::write(dir.join("b.png"), b"y").unwrap();
        fs::create_dir_all(dir.join("sub")).unwrap();

        let list = folder_read(dir.to_string_lossy().to_string()).unwrap();
        assert_eq!(list.len(), 3);
        assert!(list[0].is_dir, "目录必须排第一");
        assert_eq!(list[0].name, "sub");
        // 其余按名字
        assert_eq!(list[1].name, "a.txt");
        assert_eq!(list[2].name, "b.png");
        assert_eq!(list[1].ext, "txt");
        assert_eq!(list[1].size, 1);
    }

    #[test]
    fn folder_read_skips_hidden_and_desktop_ini() {
        let (_g, dir) = temp_dir("skip");
        fs::write(dir.join(".hidden"), b"x").unwrap();
        fs::write(dir.join("desktop.ini"), b"x").unwrap();
        fs::write(dir.join("keep.txt"), b"x").unwrap();

        let list = folder_read(dir.to_string_lossy().to_string()).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "keep.txt");
    }

    #[test]
    fn folder_read_errors_on_missing_dir() {
        let missing = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("definitely-not-here-xyz");
        assert!(folder_read(missing.to_string_lossy().to_string()).is_err());
    }

    #[test]
    fn settings_roundtrip_and_clamp() {
        let (_g, _dir) = temp_dir("settings");
        let saved = desk_save(DeskSettings {
            folder: "C:\\Windows".into(),
            x: 50.0,
            y: 60.0,
            w: 10.0,   // 低于下限，应被夹到 220
            h: 9999.0, // 高于上限，应被夹到 2000
        })
        .unwrap();
        assert_eq!(saved.w, 220.0);
        assert_eq!(saved.h, 2000.0);

        let back = desk_get();
        assert_eq!(back.folder, "C:\\Windows");
        assert_eq!(back.x, 50.0);
    }

    #[test]
    fn shell_open_missing_file_reports_error() {
        let missing = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("nope-xyz.txt");
        assert!(shell_open(missing.to_string_lossy().to_string()).is_err());
    }
}
