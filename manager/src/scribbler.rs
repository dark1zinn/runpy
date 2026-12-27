//! # Scribbler — Structured Logging for Runpy
//!
//! A simple, environment-aware logging service with beautiful formatted output.
//!
//! ## Environment Variables
//!
//! - `ENVIRONMENT`: When set to `"development"`, enables maximum verbosity (bypass mode)
//! - `LOG`: Controls log level when not in development mode:
//!   - `"0"` or `"off"`: Logging disabled
//!   - `"1"` or `"error"`: Errors only
//!   - `"2"` or `"warning"`: Errors and warnings
//!   - `"3"` or `"info"`: Errors, warnings, and info (default)
//!   - `"4"` or `"debug"`: Include debug messages
//!   - `"5"` or `"verbose"`: Maximum verbosity
//!
//! ## Usage
//!
//! ```no_run
//! # fn demo(manager: &runpy::Manager) {
//! let log = manager.logger();
//! log.info("Worker started");
//! log.debug("Connection established");
//! log.error("Failed to connect");
//! # }
//! ```

use jiff::ZonedDateTime;
use std::env;
use std::fmt;
use std::io::Write;

/// Current local wall-clock time as `HH:MM:SS.mmm`.
fn timestamp() -> impl fmt::Display {
    ZonedDateTime::now().strftime("%H:%M:%S%.3f")
}

/// Write one diagnostic line to stderr.
///
/// Logging is best effort: a closed or broken stderr must not panic (as
/// `eprintln!` would) or recursively log, so write errors are ignored. The
/// line is written under the stderr lock so concurrent lines do not
/// interleave.
fn write_line(line: fmt::Arguments<'_>) {
    let mut stderr = std::io::stderr().lock();
    let _ = stderr
        .write_fmt(line)
        .and_then(|()| stderr.write_all(b"\n"));
}

// ── ANSI Color Codes ───────────────────────────────────────────────────

const RESET: &str = "\x1b[0m";
const BOLD: &str = "\x1b[1m";
const DIM: &str = "\x1b[2m";

const RED: &str = "\x1b[31m";
const YELLOW: &str = "\x1b[33m";
const GREEN: &str = "\x1b[32m";
const BLUE: &str = "\x1b[34m";
const CYAN: &str = "\x1b[36m";
const MAGENTA: &str = "\x1b[35m";

// ── Log Levels ─────────────────────────────────────────────────────────

/// Log severity, ordered from most restrictive to most verbose.
///
/// A configured level displays itself and every lower numeric severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    /// Disable all logger output.
    Off = 0,
    /// Failures that require attention.
    Error = 1,
    /// Recoverable or diagnostic concerns.
    Warning = 2,
    /// Normal operational information and success output.
    Info = 3,
    /// Development diagnostics.
    Debug = 4,
    /// Highest-detail trace output.
    Verbose = 5,
}

impl LogLevel {
    /// Parse a log level from an environment variable value.
    fn from_env(value: &str) -> Self {
        match value.to_lowercase().as_str() {
            "0" | "off" | "none" | "false" => LogLevel::Off,
            "1" | "error" | "err" => LogLevel::Error,
            "2" | "warning" | "warn" => LogLevel::Warning,
            "3" | "info" | "true" => LogLevel::Info,
            "4" | "debug" => LogLevel::Debug,
            "5" | "verbose" | "trace" | "all" => LogLevel::Verbose,
            _ => LogLevel::Info, // Default
        }
    }

    /// Get the display prefix for this level.
    fn prefix(&self) -> &'static str {
        match self {
            LogLevel::Off => "",
            LogLevel::Error => "ERROR",
            LogLevel::Warning => "WARN ",
            LogLevel::Info => "INFO ",
            LogLevel::Debug => "DEBUG",
            LogLevel::Verbose => "TRACE",
        }
    }

    /// Get the color code for this level.
    fn color(&self) -> &'static str {
        match self {
            LogLevel::Off => "",
            LogLevel::Error => RED,
            LogLevel::Warning => YELLOW,
            LogLevel::Info => GREEN,
            LogLevel::Debug => BLUE,
            LogLevel::Verbose => MAGENTA,
        }
    }
}

