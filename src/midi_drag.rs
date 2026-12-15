use std::io::Write;

use crate::{midi, model::ChartDocument};

pub(crate) fn prepare(chart: &ChartDocument) -> Result<tempfile::TempPath, String> {
    let issues = chart.validate();
    if !issues.is_empty() {
        let messages = issues
            .iter()
            .map(|issue| format!("{}: {}", issue.path, issue.message))
            .collect::<Vec<_>>()
            .join("\n");
        return Err(format!(
            "Fix these issues before dragging MIDI:\n{messages}"
        ));
    }

    let bytes = midi::render(chart).map_err(|error| format!("Could not render MIDI: {error}"))?;
    let mut file = tempfile::Builder::new()
        .prefix("GigCraft-")
        .suffix(".mid")
        .tempfile()
        .map_err(|error| format!("Could not create temporary MIDI file: {error}"))?;
    file.write_all(&bytes)
        .and_then(|()| file.flush())
        .map_err(|error| format!("Could not write temporary MIDI file: {error}"))?;
    Ok(file.into_temp_path())
}

pub(crate) fn start(frame: &eframe::Frame, file: &std::path::Path) -> Result<(), String> {
    drag::start_drag(
        frame,
        drag::DragItem::Files(vec![file.to_path_buf()]),
        drag::Image::Raw(drag_icon()),
        |_, _| {},
        drag::Options::default(),
    )
    .map_err(|error| format!("Could not start MIDI drag: {error}"))
}

fn drag_icon() -> Vec<u8> {
    const SIZE: usize = 24;
    const HEADER: u32 = 54;
    let pixels = (SIZE * SIZE * 3) as u32;
    let mut bmp = Vec::with_capacity((HEADER + pixels) as usize);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&(HEADER + pixels).to_le_bytes());
    bmp.extend_from_slice(&[0; 4]);
    bmp.extend_from_slice(&HEADER.to_le_bytes());
    bmp.extend_from_slice(&40_u32.to_le_bytes());
    bmp.extend_from_slice(&(SIZE as i32).to_le_bytes());
    bmp.extend_from_slice(&(SIZE as i32).to_le_bytes());
    bmp.extend_from_slice(&1_u16.to_le_bytes());
    bmp.extend_from_slice(&24_u16.to_le_bytes());
    bmp.extend_from_slice(&0_u32.to_le_bytes());
    bmp.extend_from_slice(&pixels.to_le_bytes());
    bmp.extend_from_slice(&[0; 16]);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let note = ((10..=12).contains(&x) && (7..=17).contains(&y))
                || ((6..=11).contains(&x) && (5..=8).contains(&y))
                || ((11..=17).contains(&x) && (15..=17).contains(&y));
            let color = if note { [35, 75, 35] } else { [185, 235, 185] };
            bmp.extend_from_slice(&color);
        }
    }
    bmp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepared_files_are_unique_valid_and_live_until_released() {
        let chart = ChartDocument::default();
        let first = prepare(&chart).unwrap();
        let first_path = first.to_path_buf();
        let mut edited = chart.clone();
        edited.metadata.preferred_key.tonic.letter = crate::model::Letter::G;
        let second = prepare(&edited).unwrap();
        assert_ne!(first.as_os_str(), second.as_os_str());
        assert_eq!(first.extension().unwrap(), "mid");
        assert_eq!(
            std::fs::read(&first).unwrap(),
            midi::render(&chart).unwrap()
        );
        assert_eq!(
            std::fs::read(&second).unwrap(),
            midi::render(&edited).unwrap()
        );
        assert_ne!(
            std::fs::read(&first).unwrap(),
            std::fs::read(&second).unwrap()
        );
        drop(first);
        assert!(!first_path.exists());
        assert!(second.exists());
    }

    #[test]
    fn invalid_chart_cannot_be_dragged() {
        let mut chart = ChartDocument::default();
        chart.metadata.time_signature.denominator = 0;
        assert!(
            prepare(&chart)
                .unwrap_err()
                .contains("before dragging MIDI")
        );
    }
}
