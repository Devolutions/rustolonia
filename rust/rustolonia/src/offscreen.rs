//! Offscreen views: control trees drawn in memory, for an embedder that owns
//! the window and the event loop. Both cores serve them, so the same code
//! draws with either.
//!
//! [`App::start_offscreen`](crate::App::start_offscreen) sets the host up on
//! the calling thread, which becomes the UI thread, and returns at once: no
//! window system, lifetime or message loop. Controls built there go into
//! [`OffscreenView`]s, which draw into the caller's BGRA buffers and report the
//! rectangles that changed. Pending UI work (posted callbacks, layout, input)
//! runs when the embedder calls into a view, so nothing happens between calls.
//!
//! The .NET core draws with Avalonia's compositor and reports damage in
//! 16-pixel tiles; the Rust core draws with `rustolonia_core::offscreen` and
//! reports the pixels that changed. Mobile and browser .NET hosts return
//! `E_NOTIMPL`.

use crate::runtime::AsControl;
use crate::{Control, Result};
use rustolonia_sys as sys;

pub use sys::OffscreenRect;

/// A mouse button, for [`OffscreenView::pointer_button`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerButton {
    Left,
    Right,
    Middle,
}

/// A control drawn in memory at a size in device pixels and a scale. Use it on
/// the thread that started offscreen rendering.
pub struct OffscreenView {
    raw: sys::ComPtr<sys::IAvnOffscreenView>,
}

impl OffscreenView {
    pub(crate) fn create(
        application: &sys::ComPtr<sys::IAvnApplication>,
        content: &impl AsControl,
        width: u32,
        height: u32,
        scale: f64,
    ) -> Result<Self> {
        let raw = application.create_offscreen_view(
            &content.as_control()?,
            pixels(width)?,
            pixels(height)?,
            scale,
        )?;
        Ok(Self { raw })
    }

    /// The size in device pixels.
    pub fn pixel_size(&self) -> Result<(u32, u32)> {
        let (width, height) = self.raw.pixel_size()?;
        Ok((
            u32::try_from(width).unwrap_or(0),
            u32::try_from(height).unwrap_or(0),
        ))
    }

    /// Changes the size and the scale; the next render reports everything.
    pub fn resize(&self, width: u32, height: u32, scale: f64) -> Result<()> {
        Ok(self.raw.resize(pixels(width)?, pixels(height)?, scale)?)
    }

    /// Runs pending UI work, draws what changed into `target` (BGRA rows of
    /// `stride` bytes, which must hold the view) and returns the changed
    /// rectangles. Pixels outside them are left alone.
    pub fn render(&self, target: &mut [u8], stride: usize) -> Result<Vec<OffscreenRect>> {
        let mut rects = [OffscreenRect::default(); 64];
        let count = self.raw.render(target, stride, &mut rects)?;
        Ok(rects[..count.min(rects.len())].to_vec())
    }

    /// Draws the whole view into `target` without changing what the next
    /// [`Self::render`] reports.
    pub fn snapshot(&self, target: &mut [u8], stride: usize) -> Result<()> {
        Ok(self.raw.snapshot(target, stride)?)
    }

    /// Makes the next [`Self::render`] report the whole view, for a target that was overwritten.
    pub fn invalidate(&self) -> Result<()> {
        Ok(self.raw.invalidate()?)
    }

    pub fn pointer_move(&self, x: f64, y: f64) -> Result<()> {
        Ok(self.raw.pointer_move(x, y)?)
    }

    pub fn pointer_button(
        &self,
        x: f64,
        y: f64,
        button: PointerButton,
        pressed: bool,
    ) -> Result<()> {
        let button = match button {
            PointerButton::Left => 0,
            PointerButton::Right => 1,
            PointerButton::Middle => 2,
        };
        Ok(self.raw.pointer_button(x, y, button, pressed)?)
    }

    pub fn pointer_leave(&self) -> Result<()> {
        Ok(self.raw.pointer_leave()?)
    }

    /// The name of the innermost named element at (`x`, `y`), skipping names
    /// given inside control templates.
    pub fn hit_test(&self, x: f64, y: f64) -> Result<Option<String>> {
        Ok(self.raw.hit_test(x, y)?)
    }

    /// The element named `name`, outside control templates. Cast it to its
    /// type with [`Control::cast`].
    pub fn find(&self, name: &str) -> Result<Option<Control>> {
        let name: Vec<u16> = name.encode_utf16().collect();
        Ok(self.raw.find_control(&name)?.map(|raw| Control { raw }))
    }

    /// Focuses `control`, or clears the focus.
    pub fn focus(&self, control: Option<&impl AsControl>) -> Result<()> {
        let control = control.map(|control| control.as_control()).transpose()?;
        Ok(self.raw.focus(control.as_ref())?)
    }

    /// Runs pending UI work and lays the view out, without drawing.
    pub fn update(&self) -> Result<()> {
        Ok(self.raw.update()?)
    }
}

impl Drop for OffscreenView {
    fn drop(&mut self) {
        // Detaches the content; failing here only means the host already let go.
        let _ = self.raw.close();
    }
}

fn pixels(length: u32) -> Result<i32> {
    i32::try_from(length).map_err(|_| sys::Error(sys::E_INVALIDARG).into())
}
