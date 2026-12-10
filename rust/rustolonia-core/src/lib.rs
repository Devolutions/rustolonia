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
//! Frames are drawn by one of the renderers of [`renderer`]: tiny-skia on
//! the CPU, always built in, and with the `skia` feature Skia (NSkia) on the
//! CPU or, in windows, on the GPU through OpenGL. `RUSTOLONIA_RENDERER`, or
//! [`renderer::set_renderers`], orders them; the first available one draws.
//!
//! Frames drawn on the CPU are copied to the window. With the
//! `wgpu-present` feature (also `gpu`) they are presented through a wgpu
//! swapchain (Direct3D 12, Vulkan, Metal, OpenGL or WebGPU) instead;
//! `RUSTOLONIA_SOFTWARE=1` turns that off.
//!
//! # Rendering in memory
//!
//! [`offscreen::OffscreenView`] renders a UI tree into a caller's BGRA
//! buffer and reports the rectangles that changed, with input injected by
//! the embedder. Without the default `windowing` feature the crate links no
//! winit, softbuffer, tray or system clipboard code, and views are the only
//! way to show anything.

pub mod a11y;
pub mod anim;
pub mod binding;
pub mod canvas;
pub mod controls;
pub mod data;
pub mod date;
pub mod dnd;
pub mod geom;
pub mod geometry;
#[cfg(feature = "wgpu-present")]
pub mod gpu;
pub mod input;
pub mod layout;
#[cfg(not(target_os = "emscripten"))]
pub mod offscreen;
pub mod pixel;
#[cfg(all(not(target_os = "emscripten"), feature = "windowing"))]
pub mod platform;
/// Without `windowing`: no event loop or OS windows, only offscreen views.
#[cfg(all(not(target_os = "emscripten"), not(feature = "windowing")))]
#[path = "platform_headless.rs"]
pub mod platform;
/// The browser has no winit backend: its own single-view platform.
#[cfg(target_os = "emscripten")]
#[path = "platform_web.rs"]
pub mod platform;
pub mod props;
pub mod render;
pub mod renderer;
pub mod resources;
pub mod shadow;
#[cfg(rustolonia_skia)]
pub mod skia;

// The `skia` feature's dependencies, unused where the target has no static
// libnskia (or, for glutin, without windows).
#[cfg(all(
    feature = "skia",
    not(rustolonia_skia_gpu),
    any(
        windows,
        target_os = "macos",
        all(target_os = "linux", target_env = "gnu")
    )
))]
use glutin as _;
#[cfg(all(feature = "skia", not(rustolonia_skia)))]
use rustolonia_nskia_sys as _;
pub mod style;
pub mod template;
pub mod text;
pub mod theme;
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
