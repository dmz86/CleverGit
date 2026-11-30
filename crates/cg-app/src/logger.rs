use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;

struct CleverGitLogger {
    file: Option<Mutex<File>>,
    debug_enabled: bool,
}

static LOGGER: OnceLock<CleverGitLogger> = OnceLock::new();

pub(crate) fn log_file_path() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("clevergit")
        .join("clevergit.log")
}

fn open_rotated_log_file() -> Option<File> {
    let path = log_file_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(meta) = fs::metadata(&path)
        && meta.len() >= MAX_LOG_BYTES
    {
        let backup = path.with_extension("log.1");
        let _ = fs::rename(&path, backup);
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()
}

impl log::Log for CleverGitLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        if self.debug_enabled {
            metadata.level() <= log::Level::Debug
        } else {
            metadata.level() <= log::Level::Info
        }
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let target = record.target();
        // Suppress noisy per-glyph font/shader spam unless explicitly debugging
        if !self.debug_enabled
            && record.level() >= log::Level::Info
            && (target.starts_with("sctk") || target.starts_with("calloop"))
        {
            return;
        }
        let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
        let line = format!(
            "[{ts}] [{:<5}] [{}] {}\n",
            record.level(),
            target,
            record.args()
        );
        let _ = std::io::stderr().write_all(line.as_bytes());
        if let Some(ref mutex) = self.file
            && let Ok(mut guard) = mutex.lock()
        {
            let _ = guard.write_all(line.as_bytes());
            let _ = guard.flush();
        }
    }

    fn flush(&self) {
        let _ = std::io::stderr().flush();
        if let Some(ref mutex) = self.file
            && let Ok(mut guard) = mutex.lock()
        {
            let _ = guard.flush();
        }
    }
}

pub(crate) fn init() {
    let debug_enabled = std::env::var("CLEVERGIT_DEBUG")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
        || std::env::var("RUST_LOG")
            .map(|v| v.to_ascii_lowercase().contains("debug"))
            .unwrap_or(false);

    let logger = LOGGER.get_or_init(|| CleverGitLogger {
        file: open_rotated_log_file().map(Mutex::new),
        debug_enabled,
    });
    let max_lvl = if debug_enabled {
        log::LevelFilter::Debug
    } else {
        log::LevelFilter::Info
    };
    if log::set_logger(logger).is_ok() {
        log::set_max_level(max_lvl);
    }

    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let thread_name = thread.name().unwrap_or("unnamed");
        let loc = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "<unknown>".to_string());
        let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "Box<dyn Any>".to_string()
        };
        log::error!("PANIC on thread '{thread_name}' at {loc}: {payload}");
        prev_hook(info);
    }));
}

pub(crate) fn configure_display_backend(native_options: &mut eframe::NativeOptions) {
    #[cfg(target_os = "linux")]
    {
        let force_wayland = std::env::var("CLEVERGIT_WAYLAND")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        if !force_wayland && std::env::var_os("DISPLAY").is_some() {
            log::info!("Selecting X11/XWayland backend (vsync=false) for multi-viewport stability");
            native_options.event_loop_builder = Some(Box::new(|builder| {
                winit::platform::x11::EventLoopBuilderExtX11::with_x11(builder);
            }));
        } else {
            log::info!("Using Wayland backend (vsync=false)");
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = native_options;
    }
}
