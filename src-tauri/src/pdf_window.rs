//! The detached PDF window, e.g. for a second screen. It loads `pdf.html`; the PDF and the jumps
//! travel over a BroadcastChannel between the two pages (`frontend/ui/src/pdf-window`), this
//! module only opens, focuses and closes the window and remembers where it was.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Monitor, PhysicalPosition, Position,
    WebviewUrl, WebviewWindow, WebviewWindowBuilder, Window, WindowEvent,
};

use crate::CmdResult;

/// Label prefix, also in `capabilities/pdf-window.json`. Every opening gets its own label: a
/// window that is still closing would block a fixed one.
const PREFIX: &str = "pdf-";
const EVENT_CLOSED: &str = "pdf-window-closed";
const DEFAULT_SIZE: (f64, f64) = (900.0, 1100.0);
const MIN_SIZE: (f64, f64) = (320.0, 320.0);

/// Place on the desktop and inner size (logical pixels).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Bounds {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Bounds {
    /// Whether the title bar can be grabbed on one of the screens.
    fn reachable(&self, screens: &[Bounds]) -> bool {
        let grip = (self.x + self.width / 2.0, self.y + 10.0);
        screens.iter().any(|s| s.contains(grip))
    }

    fn contains(&self, (x, y): (f64, f64)) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }

    /// Default size, centred on a screen.
    fn centred(screen: &Bounds) -> Self {
        let width = DEFAULT_SIZE.0.min(screen.width * 0.9);
        let height = DEFAULT_SIZE.1.min(screen.height * 0.9);
        Self {
            x: screen.x + (screen.width - width) / 2.0,
            y: screen.y + (screen.height - height) / 2.0,
            width,
            height,
        }
    }
}

/// Pointer position as the page reports it (`screenX`, `screenY`).
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct ScreenPoint {
    x: f64,
    y: f64,
}

/// Coordinates that are continuous over all screens: logical on macOS, physical elsewhere.
fn desktop_point(p: PhysicalPosition<i32>, scale: f64) -> (f64, f64) {
    let f = if cfg!(target_os = "macos") {
        scale
    } else {
        1.0
    };
    (f64::from(p.x) / f, f64::from(p.y) / f)
}

fn desktop_position(x: f64, y: f64) -> Position {
    if cfg!(target_os = "macos") {
        LogicalPosition::new(x, y).into()
    } else {
        PhysicalPosition::new(x as i32, y as i32).into()
    }
}

fn screen_bounds(monitor: &Monitor) -> Bounds {
    let scale = monitor.scale_factor();
    let (x, y) = desktop_point(*monitor.position(), scale);
    let f = if cfg!(target_os = "macos") {
        scale
    } else {
        1.0
    };
    Bounds {
        x,
        y,
        width: f64::from(monitor.size().width) / f,
        height: f64::from(monitor.size().height) / f,
    }
}

/// Where the window goes: its last place if that is still on a screen, else another screen than
/// the main window's, else the middle of the only one.
fn place(last: Option<Bounds>, screens: &[Bounds], main: Option<Bounds>) -> Option<Bounds> {
    if let Some(last) = last.filter(|b| b.reachable(screens)) {
        return Some(last);
    }
    let screen = screens
        .iter()
        .find(|s| main.is_some_and(|m| m != **s))
        .or_else(|| screens.first())?;
    Some(Bounds::centred(screen))
}

/// Where the PDF was dropped: the size of last time, the title bar under the pointer, moved as
/// far as needed to lie completely on that screen.
fn place_at(point: (f64, f64), last: Option<Bounds>, screens: &[Bounds]) -> Option<Bounds> {
    let screen = screens.iter().find(|s| s.contains(point))?;
    let size = last.unwrap_or_else(|| Bounds::centred(screen));
    let width = size.width.min(screen.width);
    let height = size.height.min(screen.height);
    Some(Bounds {
        x: (point.0 - width / 2.0)
            .min(screen.x + screen.width - width)
            .max(screen.x),
        y: (point.1 - 14.0)
            .min(screen.y + screen.height - height)
            .max(screen.y),
        width,
        height,
    })
}

/// The pointer in the coordinates of [`desktop_point`]. The page's own screen coordinates are
/// right on macOS; elsewhere they depend on the scale of the screen the page is on.
fn drop_point(app: &AppHandle, at: ScreenPoint) -> (f64, f64) {
    if cfg!(target_os = "macos") {
        return (at.x, at.y);
    }
    app.cursor_position().map_or((at.x, at.y), |p| (p.x, p.y))
}

fn bounds_file(app: &AppHandle) -> Option<PathBuf> {
    Some(app.path().app_config_dir().ok()?.join("pdf-window.json"))
}

fn load_bounds(app: &AppHandle) -> Option<Bounds> {
    serde_json::from_str(&std::fs::read_to_string(bounds_file(app)?).ok()?).ok()
}

fn save_bounds(window: &Window) -> Option<()> {
    let scale = window.scale_factor().ok()?;
    let (x, y) = desktop_point(window.outer_position().ok()?, scale);
    let size = window.inner_size().ok()?.to_logical::<f64>(scale);
    let bounds = Bounds {
        x,
        y,
        width: size.width,
        height: size.height,
    };
    let file = bounds_file(window.app_handle())?;
    std::fs::create_dir_all(file.parent()?).ok()?;
    std::fs::write(file, serde_json::to_string(&bounds).ok()?).ok()
}

fn label(id: &str) -> CmdResult<String> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err("ungültige Kennung des PDF-Fensters".into());
    }
    Ok(format!("{PREFIX}{id}"))
}