// ── Scribbler ──────────────────────────────────────────────────────────

/// Environment-configured logger shared by a [`crate::Manager`].
///
/// Output goes to stderr. `ENVIRONMENT=development|dev` enables
/// [`LogLevel::Verbose`]; otherwise `LOG` selects `0`–`5` or a named level and
/// defaults to `info`. Presence of `NO_COLOR` disables ANSI colors.
///
/// ```no_run
/// # fn demo(manager: &runpy::Manager) {
/// let logger = manager.logger();
/// logger.info_with("Startup", "manager created");
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct Scribbler {
    /// Maximum log level to display
    level: LogLevel,
    /// Whether we're in development mode (bypass)
    is_dev: bool,
    /// Whether to use colors (disabled if NO_COLOR is set)
    use_colors: bool,
}

impl Scribbler {
    /// Create a Scribbler from the process environment for a Manager.
    pub(crate) fn new() -> Self {
        let environment = env::var("ENVIRONMENT").unwrap_or_default();
        let is_dev = environment.eq_ignore_ascii_case("development")
            || environment.eq_ignore_ascii_case("dev");

        // In development mode, always use maximum verbosity
        let level = if is_dev {
            LogLevel::Verbose
        } else {
            let log_var = env::var("LOG").unwrap_or_else(|_| "info".to_string());
            LogLevel::from_env(&log_var)
        };

        // Respect NO_COLOR convention
        let use_colors = env::var("NO_COLOR").is_err();

        Self {
            level,
            is_dev,
            use_colors,
        }
    }

    #[cfg(test)]
    /// Create a Scribbler with a specific log level for internal tests.
    pub(crate) fn with_level(level: LogLevel) -> Self {
        Self {
            level,
            is_dev: false,
            use_colors: env::var("NO_COLOR").is_err(),
        }
    }

    /// Check if a given level should be logged.
    #[inline]
    fn should_log(&self, level: LogLevel) -> bool {
        level <= self.level
    }

    /// Format and print a log message.
    fn log(&self, level: LogLevel, component: Option<&str>, message: &str) {
        if !self.should_log(level) {
            return;
        }

        let timestamp = timestamp();
        let prefix = level.prefix();

        if self.use_colors {
            let color = level.color();
            let component_str = component
                .map(|c| format!("{CYAN}{}{RESET} ", c))
                .unwrap_or_default();

            write_line(format_args!(
                "{DIM}{}{RESET} {BOLD}{}{}{RESET} {component_str}{}",
                timestamp, color, prefix, message
            ));
        } else {
            let component_str = component.map(|c| format!("[{}] ", c)).unwrap_or_default();
            write_line(format_args!(
                "{} {} {}{}",
                timestamp, prefix, component_str, message
            ));
        }
    }

    // ── Public API ─────────────────────────────────────────────────────

    /// Log an untagged error unless logging is off.
    ///
    /// ```no_run
    /// # fn demo(manager: &runpy::Manager) {
    /// manager.logger().error("worker launch failed");
    /// # }
    /// ```
    pub fn error(&self, message: &str) {
        self.log(LogLevel::Error, None, message);
    }

    /// Log an error with a component tag.
    ///
    /// ```no_run
    /// # fn demo(manager: &runpy::Manager) {
    /// manager.logger().error_with("Worker", "launch failed");
    /// # }
    /// ```
    pub fn error_with(&self, component: &str, message: &str) {
        self.log(LogLevel::Error, Some(component), message);
    }

    /// Log an untagged warning when warning output is enabled.
    ///
    /// ```no_run
    /// # fn demo(manager: &runpy::Manager) {
    /// manager.logger().warning("worker stderr was non-empty");
    /// # }
    /// ```
    pub fn warning(&self, message: &str) {
        self.log(LogLevel::Warning, None, message);
    }

    /// Log a warning with a component tag.
    ///
    /// ```no_run
    /// # fn demo(manager: &runpy::Manager) {
    /// manager.logger().warning_with("Watchdog", "worker exited");
    /// # }
    /// ```
    pub fn warning_with(&self, component: &str, message: &str) {
        self.log(LogLevel::Warning, Some(component), message);
    }

