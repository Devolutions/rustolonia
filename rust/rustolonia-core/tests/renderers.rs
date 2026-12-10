//! The renderers: tiny-skia always, Skia with the `skia` feature where a
//! static libnskia is linked. Both draw the same view to nearly the same
//! pixels.
//!
//! Set `RUSTOLONIA_RENDERER=skia` (a list without `software`) to fail,
//! rather than skip, the Skia comparisons when Skia is not available
//! (`NSKIA_NATIVE_DIR` names a local static libnskia).

use rustolonia_core::canvas::{self, Backend};
use rustolonia_core::geom::Size;
use rustolonia_core::renderer::{self, Renderer};
use rustolonia_core::tree::{flush_effects, with_ui, NodeId};
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use rustolonia_core::{anim, controls, layout, render};
use std::rc::Rc;
use tiny_skia::Pixmap;

const NS: &str = r#"xmlns="https://github.com/avaloniaui""#;
const W: u32 = 320;
const H: u32 = 360;

/// A view that exercises every canvas call: text, solid and gradient
/// fills, rounded and dashed strokes, outer and inset shadows, opacity and a
/// rotated, clipped element.
const SCENE: &str = r##"
<StackPanel Margin="10" Spacing="8">
  <TextBlock Text="Rendered by both renderers" FontSize="18" Foreground="#202020"/>
  <Border Height="40" CornerRadius="8" BorderBrush="#3050A0" BorderThickness="2">
    <Border.Background>
      <LinearGradientBrush StartPoint="0%,0%" EndPoint="100%,0%">
        <GradientStop Offset="0" Color="#FFE08020"/>
        <GradientStop Offset="1" Color="#FF2080E0"/>
      </LinearGradientBrush>
    </Border.Background>
    <TextBlock Text="Gradient" Foreground="White" FontWeight="Bold"
               HorizontalAlignment="Center" VerticalAlignment="Center"/>
  </Border>
  <StackPanel Orientation="Horizontal" Spacing="16" Height="70">
    <Border Width="60" Height="50" Background="White" CornerRadius="6"
            BoxShadow="4 4 10 0 #80000000"/>
    <Border Width="60" Height="50" Background="#F0F0F0"
            BoxShadow="inset 0 0 8 2 #A0000000"/>
    <Ellipse Width="60" Height="60">
      <Ellipse.Fill>
        <RadialGradientBrush>
          <GradientStop Offset="0" Color="Yellow"/>
          <GradientStop Offset="1" Color="DarkGreen"/>
        </RadialGradientBrush>
      </Ellipse.Fill>
    </Ellipse>
  </StackPanel>
  <Rectangle Height="30" Stroke="Crimson" StrokeThickness="3" StrokeDashArray="4,2"/>
  <Border Height="60" Background="#405080" Opacity="0.6" ClipToBounds="True" CornerRadius="12">
    <TextBlock Text="Clipped and translucent" Foreground="White" FontSize="16"
               VerticalAlignment="Center" Margin="10,0">
      <TextBlock.RenderTransform>
        <RotateTransform Angle="-8"/>
      </TextBlock.RenderTransform>
    </TextBlock>
  </Border>
  <Button Content="A button"/>
</StackPanel>"##;

fn load(body: &str) -> NodeId {
    let text =
        format!("<Window {NS} Width=\"{W}\" Height=\"{H}\" Background=\"White\">{body}</Window>");
    with_ui(|ui| {
        rustolonia_theme_fluent::install(ui);
        let ctx = XamlContext::new(Rc::new(NoHooks));
        let window = xaml::load(ui, &ctx, &text).unwrap();
        ui.windows.push(window);
        let n = ui.node_mut(window);
        n.is_root = true;
        n.window = Some(window);
        ui.mark_subtree_style_dirty(window);
        window
    })
}

fn draw(window: NodeId, backend: Backend) -> Pixmap {
    canvas::with_backend(backend, || {
        for _ in 0..4 {
            flush_effects();
            with_ui(|ui| {
                anim::tick(ui);
                controls::reconcile(ui);
                layout::update_layout(ui, window, Size::new(W as f64, H as f64));
            });
        }
        let mut pixmap = Pixmap::new(W, H).unwrap();
        with_ui(|ui| render::render_window(ui, window, &mut pixmap, 1.0, false));
        pixmap
    })
    .unwrap()
}

/// Whether the Skia comparisons can run; panics when they must: the list
/// of renderers has no `software` to fall back to, or names no available
/// renderer.
fn skia() -> bool {
    let Some(reason) = Renderer::SkiaCpu.unavailable_reason() else {
        return true;
    };
    let required = renderer::renderers().map_or(true, |l| !l.contains(&Renderer::Software));
    if required {
        panic!("Skia is required but not available: {reason}");
    }
    eprintln!("skipping the Skia comparison: {reason}");
    false
}

fn save(name: &str, p: &Pixmap) {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("renderers");
    let _ = std::fs::create_dir_all(&dir);
    let _ = p.save_png(dir.join(name));
}

/// The share of pixels whose channels differ by more than `tolerance`.
fn differing(a: &Pixmap, b: &Pixmap, tolerance: u8) -> f64 {
    let n = a
        .data()
        .chunks_exact(4)
        .zip(b.data().chunks_exact(4))
        .filter(|(x, y)| x.iter().zip(*y).any(|(p, q)| p.abs_diff(*q) > tolerance))
        .count();
    n as f64 / (a.width() * a.height()) as f64
}

