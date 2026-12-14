
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//use egui_material_icons::icons::*;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result {
    
    let viewport = eframe::egui::ViewportBuilder::default()
        .with_title("GigCraft")
        .with_inner_size([1280.0, 840.0])
        .with_min_inner_size([900.0, 600.0]);
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
    "GigCraft",
    options,
    Box::new(|creation_context| {
        egui_material_icons::initialize(&creation_context.egui_ctx);
        Ok(Box::new(gigcraft::app::GigCraftApp::new(creation_context)))
        }),
    )
}

#[cfg(target_arch = "wasm32")]
fn main() {
    use wasm_bindgen::JsCast;

    console_error_panic_hook::set_once();
    eframe::WebLogger::init(log::LevelFilter::Info).ok();
    let canvas = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.get_element_by_id("the_canvas_id"))
        .and_then(|element| element.dyn_into::<web_sys::HtmlCanvasElement>().ok())
        .expect("GigCraft canvas element was not found");

    wasm_bindgen_futures::spawn_local(async move {
        eframe::WebRunner::new()
            .start(
                canvas,
                eframe::WebOptions::default(),
                Box::new(|creation_context| {
                    Ok(Box::new(gigcraft::app::GigCraftApp::new(creation_context)))
                }),
            )
            .await
            .expect("failed to start GigCraft in the browser");
    });
}