    /// Log untagged operational information when info output is enabled.
    ///
    /// ```no_run
    /// # fn demo(manager: &runpy::Manager) {
    /// manager.logger().info("worker connected");
    /// # }
    /// ```
    pub fn info(&self, message: &str) {
        self.log(LogLevel::Info, None, message);
    }

    /// Log operational information with a component tag.
    ///
    /// ```no_run
    /// # fn demo(manager: &runpy::Manager) {
    /// manager.logger().info_with("Protocol", "worker ready");
    /// # }
    /// ```
    pub fn info_with(&self, component: &str, message: &str) {
        self.log(LogLevel::Info, Some(component), message);
    }

    /// Log untagged diagnostics when debug or verbose output is enabled.
    ///
    /// ```no_run
    /// # fn demo(manager: &runpy::Manager) {
    /// manager.logger().debug("indexed worker scripts");
    /// # }
    /// ```
    pub fn debug(&self, message: &str) {
        self.log(LogLevel::Debug, None, message);
    }

    /// Log diagnostics with a component tag.
    ///
    /// ```no_run
    /// # fn demo(manager: &runpy::Manager) {
    /// manager.logger().debug_with("Integrity", "check complete");
    /// # }
    /// ```
    pub fn debug_with(&self, component: &str, message: &str) {
        self.log(LogLevel::Debug, Some(component), message);
    }

    /// Log untagged trace detail only when verbose output is enabled.
    ///
    /// ```no_run
    /// # fn demo(manager: &runpy::Manager) {
    /// manager.logger().verbose("received envelope");
    /// # }
    /// ```
    pub fn verbose(&self, message: &str) {
        self.log(LogLevel::Verbose, None, message);
    }

    /// Log trace detail with a component tag.
    ///
    /// ```no_run
    /// # fn demo(manager: &runpy::Manager) {
    /// manager.logger().verbose_with("Protocol", "frame decoded");
    /// # }
    /// ```
    pub fn verbose_with(&self, component: &str, message: &str) {
        self.log(LogLevel::Verbose, Some(component), message);
    }

    // ── Convenience methods for common patterns ────────────────────────

    /// Log a visually emphasized success message at info level.
    ///
    /// ```no_run
    /// # fn demo(manager: &runpy::Manager) {
    /// manager.logger().success("worker spawned");
    /// # }
    /// ```
    pub fn success(&self, message: &str) {
        if self.should_log(LogLevel::Info) {
            let timestamp = timestamp();
            if self.use_colors {
                write_line(format_args!(
                    "{DIM}{}{RESET} {BOLD}{GREEN}  ✓  {RESET} {}",
                    timestamp, message
                ));
            } else {
                write_line(format_args!("{} [OK] {}", timestamp, message));
            }
        }
    }

    /// Log a numbered progress step at info level.
    ///
    /// ```no_run
    /// # fn demo(manager: &runpy::Manager) {
    /// manager.logger().step(2, "starting workers");
    /// # }
    /// ```
    pub fn step(&self, step: u32, message: &str) {
        if self.should_log(LogLevel::Info) {
            let timestamp = timestamp();
            if self.use_colors {
                write_line(format_args!(
                    "{DIM}{}{RESET} {BOLD}{CYAN}[{:>2}]{RESET} {}",
                    timestamp, step, message
                ));
            } else {
                write_line(format_args!("{} [{:>2}] {}", timestamp, step, message));
            }
        }
    }

    /// Log a visual separator when info output is enabled.
    ///
    /// ```no_run
    /// # fn demo(manager: &runpy::Manager) {
    /// manager.logger().separator();
    /// # }
    /// ```
    pub fn separator(&self) {
        if self.should_log(LogLevel::Info) {
            if self.use_colors {
                write_line(format_args!(
                    "{DIM}────────────────────────────────────────{RESET}"
                ));
            } else {
                write_line(format_args!("----------------------------------------"));
            }
        }
    }

    // ── State inspection ───────────────────────────────────────────────

    /// Return whether `ENVIRONMENT` selected development mode.
    ///
    /// Development mode bypasses `LOG` and enables verbose output.
    pub fn is_development(&self) -> bool {
        self.is_dev
    }

