use super::chrome;
use iced::window;
use iced::{Size, Task};
use rustyard_core::paths::Paths;
use rustyard_core::receipts::write_atomic;
use serde_json::{Value, json};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowPlace {
    pub normal_size: Size,
    pub corner_px: Option<(i32, i32)>,
    pub maximized: bool,
}

fn file(paths: &Paths) -> PathBuf {
    paths.data.join("window.json")
}

impl WindowPlace {
    pub fn load(paths: &Paths) -> Option<WindowPlace> {
        WindowPlace::read(&serde_json::from_slice(&std::fs::read(file(paths)).ok()?).ok()?)
    }

    pub fn save(self, paths: &Paths) {
        let _ = write_atomic(&file(paths), self.write().to_string().as_bytes());
    }

    fn read(saved: &Value) -> Option<WindowPlace> {
        let least = chrome::MIN_SIZE;
        let side = |key: &str, least: f32| {
            let side = saved[key].as_f64()? as f32;
            (side.is_finite() && side >= 1.0).then_some(side.max(least))
        };
        let corner = |key: &str| i32::try_from(saved[key].as_i64()?).ok();
        Some(WindowPlace {
            normal_size: Size::new(side("width", least.width)?, side("height", least.height)?),
            corner_px: corner("x").zip(corner("y")),
            maximized: saved["maximized"].as_bool().unwrap_or(false),
        })
    }

    fn write(self) -> Value {
        let mut saved = json!({
            "width": self.normal_size.width,
            "height": self.normal_size.height,
            "maximized": self.maximized,
        });
        if let Some((x, y)) = self.corner_px {
            saved["x"] = x.into();
            saved["y"] = y.into();
        }
        saved
    }
}

#[cfg(not(windows))]
pub fn current(before: Option<WindowPlace>) -> Task<WindowPlace> {
    window::latest().and_then(move |id| {
        window::size(id).then(move |size| {
            window::is_maximized(id).map(move |maximized| WindowPlace {
                normal_size: match before {
                    Some(before) if maximized => before.normal_size,
                    None if maximized => chrome::SIZE,
                    _ => size,
                },
                corner_px: None,
                maximized,
            })
        })
    })
}

#[cfg(windows)]
pub fn current(before: Option<WindowPlace>) -> Task<WindowPlace> {
    window::latest().and_then(move |id| {
        window::run(id, move |w| {
            desktop::read(w).or(before).unwrap_or(WindowPlace {
                normal_size: chrome::SIZE,
                corner_px: None,
                maximized: false,
            })
        })
    })
}

#[cfg(not(windows))]
pub fn restore<T: Send + 'static>(_: Option<WindowPlace>) -> Task<T> {
    Task::none()
}

#[cfg(windows)]
pub fn restore<T: Send + 'static>(saved: Option<WindowPlace>) -> Task<T> {
    window::latest().and_then(move |id| {
        let maximize = match saved {
            Some(place) if place.maximized => window::maximize(id, true),
            _ => Task::none(),
        };
        window::run(id, move |w| desktop::place(w, saved))
            .discard()
            .chain(window::set_mode(id, window::Mode::Windowed))
            .chain(maximize)
    })
}