/// Opens the window; `id` names the channel to the workspace, `at` is where the PDF was dropped
/// (none: opened with the button). Async: creating a window in a
/// synchronous command deadlocks on Windows.
#[tauri::command]
pub async fn pdf_window_open(
    app: AppHandle,
    id: String,
    title: String,
    at: Option<ScreenPoint>,
) -> CmdResult<()> {
    let err = |e: tauri::Error| e.to_string();
    let screens: Vec<Bounds> = app
        .available_monitors()
        .map_err(err)?
        .iter()
        .map(screen_bounds)
        .collect();
    let main = app
        .get_webview_window("main")
        .and_then(|w| w.current_monitor().ok().flatten())
        .map(|m| screen_bounds(&m));
    let url = WebviewUrl::App(format!("pdf.html#{id}").into());
    let window = WebviewWindowBuilder::new(&app, label(&id)?, url)
        .title(title)
        .inner_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1)
        .min_inner_size(MIN_SIZE.0, MIN_SIZE.1)
        .visible(false)
        .build()
        .map_err(err)?;
    let last = load_bounds(&app);
    let dropped = at.and_then(|at| place_at(drop_point(&app, at), last, &screens));
    if let Some(b) = dropped.or_else(|| place(last, &screens, main)) {
        // Position first: the size then counts with the scale of the right screen.
        window
            .set_position(desktop_position(b.x, b.y))
            .map_err(err)?;
        window
            .set_size(LogicalSize::new(b.width, b.height))
            .map_err(err)?;
    }
    window.show().map_err(err)?;
    window.set_focus().map_err(err)
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Action {
    Focus,
    FocusMain,
    Close,
}

#[tauri::command]
pub async fn pdf_window_action(app: AppHandle, id: String, action: Action) -> CmdResult<()> {
    let label = match action {
        Action::FocusMain => "main".to_string(),
        Action::Focus | Action::Close => label(&id)?,
    };
    // Already closed: nothing to do.
    let Some(window) = app.get_webview_window(&label) else {
        return Ok(());
    };
    match action {
        Action::Close => window.close(),
        Action::Focus | Action::FocusMain => window.set_focus(),
    }
    .map_err(|e| e.to_string())
}

fn pdf_windows(app: &AppHandle) -> Vec<WebviewWindow> {
    app.webview_windows()
        .into_iter()
        .filter(|(label, _)| label.starts_with(PREFIX))
        .map(|(_, window)| window)
        .collect()
}

/// Remembers the place, tells the workspace when the window is gone and closes it together with
/// the main window (otherwise the app would go on running with the PDF alone).
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    let app = window.app_handle();
    match (window.label().strip_prefix(PREFIX), event) {
        (Some(_), WindowEvent::CloseRequested { .. }) => {
            let _ = save_bounds(window);
        }
        (Some(id), WindowEvent::Destroyed) => {
            let _ = app.emit_to("main", EVENT_CLOSED, id);
        }
        (None, WindowEvent::Destroyed) if window.label() == "main" => {
            for pdf in pdf_windows(app) {
                let _ = pdf.close();
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: Bounds = Bounds {
        x: 0.0,
        y: 0.0,
        width: 1600.0,
        height: 1000.0,
    };
    const RIGHT: Bounds = Bounds {
        x: 1600.0,
        y: -200.0,
        width: 2560.0,
        height: 1440.0,
    };

    #[test]
    fn first_time_uses_the_other_screen() {
        let b = place(None, &[LEFT, RIGHT], Some(LEFT)).unwrap();
        assert!(b.x >= RIGHT.x && b.x + b.width <= RIGHT.x + RIGHT.width);
        assert_eq!((b.width, b.height), DEFAULT_SIZE);
        let b = place(None, &[LEFT, RIGHT], Some(RIGHT)).unwrap();
        assert!(b.x + b.width <= LEFT.width);
        // A lower screen gets a smaller window.
        assert_eq!(b.height, 900.0);
    }

    #[test]
    fn one_screen_and_no_screen() {
        let b = place(None, &[LEFT], Some(LEFT)).unwrap();
        assert!(b.reachable(&[LEFT]));
        assert_eq!(place(None, &[], None), None);
    }

    #[test]
    fn last_place_counts_only_while_its_screen_is_there() {
        let last = Bounds {
            x: 2000.0,
            y: 50.0,
            width: 800.0,
            height: 1200.0,
        };
        assert_eq!(place(Some(last), &[LEFT, RIGHT], Some(LEFT)), Some(last));
        let b = place(Some(last), &[LEFT], Some(LEFT)).unwrap();
        assert!(b.reachable(&[LEFT]) && b != last);
    }

    #[test]
    fn dropped_window_hangs_under_the_pointer() {
        let b = place_at((2500.0, 100.0), None, &[LEFT, RIGHT]).unwrap();
        assert_eq!((b.x + b.width / 2.0, b.y), (2500.0, 86.0));
        let tall = Bounds {
            x: 0.0,
            y: 0.0,
            width: 700.0,
            height: 1300.0,
        };
        let b = place_at((300.0, 100.0), Some(tall), &[LEFT, RIGHT]).unwrap();
        assert_eq!((b.x, b.y, b.width, b.height), (0.0, 0.0, 700.0, 1000.0));
        assert_eq!(place_at((-50.0, 0.0), None, &[LEFT, RIGHT]), None);
    }

    #[test]
    fn ids_become_labels() {
        assert_eq!(label("a1B2").unwrap(), "pdf-a1B2");
        for bad in ["", "a b", "../x", "a-b"] {
            assert!(label(bad).is_err(), "{bad}");
        }
    }
}
