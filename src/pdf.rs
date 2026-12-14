use std::collections::HashMap;

use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref};

use crate::svg;

pub(crate) fn render_pages(pages: &[String]) -> Result<Vec<u8>, String> {
    if pages.is_empty() {
        return Err("Cannot export a PDF without pages.".to_owned());
    }
    let count = i32::try_from(pages.len()).map_err(|_| "Too many pages for a PDF".to_owned())?;
    let mut next = Ref::new(1);
    let catalog = next.bump();
    let page_tree = next.bump();
    let mut pdf = Pdf::new();
    let mut page_ids = Vec::with_capacity(pages.len());
    pdf.catalog(catalog).pages(page_tree);

    for (index, svg) in pages.iter().enumerate() {
        let tree = svg::parse(svg).map_err(|error| format!("Page {}: {error}", index + 1))?;
        let (chunk, svg_id) = svg2pdf::to_chunk(&tree, svg2pdf::ConversionOptions::default())
            .map_err(|error| format!("Could not convert page {} to PDF: {error}", index + 1))?;
        let mut references = HashMap::new();
        let chunk = chunk.renumber(|old| *references.entry(old).or_insert_with(|| next.bump()));
        let svg_id = *references
            .get(&svg_id)
            .ok_or_else(|| format!("PDF page {} is missing its graphic.", index + 1))?;
        let page_id = next.bump();
        let content_id = next.bump();
        page_ids.push(page_id);
        let width = tree.size().width() * 72.0 / 96.0;
        let height = tree.size().height() * 72.0 / 96.0;
        let mut page = pdf.page(page_id);
        page.media_box(Rect::new(0.0, 0.0, width, height));
        page.parent(page_tree);
        page.contents(content_id);
        page.resources().x_objects().pair(Name(b"Score"), svg_id);
        page.finish();

        let mut content = Content::new();
        content
            .transform([width, 0.0, 0.0, height, 0.0, 0.0])
            .x_object(Name(b"Score"));
        pdf.stream(content_id, &content.finish());
        pdf.extend(&chunk);
    }
    pdf.pages(page_tree).kids(page_ids).count(count);
    Ok(pdf.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ChartDocument, PageSize};

    #[test]
    fn exports_vector_pdf_with_all_pages_and_selected_paper_size() {
        let mut chart = ChartDocument::default();
        chart.options.page_size = PageSize::Legal;
        chart.options.allow_multiple_pages = true;
        chart.sections[0].measures = vec![chart.sections[0].measures[0].clone(); 240];
        let pages = svg::render_pages(&chart).unwrap();
        assert!(pages.len() > 1);
        let pdf = render_pages(&pages).unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains(&format!("/Count {}", pages.len())));
        assert_eq!(
            text.matches("/MediaBox [0 0 612 1008]").count(),
            pages.len()
        );
        assert_eq!(text.matches("/Subtype /Form").count(), pages.len());
    }

    #[test]
    fn invalid_or_empty_pages_report_errors() {
        assert!(render_pages(&[]).is_err());
        assert!(
            render_pages(&["not svg".to_owned()])
                .unwrap_err()
                .contains("Page 1")
        );
    }
}