#[cfg(windows)]
mod desktop {
    use super::{WindowPlace, chrome};
    use iced::Size;
    use iced::window::Window;
    use iced::window::raw_window_handle::RawWindowHandle;
    use windows::Win32::Foundation::{HWND, POINT, RECT};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, MonitorFromWindow,
    };
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowPlacement, SW_SHOWMAXIMIZED, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, WINDOWPLACEMENT,
        WPF_RESTORETOMAXIMIZED,
    };

    fn hwnd(window: &dyn Window) -> Option<HWND> {
        match window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut _)),
            _ => None,
        }
    }

    struct Screen {
        whole: RECT,
        free: RECT,
        scale: f32,
    }

    fn screen(monitor: HMONITOR) -> Option<Screen> {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (mut dpi, mut same) = (0, 0);
        unsafe {
            GetMonitorInfoW(monitor, &mut info).ok().ok()?;
            GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same).ok()?;
        }
        Some(Screen {
            whole: info.rcMonitor,
            free: info.rcWork,
            scale: dpi as f32 / 96.0,
        })
    }

    pub fn read(window: &dyn Window) -> Option<WindowPlace> {
        let hwnd = hwnd(window)?;
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        unsafe { GetWindowPlacement(hwnd, &mut placement) }.ok()?;
        let screen = screen(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) })?;
        let normal = placement.rcNormalPosition;
        let show = placement.showCmd == SW_SHOWMAXIMIZED.0 as u32;
        Some(WindowPlace {
            normal_size: Size::new(
                (normal.right - normal.left) as f32 / screen.scale,
                (normal.bottom - normal.top) as f32 / screen.scale,
            ),
            // EXTERNAL: Windows gives this position without the space a taskbar takes at the left or top.
            corner_px: Some((
                normal.left + screen.free.left - screen.whole.left,
                normal.top + screen.free.top - screen.whole.top,
            )),
            maximized: show || placement.flags.contains(WPF_RESTORETOMAXIMIZED),
        })
    }

    pub fn place(window: &dyn Window, saved: Option<WindowPlace>) {
        let Some(hwnd) = hwnd(window) else { return };
        let corner = saved.and_then(|s| s.corner_px);
        let monitor = match corner {
            Some((x, y)) => unsafe { MonitorFromPoint(POINT { x: x + 1, y: y + 1 }, MONITOR_DEFAULTTONEAREST) },
            None => unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) },
        };
        let Some(screen) = screen(monitor) else { return };
        let size = saved.map_or(chrome::SIZE, |s| s.normal_size);
        let to = fit(size, screen.scale, corner, screen.free);
        let flags = SWP_NOACTIVATE | SWP_NOZORDER;
        unsafe {
            // EXTERNAL: moving to a screen with another scale makes Windows resize the window, so the size goes last.
            let _ = SetWindowPos(hwnd, None, to.left, to.top, 0, 0, flags | SWP_NOSIZE);
            let _ = SetWindowPos(
                hwnd,
                None,
                to.left,
                to.top,
                to.right - to.left,
                to.bottom - to.top,
                flags,
            );
        }
    }

    fn fit(size: Size, scale: f32, corner: Option<(i32, i32)>, free: RECT) -> RECT {
        let (wide, high) = (free.right - free.left, free.bottom - free.top);
        let width = ((size.width * scale).round() as i32).min(wide);
        let height = ((size.height * scale).round() as i32).min(high);
        let (x, y) = corner.unwrap_or((free.left + (wide - width) / 2, free.top + (high - height) / 2));
        let left = x.clamp(free.left, free.right - width);
        let top = y.clamp(free.top, free.bottom - height);
        RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        const TASKBAR_BELOW: RECT = RECT {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1356,
        };

        fn sides(r: RECT) -> [i32; 4] {
            [r.left, r.top, r.right, r.bottom]
        }

        #[test]
        fn a_window_too_tall_for_the_screen_ends_at_the_taskbar() {
            assert_eq!(
                sides(fit(chrome::SIZE, 1.75, None, TASKBAR_BELOW)),
                [247, 0, 2312, 1356]
            );
        }

        #[test]
        fn a_window_that_fits_opens_where_it_was() {
            let to = fit(Size::new(900.0, 600.0), 1.0, Some((300, 200)), TASKBAR_BELOW);
            assert_eq!(sides(to), [300, 200, 1200, 800]);
        }

        #[test]
        fn a_window_partly_off_the_screen_comes_back_whole() {
            let size = Size::new(900.0, 600.0);
            let low = fit(size, 1.0, Some((300, 1000)), TASKBAR_BELOW);
            assert_eq!(sides(low), [300, 756, 1200, 1356]);
            let left = fit(size, 1.0, Some((-1500, 200)), TASKBAR_BELOW);
            assert_eq!(sides(left), [0, 200, 900, 800]);
        }

        #[test]
        fn a_window_stays_on_a_screen_left_of_the_main_one() {
            let left_screen = RECT {
                left: -1920,
                top: 40,
                right: 0,
                bottom: 1080,
            };
            let to = fit(Size::new(900.0, 600.0), 1.0, Some((-1800, 0)), left_screen);
            assert_eq!(sides(to), [-1800, 40, -900, 640]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_place_reads_back() {
        for corner_px in [None, Some((-1800, 40))] {
            let place = WindowPlace {
                normal_size: Size::new(1000.5, 700.0),
                corner_px,
                maximized: corner_px.is_some(),
            };
            assert_eq!(WindowPlace::read(&place.write()), Some(place));
        }
    }

    #[test]
    fn a_damaged_file_opens_the_usual_window() {
        for bad in [
            "null",
            "[]",
            "{}",
            r#"{"width":-5,"height":700}"#,
            r#"{"width":"wide","height":700}"#,
        ] {
            assert_eq!(WindowPlace::read(&serde_json::from_str(bad).unwrap()), None, "{bad}");
        }
    }

    #[test]
    fn a_saved_window_is_never_smaller_than_the_smallest() {
        let place = WindowPlace::read(&json!({ "width": 10, "height": 10 })).unwrap();
        assert_eq!(place.normal_size, chrome::MIN_SIZE);
    }
}
