use crate::commands::AppState;
use std::sync::atomic::Ordering;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::window::{Color, Effect, EffectsBuilder};
use tauri::{AppHandle, Manager, Theme, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

/// Apply native Windows 11 Acrylic frosted glass backdrop + matching light/dark window chrome,
/// keeping the translucent Acrylic active even when the window loses focus.
pub fn apply_window_glass(win: &WebviewWindow, theme: &str) {
    let (native_theme, tint) = if theme == "white" {
        (Theme::Light, Color(244, 248, 252, 120))
    } else {
        (Theme::Dark, Color(10, 10, 14, 44))
    };
    let _ = win.set_theme(Some(native_theme));
    let _ = win.set_effects(
        EffectsBuilder::new()
            .effect(Effect::Acrylic)
            .color(tint)
            .build(),
    );
    #[cfg(target_os = "windows")]
    win_glass::keep_backdrop_active_when_unfocused(win);
}

#[cfg(target_os = "windows")]
mod win_glass {
    use std::ffi::c_void;
    use tauri::WebviewWindow;

    const WM_NCDESTROY: u32 = 0x0082;
    const WM_NCACTIVATE: u32 = 0x0086;
    const SUBCLASS_ID: usize = 0xDE7D_0C01;

    type SubclassProc = unsafe extern "system" fn(
        hwnd: *mut c_void,
        msg: u32,
        wparam: usize,
        lparam: isize,
        id_subclass: usize,
        ref_data: usize,
    ) -> isize;

    #[link(name = "comctl32")]
    extern "system" {
        fn SetWindowSubclass(
            hwnd: *mut c_void,
            pfn_subclass: SubclassProc,
            id_subclass: usize,
            ref_data: usize,
        ) -> i32;
        fn RemoveWindowSubclass(
            hwnd: *mut c_void,
            pfn_subclass: SubclassProc,
            id_subclass: usize,
        ) -> i32;
        fn DefSubclassProc(
            hwnd: *mut c_void,
            msg: u32,
            wparam: usize,
            lparam: isize,
        ) -> isize;
    }

    #[link(name = "user32")]
    extern "system" {
        fn DefWindowProcW(hwnd: *mut c_void, msg: u32, wparam: usize, lparam: isize) -> isize;
        fn IsIconic(hwnd: *mut c_void) -> i32;
    }

    unsafe extern "system" fn keep_acrylic_active_proc(
        hwnd: *mut c_void,
        msg: u32,
        wparam: usize,
        lparam: isize,
        id_subclass: usize,
        _ref_data: usize,
    ) -> isize {
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(hwnd, keep_acrylic_active_proc, id_subclass);
            return DefSubclassProc(hwnd, msg, wparam, lparam);
        }
        if msg == WM_NCACTIVATE && wparam == 0 && IsIconic(hwnd) == 0 {
            // Let tao/wry handle normal focus tracking (WindowEvent::Focused(false)),
            // then immediately keep DWM's WFACTIVEFRAME flag set so Windows 11 Acrylic
            // stays frosted & translucent instead of dropping to a solid opaque fallback!
            let res = DefSubclassProc(hwnd, msg, wparam, lparam);
            DefWindowProcW(hwnd, WM_NCACTIVATE, 1, 0);
            return res;
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }

    pub fn keep_backdrop_active_when_unfocused(win: &WebviewWindow) {
        if let Ok(hwnd) = win.hwnd() {
            let raw = hwnd.0 as *mut c_void;
            unsafe {
                SetWindowSubclass(raw, keep_acrylic_active_proc, SUBCLASS_ID, 0);
                if IsIconic(raw) == 0 {
                    DefWindowProcW(raw, WM_NCACTIVATE, 1, 0);
                }
            }
        }
    }
}

pub fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let show_i = MenuItem::with_id(app, "show", "Open Ranway", true, None::<&str>)?;
    let stop_all_i = MenuItem::with_id(app, "stop_all", "Stop All Running Services", true, None::<&str>)?;
    let quit_i = MenuItem::with_id(app, "quit", "Quit Ranway (Stop All)", true, None::<&str>)?;

    let menu = Menu::with_items(app, &[&show_i, &stop_all_i, &quit_i])?;

    let mut builder = TrayIconBuilder::with_id("devdock-tray")
        .menu(&menu)
        .tooltip("Ranway — Local Project Orchestrator")
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => {
                show_or_recreate_main_window(app);
            }
            "stop_all" => {
                let state = app.state::<AppState>();
                let engine = state.engine.clone();
                tauri::async_runtime::spawn(async move {
                    engine.stop_all().await;
                });
            }
            "quit" => {
                let app_handle = app.clone();
                let state = app.state::<AppState>();
                let engine = state.engine.clone();
                tauri::async_runtime::spawn(async move {
                    engine.shutdown().await;
                    app_handle.exit(0);
                });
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
                show_or_recreate_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    builder.build(app)?;
    Ok(())
}

/// Show existing window or recreate WebView2 window after Tray Hibernation (< 150ms cold wake).
pub fn show_or_recreate_main_window(app: &AppHandle) {
    let state = app.state::<AppState>();
    state.ui_active.store(true, Ordering::Relaxed);

    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        return;
    }

    let settings = state.engine.get_settings().unwrap_or_default();

    if let Ok(win) = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("Ranway")
        .inner_size(1340.0, 860.0)
        .min_inner_size(960.0, 640.0)
        .decorations(false)
        .transparent(true)
        .shadow(true)
        .center()
        .resizable(true)
        .build()
    {
        apply_window_glass(&win, &settings.theme);
        let _ = win.set_focus();
    }
}
