//! Draws a small code-first tree in memory with offscreen views, hovers and
//! clicks a button through the view, and writes the frames as PPM files to
//! the directory given as the first argument (default: the current
//! directory). Runs on either core: a desktop .NET host
//! (`RUSTOLONIA_HOST_LIB`), or the Rust core with
//! `--no-default-features --features rust-core`.

use rustolonia::offscreen::PointerButton;
use rustolonia::{color, App, Border, Button, Result, StackPanel, TextBlock};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 96;

fn main() -> Result<()> {
    let out = std::env::args()
        .nth(1)
        .map_or_else(|| std::path::PathBuf::from("."), std::path::PathBuf::from);
    let started = Instant::now();
    let session = App::load_from_env()?.start_offscreen()?;
    println!("started in {:?}", started.elapsed());

    let clicks = Rc::new(Cell::new(0));
    let label = TextBlock::new()?;
    label.set_text("Not clicked")?;
    let button = Button::new()?;
    button.set_name("Press")?;
    button.set_content_text("Press me")?;
    {
        let clicks = Rc::clone(&clicks);
        let label = label.clone();
        button.on_click(session.scope(), move |_| -> Result<()> {
            clicks.set(clicks.get() + 1);
            label.set_text(format!("Clicked {} time(s)", clicks.get()))?;
            Ok(())
        })?;
    }
    let panel = StackPanel::new()?;
    panel.set_spacing(8.0)?;
    panel.children()?.add(&button)?;
    panel.children()?.add(&label)?;
    let root = Border::new()?;
    root.set_padding(12.0)?;
    root.set_background(color!("#FFFFFF"))?;
    root.set_child(&panel)?;

    let first = Instant::now();
    let view = session.create_view(&root, WIDTH, HEIGHT, 1.0)?;
    let stride = WIDTH as usize * 4;
    let mut frame = vec![0_u8; stride * HEIGHT as usize];
    let damage = view.render(&mut frame, stride)?;
    println!("first frame in {:?}: {damage:?}", first.elapsed());
    save(&out.join("offscreen-0.ppm"), &frame)?;

    let idle = Instant::now();
    let damage = view.render(&mut frame, stride)?;
    println!("nothing changed in {:?}: {damage:?}", idle.elapsed());

    println!("hit at (30, 25): {:?}", view.hit_test(30.0, 25.0)?);
    let hover = Instant::now();
    view.pointer_move(30.0, 25.0)?;
    let damage = view.render(&mut frame, stride)?;
    println!("hover in {:?}: {damage:?}", hover.elapsed());
    save(&out.join("offscreen-1.ppm"), &frame)?;

    view.pointer_button(30.0, 25.0, PointerButton::Left, true)?;
    view.pointer_button(30.0, 25.0, PointerButton::Left, false)?;
    let damage = view.render(&mut frame, stride)?;
    println!("click: {} click(s), {damage:?}", clicks.get());
    save(&out.join("offscreen-2.ppm"), &frame)?;

    view.pointer_leave()?;
    let damage = view.render(&mut frame, stride)?;
    println!("leave: {damage:?}");
    let found = view
        .find("Press")?
        .and_then(|control| control.cast::<Button>());
    println!("found Press: {}", found.is_some());
    Ok(())
}

fn save(path: &std::path::Path, bgra: &[u8]) -> Result<()> {
    let mut ppm = format!("P6\n{WIDTH} {HEIGHT}\n255\n").into_bytes();
    for pixel in bgra.chunks_exact(4) {
        ppm.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
    }
    std::fs::write(path, ppm).map_err(|error| rustolonia::Error::Load(error.to_string()))
}
