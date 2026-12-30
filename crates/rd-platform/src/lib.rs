pub mod audio;
pub mod clipboard;
pub mod input_injection;
pub mod screen_capture;
pub mod wayland;

pub use audio::{AudioCapture, AudioChunk};
pub use clipboard::ClipboardService;
pub use input_injection::create_input_injector;
pub use screen_capture::create_screen_capture;

// Re-export core traits
pub use rd_core::domain::ports::{InputInjector, ScreenCapture};

pub fn check_system_permissions() -> (bool, bool) {
    #[cfg(target_os = "macos")]
    {
        #[link(name = "ApplicationServices", kind = "framework")]
        extern "C" {
            fn AXIsProcessTrusted() -> bool;
        }
        #[link(name = "CoreGraphics", kind = "framework")]
        extern "C" {
            fn CGPreflightScreenCaptureAccess() -> bool;
        }
        let screen = unsafe { CGPreflightScreenCaptureAccess() };
        let a11y = unsafe { AXIsProcessTrusted() };
        (screen, a11y)
    }
    #[cfg(not(target_os = "macos"))]
    {
        (true, true)
    }
}

pub fn open_accessibility_settings() {
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
            .spawn();
    }
}