    /// Return the maximum visible severity selected at construction.
    pub fn level(&self) -> LogLevel {
        self.level
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Child half of [`logging_survives_a_closed_stderr`]: logs every kind of
    /// line into a stderr whose reader is gone.
    #[test]
    #[ignore = "run only as a subprocess of logging_survives_a_closed_stderr"]
    fn closed_stderr_child() {
        if std::env::var_os("RUNPY_CLOSED_STDERR_CHILD").is_none() {
            return;
        }
        let log = Scribbler::with_level(LogLevel::Verbose);
        for _ in 0..1000 {
            log.error("error");
            log.info_with("Component", "info");
            log.success("success");
            log.step(1, "step");
            log.separator();
        }
    }

    #[test]
    fn logging_survives_a_closed_stderr() {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "scribbler::tests::closed_stderr_child",
                "--ignored",
                "--nocapture",
            ])
            .env("RUNPY_CLOSED_STDERR_CHILD", "1")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        // Close the read end so every write to the child's stderr fails.
        drop(child.stderr.take());
        assert!(child.wait().unwrap().success(), "logging panicked");
    }

    #[test]
    fn log_level_ordering() {
        assert!(LogLevel::Error < LogLevel::Warning);
        assert!(LogLevel::Warning < LogLevel::Info);
        assert!(LogLevel::Info < LogLevel::Debug);
        assert!(LogLevel::Debug < LogLevel::Verbose);
    }

    #[test]
    fn log_level_from_env_numeric() {
        assert_eq!(LogLevel::from_env("0"), LogLevel::Off);
        assert_eq!(LogLevel::from_env("1"), LogLevel::Error);
        assert_eq!(LogLevel::from_env("2"), LogLevel::Warning);
        assert_eq!(LogLevel::from_env("3"), LogLevel::Info);
        assert_eq!(LogLevel::from_env("4"), LogLevel::Debug);
        assert_eq!(LogLevel::from_env("5"), LogLevel::Verbose);
    }

    #[test]
    fn log_level_from_env_string() {
        assert_eq!(LogLevel::from_env("off"), LogLevel::Off);
        assert_eq!(LogLevel::from_env("error"), LogLevel::Error);
        assert_eq!(LogLevel::from_env("warning"), LogLevel::Warning);
        assert_eq!(LogLevel::from_env("info"), LogLevel::Info);
        assert_eq!(LogLevel::from_env("debug"), LogLevel::Debug);
        assert_eq!(LogLevel::from_env("verbose"), LogLevel::Verbose);
    }

    #[test]
    fn log_level_from_env_case_insensitive() {
        assert_eq!(LogLevel::from_env("ERROR"), LogLevel::Error);
        assert_eq!(LogLevel::from_env("Warning"), LogLevel::Warning);
        assert_eq!(LogLevel::from_env("INFO"), LogLevel::Info);
    }

    #[test]
    fn log_level_from_env_aliases() {
        assert_eq!(LogLevel::from_env("err"), LogLevel::Error);
        assert_eq!(LogLevel::from_env("warn"), LogLevel::Warning);
        assert_eq!(LogLevel::from_env("trace"), LogLevel::Verbose);
        assert_eq!(LogLevel::from_env("all"), LogLevel::Verbose);
    }

    #[test]
    fn log_level_from_env_default() {
        assert_eq!(LogLevel::from_env("unknown"), LogLevel::Info);
        assert_eq!(LogLevel::from_env(""), LogLevel::Info);
    }

    #[test]
    fn scribbler_with_level() {
        let scrib = Scribbler::with_level(LogLevel::Debug);
        assert_eq!(scrib.level(), LogLevel::Debug);
        assert!(!scrib.is_development());
    }

    #[test]
    fn should_log_respects_level() {
        let scrib = Scribbler::with_level(LogLevel::Warning);
        assert!(scrib.should_log(LogLevel::Error));
        assert!(scrib.should_log(LogLevel::Warning));
        assert!(!scrib.should_log(LogLevel::Info));
        assert!(!scrib.should_log(LogLevel::Debug));
    }
}