#[test]
fn the_list_draws_pixmaps_with_its_first_cpu_renderer() {
    let Ok(list) = renderer::renderers() else {
        return;
    };
    let cpu = list
        .iter()
        .find(|r| !r.is_gpu())
        .or(list.first())
        .copied()
        .unwrap();
    let expected = if cpu == Renderer::Software {
        Backend::Software
    } else {
        Backend::Skia
    };
    assert_eq!(canvas::backend(), expected, "{list:?}");
    for r in list {
        assert!(r.is_available(), "{r} is listed but unavailable");
    }
}

#[test]
fn skia_is_refused_where_it_is_not_available() {
    let outside = canvas::backend();
    let skia = canvas::with_backend(Backend::Skia, canvas::backend);
    if Renderer::SkiaCpu.is_available() {
        assert_eq!(skia, Ok(Backend::Skia));
    } else {
        assert!(!skia.unwrap_err().is_empty());
    }
    assert_eq!(
        canvas::with_backend(Backend::Software, canvas::backend),
        Ok(Backend::Software)
    );
    assert_eq!(
        canvas::backend(),
        outside,
        "the override ends with the call"
    );
}

#[test]
fn skia_draws_what_tiny_skia_draws() {
    if !skia() {
        return;
    }
    let w = load(SCENE);
    let software = draw(w, Backend::Software);
    let skia = draw(w, Backend::Skia);
    save("software.png", &software);
    save("skia.png", &skia);
    assert_ne!(software.data(), skia.data(), "Skia rendered the view");
    // Anti-aliasing, gradient dithering, blur and glyph rasterization differ
    // slightly between the two; the shapes and colors do not.
    let off = differing(&software, &skia, 64);
    assert!(off < 0.02, "{:.2}% of the pixels differ", off * 100.0);
    let near = differing(&software, &skia, 8);
    assert!(
        near < 0.15,
        "{:.2}% of the pixels differ slightly",
        near * 100.0
    );
}

#[test]
fn both_honour_rounded_clips_and_shadows() {
    // ClipToBounds clips an element's own drawing, its shadow included, so
    // the clip is on an inner border.
    let w = load(
        r##"<Border Width="100" Height="100" CornerRadius="50" Background="White"
                   BoxShadow="0 0 0 10 Red">
              <Border CornerRadius="50" ClipToBounds="True">
                <Rectangle Fill="Blue" Width="100" Height="100"/>
              </Border>
            </Border>"##,
    );
    let mut backends = vec![Backend::Software];
    if skia() {
        backends.push(Backend::Skia);
    }
    for backend in backends {
        let p = draw(w, backend);
        save(&format!("clip-{backend:?}.png"), &p);
        let px = |x, y| {
            let c = p.pixel(x, y).unwrap().demultiply();
            (c.red(), c.green(), c.blue())
        };
        // (W/2, H/2) is the center of the disc.
        let (cx, cy) = (W / 2, H / 2);
        assert_eq!(px(cx, cy), (0, 0, 255), "{backend:?}: blue inside");
        // The corner of the box is outside the rounded clip and the
        // shadow (rounded too): white page.
        assert_eq!(px(cx - 48, cy - 48), (255, 255, 255), "{backend:?}: corner");
        // The spread shadow rings the disc, outside it.
        assert_eq!(px(cx + 55, cy), (255, 0, 0), "{backend:?}: red shadow ring");
    }
}

/// The ink of a drawing on white: the summed darkness of its pixels.
fn ink(p: &Pixmap) -> f64 {
    p.pixels()
        .iter()
        .map(|c| 255.0 * 3.0 - (c.red() as f64 + c.green() as f64 + c.blue() as f64))
        .sum()
}

#[test]
fn both_draw_fonts_at_the_same_weight() {
    if !skia() {
        return;
    }
    // A family with a face per weight (Segoe UI) and a variable font
    // (Bahnschrift: Skia sets its weight axis as cosmic-text does). Skia's
    // anti-aliasing is lighter on thin strokes, so the inks only roughly
    // match; another face or instance would not.
    for family in ["Segoe UI, Inter", "Bahnschrift, Inter"] {
        let mut inks = Vec::new();
        for weight in ["Light", "Bold"] {
            let window = load(&format!(
                r##"<StackPanel Margin="10">
  <TextBlock Text="Font weight" FontSize="28" Foreground="Black"
             FontFamily="{family}" FontWeight="{weight}"/>
</StackPanel>"##
            ));
            let tiny = draw(window, Backend::Software);
            let skia = draw(window, Backend::Skia);
            let name = family.split(',').next().unwrap().replace(' ', "");
            save(&format!("weight-{name}-{weight}-tiny.png"), &tiny);
            save(&format!("weight-{name}-{weight}-skia.png"), &skia);
            let (t, s) = (ink(&tiny), ink(&skia));
            assert!(t > 0.0, "{family} {weight}: no text drawn");
            // Skia rasterizes glyphs with CoreText on macOS, darker than
            // cosmic-text's (128% for Helvetica Neue Light).
            let darkest = if cfg!(target_os = "macos") { 1.4 } else { 1.1 };
            assert!(
                (0.75..darkest).contains(&(s / t)),
                "{family} {weight}: Skia's ink is {:.0}% of tiny-skia's",
                s / t * 100.0
            );
            inks.push((t, s));
        }
        let ((tl, sl), (tb, sb)) = (inks[0], inks[1]);
        // Bold is heavier than Light where the family has both.
        assert_eq!(tb > tl * 1.1, sb > sl * 1.1, "{family}: {inks:?}");
    }
}
