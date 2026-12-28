use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf, sync::Mutex};
use tauri::{AppHandle, LogicalSize, Manager, PhysicalPosition, Theme, WebviewWindow, WindowEvent};

#[derive(Clone, Serialize, Deserialize)]
struct Placement {
    x: i32,
    y: i32,
    width: f64,
    height: f64,
    maximized: bool,
}

/// 在 Windows 11 上为无标题栏但保留系统骨架的窗口启用系统级 DWM 圆角（DWMWCP_ROUND = 2）。
/// 结合 tao 原生保留的 WS_CAPTION / WM_NCCALCSIZE 框架，保留阴影、四边缩放、最小化/最大化动画与 Aero Snap。
pub fn apply_native_frame(window: &WebviewWindow) {
    if let Ok(hwnd) = window.hwnd() {
        #[link(name = "dwmapi")]
        extern "system" {
            fn DwmSetWindowAttribute(
                hwnd: *mut std::ffi::c_void,
                dw_attribute: u32,
                pv_attribute: *const std::ffi::c_void,
                cb_attribute: u32,
            ) -> i32;
        }
        const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
        const DWMWCP_ROUND: u32 = 2;
        unsafe {
            let preference: u32 = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd.0 as *mut std::ffi::c_void,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &preference as *const u32 as *const std::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
            );
        }
    }
}

pub fn theme(app: &AppHandle, value: &str) {
    if let Some(window) = app.get_webview_window("main") {
        let theme = match value {
            "system" => None,
            "light" => Some(Theme::Light),
            _ => Some(Theme::Dark),
        };
        let _ = window.set_theme(theme);
    }
}

/// 校验保存的窗口左上角坐标是否落在指定显示器工作区内。
/// 允许负向容差，兼容 Windows 不可见缩放边框（WS_SIZEBOX）贴靠显示器左/顶边时产生的负坐标偏移。
fn fits_work_area(
    saved_x: i32,
    saved_y: i32,
    area_x: i32,
    area_y: i32,
    area_width: u32,
    area_height: u32,
    scale_factor: f64,
) -> bool {
    let inset = (16.0 * scale_factor.max(1.0)).ceil() as i64;
    let x = i64::from(saved_x) - i64::from(area_x);
    let y = i64::from(saved_y) - i64::from(area_y);
    x >= -inset
        && y >= -inset
        && x + 80 < i64::from(area_width)
        && y + 48 < i64::from(area_height)
}

fn normal_bounds(window: &WebviewWindow) -> Option<Placement> {
    let pos = window.outer_position().ok()?;
    let size = window
        .inner_size()
        .ok()?
        .to_logical::<f64>(window.scale_factor().ok()?);
    Some(Placement {
        x: pos.x,
        y: pos.y,
        width: size.width,
        height: size.height,
        maximized: false,
    })
}

pub fn install(window: WebviewWindow, path: PathBuf) {
    let saved = fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Placement>(&bytes).ok());
    let mut normal = normal_bounds(&window);
    if let Some(saved) = saved.filter(|s| {
        s.width.is_finite() && s.height.is_finite() && s.width >= 1.0 && s.height >= 1.0
    }) {
        if let Some(area) = window
            .available_monitors()
            .unwrap_or_default()
            .into_iter()
            .find(|m| {
                let a = m.work_area();
                fits_work_area(
                    saved.x,
                    saved.y,
                    a.position.x,
                    a.position.y,
                    a.size.width,
                    a.size.height,
                    m.scale_factor(),
                )
            })
        {
            let limit = area.work_area().size.to_logical::<f64>(area.scale_factor());
            let _ = window.set_position(PhysicalPosition::new(saved.x, saved.y));
            let _ = window.set_size(LogicalSize::new(
                saved.width.min(limit.width),
                saved.height.min(limit.height),
            ));
            normal = normal_bounds(&window);
            if saved.maximized {
                let _ = window.maximize();
            }
        }
    }
    let placement = Mutex::new(normal);
    let handle = window.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
            if matches!(handle.is_maximized(), Ok(false))
                && matches!(handle.is_minimized(), Ok(false))
            {
                if let (Some(bounds), Ok(mut state)) = (normal_bounds(&handle), placement.lock()) {
                    *state = Some(bounds);
                }
            }
        }
        WindowEvent::CloseRequested { .. } => {
            if let Some(mut saved) = placement.lock().ok().and_then(|s| s.clone()) {
                saved.maximized = handle.is_maximized().unwrap_or(false);
                if let Ok(bytes) = serde_json::to_vec(&saved) {
                    let pending = path.with_extension("pending");
                    if fs::write(&pending, bytes).is_ok() {
                        let _ = fs::rename(pending, &path);
                    }
                }
            }
        }
        _ => {}
    });
}

#[cfg(test)]
mod tests {
    use super::fits_work_area;

    #[test]
    fn fits_work_area_allows_snapped_negative_frame_inset() {
        // 贴靠左边缘时，Windows 不可见缩放边框会导致外框 X 约为 -7px ~ -8px
        assert!(fits_work_area(-8, 0, 0, 0, 1920, 1040, 1.0));
        // 高分屏（200% DPI）下不可见边框偏移可达 -16px ~ -24px
        assert!(fits_work_area(-24, -4, 0, 0, 3840, 2080, 2.0));
        // 完全超出显示器左/右边界时应拒绝恢复
        assert!(!fits_work_area(-100, 0, 0, 0, 1920, 1040, 1.0));
        assert!(!fits_work_area(1900, 0, 0, 0, 1920, 1040, 1.0));
    }
}
