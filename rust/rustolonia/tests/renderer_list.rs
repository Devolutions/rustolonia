//! The renderer list crosses the host ABI (`IAvnApplication::SetRenderers`)
//! on the compiled core: the Rust core in process, or the .NET core from a
//! desktop host (`RUSTOLONIA_HOST_LIB`); without a .NET host it reports that
//! it skipped.

use rustolonia::{App, Error, Renderer};

fn load() -> Option<App> {
    App::load_from_env().ok()
}

fn hresult(e: Error) -> i32 {
    match e {
        Error::Abi(e) => e.0,
        other => panic!("not an ABI error: {other:?}"),
    }
}

#[test]
fn the_host_takes_a_list_it_can_draw_with() {
    let Some(app) = load() else {
        println!("renderer_list: skipped, no host (set RUSTOLONIA_HOST_LIB)");
        return;
    };
    if !Renderer::Software.is_available() {
        let e = app.with_renderers(&[Renderer::Software]).err().unwrap();
        assert_eq!(hresult(e), rustolonia_sys::E_NOTIMPL);
        return;
    }
    assert!(matches!(
        app.with_renderers(&[]).err(),
        Some(Error::InvalidValue(_))
    ));

    let gpu = load().unwrap().with_renderers(&[Renderer::SkiaGpu]);
    match Renderer::SkiaGpu.unavailable_reason() {
        None => assert!(gpu.is_ok()),
        Some(reason) => {
            let e = gpu
                .err()
                .unwrap_or_else(|| panic!("skia-gpu taken: {reason}"));
            assert_eq!(hresult(e), rustolonia_sys::E_INVALIDARG, "{reason}");
        }
    }

    load()
        .unwrap()
        .with_renderers(&[Renderer::SkiaGpu, Renderer::Software])
        .expect("a list ending in software");
}
