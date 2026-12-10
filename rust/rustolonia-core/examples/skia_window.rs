//! Opens a window drawn with Skia on the GPU, where libnskia is linked and OpenGL is
//! available (with the next renderer of the list otherwise):
//! `cargo run -p rustolonia-core --features skia --example skia_window [seconds [window.axaml]]`.
//! `RUSTOLONIA_RENDERER` picks the renderers, such as `skia-cpu` or `software`.
//!
//! With a duration it closes itself and reports how the frames were drawn.

use rustolonia_core::platform;
use rustolonia_core::renderer::{self, Renderer};
use rustolonia_core::tree::with_ui;
use rustolonia_core::xaml::{self, NoHooks, XamlContext};
use std::rc::Rc;
use std::time::Duration;

const WINDOW: &str = r##"
<Window xmlns="https://github.com/avaloniaui" Title="Skia on the GPU"
        Width="420" Height="380" RequestedThemeVariant="Light">
  <StackPanel Margin="16" Spacing="10">
    <TextBlock Text="Rustolonia with Skia" FontSize="22" FontWeight="SemiBold"/>
    <Border Height="48" CornerRadius="10">
      <Border.Background>
        <LinearGradientBrush StartPoint="0%,0%" EndPoint="100%,0%">
          <GradientStop Offset="0" Color="#FFE08020"/>
          <GradientStop Offset="1" Color="#FF2080E0"/>
        </LinearGradientBrush>
      </Border.Background>
      <TextBlock Text="Gradient" Foreground="White" FontWeight="Bold"
                 HorizontalAlignment="Center" VerticalAlignment="Center"/>
    </Border>
    <StackPanel Orientation="Horizontal" Spacing="18" Height="80">
      <Border Width="70" Height="56" Background="White" CornerRadius="8"
              BoxShadow="4 4 12 0 #80000000"/>
      <Border Width="70" Height="56" Background="#F0F0F0"
              BoxShadow="inset 0 0 10 2 #A0000000"/>
      <Image Width="56" Height="56" Stretch="Fill"
             Source="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAYAAAAf8/9hAAAAO0lEQVR4nGN80KDwnwEJODAcQOYyHGBwYMAnz8RAIWAacANYSPUzujwTpS5gGnADWEj182g6YBiO6QAAYxcRpRLOpHsAAAAASUVORK5CYII="/>
      <Ellipse Width="64" Height="64">
        <Ellipse.Fill>
          <RadialGradientBrush>
            <GradientStop Offset="0" Color="Yellow"/>
            <GradientStop Offset="1" Color="DarkGreen"/>
          </RadialGradientBrush>
        </Ellipse.Fill>
      </Ellipse>
    </StackPanel>
    <TextBlock Text="Rotated text, drawn under its transform" FontSize="15">
      <TextBlock.RenderTransform>
        <RotateTransform Angle="-6"/>
      </TextBlock.RenderTransform>
    </TextBlock>
    <Button Content="A button"/>
    <TextBox Text="Type here"/>
  </StackPanel>
</Window>"##;

fn main() {
    let seconds: Option<f64> = std::env::args().nth(1).and_then(|s| s.parse().ok());
    let text = match std::env::args().nth(2) {
        Some(path) => std::fs::read_to_string(path).expect("read the window"),
        None => WINDOW.to_string(),
    };
    rustolonia_theme_fluent::register();
    match renderer::renderers() {
        Ok(list) => {
            let names: Vec<&str> = list.iter().map(|r| r.name()).collect();
            println!("renderers: {}", names.join(", "));
        }
        Err(e) => println!("renderers: {e}"),
    }
    if let Some(reason) = Renderer::SkiaGpu.unavailable_reason() {
        println!("skia-gpu unavailable: {reason}");
    }
    let code = platform::run(Box::new(move || {
        let window = with_ui(|ui| {
            let ctx = XamlContext::new(Rc::new(NoHooks));
            xaml::load(ui, &ctx, &text).expect("load the window")
        });
        platform::show_window(window);
        let Some(s) = seconds else {
            return;
        };
        // Read back a frame shown through the GPU, then report and close.
        #[cfg(rustolonia_skia_gpu)]
        platform::set_timer(
            Duration::from_secs_f64(s / 2.0),
            Box::new(|| {
                rustolonia_core::skia::gl::capture_next_frame();
                with_ui(|ui| ui.render_dirty = true);
                platform::request_update();
            }),
        );
        platform::set_timer(
            Duration::from_secs_f64(s),
            Box::new(|| {
                #[cfg(rustolonia_skia_gpu)]
                {
                    use rustolonia_core::skia::gl;
                    let renderer = gl::renderer().unwrap_or_else(|| "none".into());
                    let (kept, made) = gl::images();
                    println!(
                        "OpenGL: {renderer}; GPU frames: {}; images on the GPU: {kept} ({made} uploaded)",
                        gl::frames()
                    );
                    if let Some(frame) = gl::take_capture() {
                        let out = std::env::temp_dir().join("skia_window.png");
                        if frame.save_png(&out).is_ok() {
                            println!("GPU frame saved to {}", out.display());
                        }
                    }
                }
                let active = renderer::active().map_or("none", |r| r.name());
                println!("last frame drawn with: {active}");
                platform::shutdown(0);
            }),
        );
    }));
    std::process::exit(code);
}
