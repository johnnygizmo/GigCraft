use eframe::egui;
use poll_promise::Promise;

pub enum FileResult {
    Opened(String),
    Saved,
    Cancelled,
}

pub type FileOperation = Promise<Result<FileResult, String>>;

pub fn open(context: egui::Context) -> FileOperation {
    open_text(context, "GigCraft chart", "json")
}

pub fn open_svg(context: egui::Context) -> FileOperation {
    open_text(context, "SVG image", "svg")
}

#[cfg(not(target_arch = "wasm32"))]
fn open_text(
    context: egui::Context,
    filter: &'static str,
    extension: &'static str,
) -> FileOperation {
    Promise::spawn_thread("open-file", move || {
        let result = match rfd::FileDialog::new()
            .add_filter(filter, &[extension])
            .pick_file()
        {
            Some(path) => std::fs::read_to_string(&path)
                .map(FileResult::Opened)
                .map_err(|error| format!("Could not read {}: {error}", path.display())),
            None => Ok(FileResult::Cancelled),
        };
        context.request_repaint();
        result
    })
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save(context: egui::Context, json: String) -> FileOperation {
    save_bytes(
        context,
        json.into_bytes(),
        "GigCraft chart",
        "json",
        "chart.json",
    )
}

#[cfg(not(target_arch = "wasm32"))]
pub fn export_pdf(context: egui::Context, pdf: Vec<u8>) -> FileOperation {
    save_bytes(context, pdf, "PDF document", "pdf", "chart.pdf")
}

#[cfg(not(target_arch = "wasm32"))]
pub fn export_musicxml(context: egui::Context, xml: String) -> FileOperation {
    save_bytes(context, xml.into_bytes(), "MusicXML", "musicxml", "chart.musicxml")
}

#[cfg(not(target_arch = "wasm32"))]
pub fn export_midi(context: egui::Context, midi: Vec<u8>) -> FileOperation {
    save_bytes(context, midi, "MIDI file", "mid", "chart.mid")
}

#[cfg(not(target_arch = "wasm32"))]
pub fn export_svg(context: egui::Context, pages: Vec<String>) -> FileOperation {
    Promise::spawn_thread("export-svg", move || {
        let result = match rfd::FileDialog::new()
            .add_filter("SVG image", &["svg"])
            .set_file_name("chart.svg")
            .save_file()
        {
            Some(path) => save_svg_pages(&path, &pages).map(|()| FileResult::Saved),
            None => Ok(FileResult::Cancelled),
        };
        context.request_repaint();
        result
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn save_svg_pages(path: &std::path::Path, pages: &[String]) -> Result<(), String> {
    for (index, svg) in pages.iter().enumerate() {
        let output = if index == 0 {
            path.to_owned()
        } else {
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            path.with_file_name(format!("{stem}-{}.svg", index + 1))
        };
        let write = if index == 0 {
            std::fs::write(&output, svg)
        } else {
            use std::io::Write;
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&output)
                .and_then(|mut file| file.write_all(svg.as_bytes()))
        };
        write.map_err(|error| {
            format!(
                "Could not save page {} to {}: {error}. {index} page(s) were already saved.",
                index + 1,
                output.display()
            )
        })?;
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn save_bytes(
    context: egui::Context,
    bytes: Vec<u8>,
    filter: &'static str,
    extension: &'static str,
    filename: &'static str,
) -> FileOperation {
    Promise::spawn_thread("save-file", move || {
        let result = match rfd::FileDialog::new()
            .add_filter(filter, &[extension])
            .set_file_name(filename)
            .save_file()
        {
            Some(path) => std::fs::write(&path, bytes)
                .map(|()| FileResult::Saved)
                .map_err(|error| format!("Could not save {}: {error}", path.display())),
            None => Ok(FileResult::Cancelled),
        };
        context.request_repaint();
        result
    })
}

#[cfg(target_arch = "wasm32")]
fn open_text(
    context: egui::Context,
    filter: &'static str,
    extension: &'static str,
) -> FileOperation {
    Promise::spawn_local(async move {
        let result = if let Some(file) = rfd::AsyncFileDialog::new()
            .add_filter(filter, &[extension])
            .pick_file()
            .await
        {
            match wasm_bindgen_futures::JsFuture::from(file.inner().array_buffer()).await {
                Ok(buffer) => String::from_utf8(js_sys::Uint8Array::new(&buffer).to_vec())
                    .map(FileResult::Opened)
                    .map_err(|error| format!("The selected file is not valid UTF-8: {error}")),
                Err(error) => Err(format!("Could not read the selected file: {error:?}")),
            }
        } else {
            Ok(FileResult::Cancelled)
        };
        context.request_repaint();
        result
    })
}

#[cfg(target_arch = "wasm32")]
pub fn save(context: egui::Context, json: String) -> FileOperation {
    Promise::spawn_local(async move {
        let result =
            download(json.as_bytes(), "application/json", "chart.json").map(|()| FileResult::Saved);
        context.request_repaint();
        result
    })
}

#[cfg(target_arch = "wasm32")]
pub fn export_svg(context: egui::Context, pages: Vec<String>) -> FileOperation {
    Promise::spawn_local(async move {
        let result = pages.iter().enumerate().try_for_each(|(index, svg)| {
            let filename = if index == 0 { "chart.svg".to_owned() } else { format!("chart-{}.svg", index + 1) };
            download(svg.as_bytes(), "image/svg+xml", &filename)
                .map_err(|error| format!("Could not request page {} download: {error}. {index} download(s) were already requested.", index + 1))
        }).map(|()| FileResult::Saved);
        context.request_repaint();
        result
    })
}

#[cfg(target_arch = "wasm32")]
pub fn export_pdf(context: egui::Context, pdf: Vec<u8>) -> FileOperation {
    Promise::spawn_local(async move {
        let result = download(&pdf, "application/pdf", "chart.pdf").map(|()| FileResult::Saved);
        context.request_repaint();
        result
    })
}

#[cfg(target_arch = "wasm32")]
pub fn export_musicxml(context: egui::Context, xml: String) -> FileOperation {
    Promise::spawn_local(async move {
        let result = download(xml.as_bytes(), "application/vnd.recordare.musicxml+xml", "chart.musicxml")
            .map(|()| FileResult::Saved);
        context.request_repaint();
        result
    })
}

#[cfg(target_arch = "wasm32")]
pub fn export_midi(context: egui::Context, midi: Vec<u8>) -> FileOperation {
    Promise::spawn_local(async move {
        let result = download(&midi, "audio/midi", "chart.mid").map(|()| FileResult::Saved);
        context.request_repaint();
        result
    })
}

#[cfg(target_arch = "wasm32")]
fn download(contents: &[u8], content_type: &str, filename: &str) -> Result<(), String> {
    use wasm_bindgen::{JsCast, closure::Closure};
    use web_sys::{Blob, BlobPropertyBag, HtmlAnchorElement, Url};

    let window = web_sys::window().ok_or("Browser window is unavailable")?;
    let document = window.document().ok_or("Browser document is unavailable")?;
    let body = document
        .body()
        .ok_or("Browser document body is unavailable")?;
    let parts = js_sys::Array::new();
    parts.push(&js_sys::Uint8Array::from(contents));
    let options = BlobPropertyBag::new();
    options.set_type(content_type);
    let blob = Blob::new_with_u8_array_sequence_and_options(&parts, &options)
        .map_err(|error| format!("Could not prepare chart download: {error:?}"))?;
    let url = Url::create_object_url_with_blob(&blob)
        .map_err(|error| format!("Could not create download URL: {error:?}"))?;
    let cleanup_url = url.clone();
    let cleanup = Closure::once(move || {
        if let Err(error) = Url::revoke_object_url(&cleanup_url) {
            log::error!("Could not release download URL: {error:?}");
        }
    });
    if let Err(error) = window.set_timeout_with_callback_and_timeout_and_arguments_0(
        cleanup.as_ref().unchecked_ref(),
        60_000,
    ) {
        Url::revoke_object_url(&url).map_err(|revoke_error| {
            format!("Could not schedule or clean up download: {error:?}; {revoke_error:?}")
        })?;
        return Err(format!("Could not schedule download cleanup: {error:?}"));
    }
    cleanup.forget();
    let anchor = document
        .create_element("a")
        .and_then(|element| Ok(element.dyn_into::<HtmlAnchorElement>()?))
        .map_err(|error| format!("Could not create download link: {error:?}"))?;
    anchor.set_href(&url);
    anchor.set_download(filename);
    body.append_child(&anchor)
        .map_err(|error| format!("Could not attach download link: {error:?}"))?;
    anchor.click();
    anchor.remove();
    Ok(())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn exports_separate_pages_without_overwriting_numbered_files() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory =
            std::env::temp_dir().join(format!("gigcraft-export-{}-{unique}", std::process::id()));
        std::fs::create_dir(&directory).unwrap();
        let first = directory.join("score.svg");
        let second = directory.join("score-2.svg");
        let pages = vec!["page one".to_owned(), "page two".to_owned()];
        save_svg_pages(&first, &pages).unwrap();
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "page one");
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "page two");
        let error = save_svg_pages(&first, &pages).unwrap_err();
        assert!(error.contains("1 page(s) were already saved"));
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "page two");
        std::fs::remove_file(first).unwrap();
        std::fs::remove_file(second).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }
}
