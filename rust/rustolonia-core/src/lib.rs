//! A pure-Rust implementation of the Avalonia core used by Rustolonia: the
//! element tree and property system, styles and resources, AXAML loading,
//! bindings, templates, layout, text, rendering, input and the windowing
//! platform.
//!
//! # Platforms
//!
//! Windows, Linux (X11 and Wayland) and macOS run the full platform through
//! winit and softbuffer, with accessibility through AccessKit ([`a11y`]),
//! popups that do not fit their window in windows of their own, and IME
//! composition. Tray icons ([`tray`]) are shown on Windows and macOS.
//! The crate also builds for Android (the application's `android_main` hands
//! its activity to `platform::set_android_app`), iOS and the browser
//! (`wasm32-unknown-unknown`); there the clipboard stays within the
//! application and links are not opened.
//!
//! # Rendering
//!
//! Frames are drawn by tiny-skia on the CPU. With the `gpu` feature they are
//! presented through a wgpu swapchain (Direct3D 12, Vulkan, Metal, OpenGL or
//! WebGPU) instead of a CPU blit; `RUSTOLONIA_SOFTWARE=1` turns that off.

pub mod a11y;
pub mod anim;
pub mod binding;
pub mod controls;
pub mod data;
pub mod date;
pub mod dnd;
pub mod fluent;
pub mod geom;
pub mod geometry;
#[cfg(feature = "gpu")]
pub mod gpu;
pub mod input;
pub mod layout;
pub mod pixel;
#[cfg(not(target_os = "emscripten"))]
pub mod platform;
/// The browser has no winit backend: its own single-view platform.
#[cfg(target_os = "emscripten")]
#[path = "platform_web.rs"]
pub mod platform;
pub mod props;
pub mod render;
pub mod resources;
pub mod shadow;
pub mod style;
pub mod template;
pub mod text;
pub mod theme;
pub mod theme_controls;
pub mod touch;
pub mod tray;
pub mod tree;
pub mod types;
pub mod value;
pub mod window_style;
pub mod xaml;

pub use geom::{CornerRadius, Point, Rect, Size, Thickness};
pub use tree::{with_ui, NodeId, Ui};
pub use value::{Brush, Color, Value};
