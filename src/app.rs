use std::{sync::Arc, time::Duration};

use eframe::egui::{
    self, Align, Color32, FontFamily, FontId, Frame, Galley, Layout, Pos2, RichText, Sense, Stroke,
    StrokeKind, Vec2,
};

use crate::{
    file_io::{self, FileOperation, FileResult},
    midi,
    model::{
        Accidental, BeatDuration, Callout, CalloutPlacement, CalloutSvg, ChartDocument,
        ChartMetadata, ChartOptions, ChordDisplay, ChordEvent, ChordMarking, ChordQuality,
        ChordSymbol, Degree, HeadingPlacement, KeyMode, Letter, Measure, MusicalKey, NoteValue,
        PageSize, PageSvg, ScaleDegree, SymbolStyle, Tempo,
    },
    musicxml,
    notation::{
        AUGMENTATION_DOT_GAP_EM, ChordPartKind, DURATION_PRESETS, DurationModifier, DurationPreset,
        LARGE_QUALITY_SIZE, MINOR_SIGN_THICKNESS, MUSIC_QUALITY_HEIGHT, chord_parts,
        duration_notation, marking_glyph, matching_preset, preset_duration, triplet_groups,
    },
    pdf, svg, theme,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Selection {
    section: usize,
    measure: usize,
    chord: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChartDrag {
    Chord(Selection),
    Measure { section: usize, measure: usize },
    Section(usize),
}

fn chart_drop_target(
    ui: &egui::Ui,
    rect: egui::Rect,
    before: ChartDrag,
    after: ChartDrag,
    vertical: bool,
    target: &mut Option<ChartDrag>,
) {
    let Some(source) = egui::DragAndDrop::payload::<ChartDrag>(ui.ctx()) else {
        return;
    };
    if std::mem::discriminant(source.as_ref()) != std::mem::discriminant(&before) {
        return;
    }
    let Some(pointer) = ui.ctx().input(|input| input.pointer.interact_pos()) else {
        return;
    };
    if !ui.is_enabled() || !rect.intersect(ui.clip_rect()).contains(pointer) {
        return;
    }
    let is_after = if vertical {
        pointer.y >= rect.center().y
    } else {
        pointer.x >= rect.center().x
    };
    *target = Some(if is_after { after } else { before });
    let points = if vertical {
        let y = if is_after { rect.bottom() } else { rect.top() };
        [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)]
    } else {
        let x = if is_after { rect.right() } else { rect.left() };
        [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())]
    };
    ui.painter()
        .line_segment(points, Stroke::new(3.0, theme::ACCENT));
}

fn drag_handle(ui: &mut egui::Ui, item: ChartDrag, description: &str) {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(18.0, 22.0), Sense::drag());
    if response.hovered() || response.dragged() {
        ui.painter().rect_filled(rect, 4, Color32::from_gray(230));
    }
    for x in [-2.5, 2.5] {
        for y in [-5.0, 0.0, 5.0] {
            ui.painter()
                .circle_filled(rect.center() + Vec2::new(x, y), 1.15, theme::PAPER_MUTED);
        }
    }
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Other, ui.is_enabled(), description)
    });
    let cursor = if response.dragged() {
        egui::CursorIcon::Grabbing
    } else {
        egui::CursorIcon::Grab
    };
    let response = response.on_hover_cursor(cursor).on_hover_text(description);
    response.dnd_set_drag_payload(item);
}

fn chord_drag_target(
    ui: &egui::Ui,
    response: &egui::Response,
    selection: Selection,
    target: &mut Option<ChartDrag>,
) {
    response.dnd_set_drag_payload(ChartDrag::Chord(selection));
    chart_drop_target(
        ui,
        response.rect,
        ChartDrag::Chord(selection),
        ChartDrag::Chord(Selection {
            chord: selection.chord + 1,
            ..selection
        }),
        false,
        target,
    );
}

fn scroll_during_drag(ui: &egui::Ui, vertical: bool) {
    if !egui::DragAndDrop::has_payload_of_type::<ChartDrag>(ui.ctx()) {
        return;
    }
    let Some(pointer) = ui.ctx().input(|input| input.pointer.hover_pos()) else {
        return;
    };
    let rect = ui.clip_rect();
    if !rect.contains(pointer) {
        return;
    }
    let (position, min, max) = if vertical {
        (pointer.y, rect.top(), rect.bottom())
    } else {
        (pointer.x, rect.left(), rect.right())
    };
    let delta = if position < min + 24.0 {
        14.0
    } else if position > max - 24.0 {
        -14.0
    } else {
        return;
    };
    ui.scroll_with_delta_animation(
        if vertical {
            Vec2::new(0.0, delta)
        } else {
            Vec2::new(delta, 0.0)
        },
        egui::style::ScrollAnimation::none(),
    );
    ui.ctx().request_repaint();
}

fn reordered_index(index: usize, from: usize, to: usize) -> usize {
    if index == from {
        to
    } else if from < index && index <= to {
        index - 1
    } else if to <= index && index < from {
        index + 1
    } else {
        index
    }
}

const DURATION_NOTE_SIZE: f32 = 28.0;

struct DurationGalleys {
    music: Arc<Galley>,
    dot: Option<Arc<Galley>>,
    suffix: Option<Arc<Galley>>,
    triplet: Option<Arc<Galley>>,
}

impl DurationGalleys {
    fn music_bounds(&self) -> egui::Rect {
        let bounds = self.music.mesh_bounds;
        if let Some(dot) = &self.dot {
            let offset =
                bounds.max.x + DURATION_NOTE_SIZE * AUGMENTATION_DOT_GAP_EM - dot.mesh_bounds.min.x;
            bounds.union(dot.mesh_bounds.translate(Vec2::new(offset, 0.0)))
        } else {
            bounds
        }
    }

    fn size(&self) -> Vec2 {
        let bounds = self.music_bounds();
        let width = bounds.width() + self.suffix.as_ref().map_or(0.0, |text| text.size().x + 4.0);
        let height = bounds
            .height()
            .max(self.suffix.as_ref().map_or(0.0, |text| text.size().y));
        Vec2::new(
            width.max(self.triplet.as_ref().map_or(0.0, |text| text.size().x)),
            height
                + self
                    .triplet
                    .as_ref()
                    .map_or(0.0, |text| text.size().y + 2.0),
        )
    }
}

fn duration_galleys(ui: &mut egui::Ui, duration: BeatDuration, color: Color32) -> DurationGalleys {
    let (glyph, dotted, multiplier, triplet) = duration_notation(duration);
    ui.fonts_mut(|fonts| DurationGalleys {
        music: fonts.layout_no_wrap(
            glyph.to_string(),
            FontId::new(DURATION_NOTE_SIZE, theme::music_font()),
            color,
        ),
        dot: dotted.then(|| {
            fonts.layout_no_wrap(
                "\u{e1e7}".into(),
                FontId::new(DURATION_NOTE_SIZE, theme::music_font()),
                color,
            )
        }),
        suffix: multiplier.map(|text| {
            fonts.layout_no_wrap(text, FontId::new(12.0, FontFamily::Proportional), color)
        }),
        triplet: triplet.then(|| {
            fonts.layout_no_wrap(
                "3".into(),
                FontId::new(12.0, FontFamily::Proportional),
                color,
            )
        }),
    })
}

fn paint_duration(ui: &egui::Ui, center: Pos2, duration: &DurationGalleys, color: Color32) {
    let music = &duration.music;
    let bounds = duration.music_bounds();
    let suffix = duration.suffix.as_ref();
    let top = center.y - duration.size().y / 2.0;
    let music_top = if let Some(triplet) = &duration.triplet {
        ui.painter().galley(
            Pos2::new(center.x - triplet.size().x / 2.0, top),
            triplet.clone(),
            color,
        );
        top + triplet.size().y + 2.0
    } else {
        top
    };
    let music_height = duration.size().y - (music_top - top);
    let music_center = music_top + music_height / 2.0;
    let suffix_width = suffix.map_or(0.0, |text| text.size().x + 4.0);
    let left = center.x - (bounds.width() + suffix_width) / 2.0;
    let position = Pos2::new(left - bounds.min.x, music_center - bounds.center().y);
    ui.painter().galley(position, music.clone(), color);
    if let Some(dot) = &duration.dot {
        let x = position.x + music.mesh_bounds.max.x + DURATION_NOTE_SIZE * AUGMENTATION_DOT_GAP_EM
            - dot.mesh_bounds.min.x;
        ui.painter()
            .galley(Pos2::new(x, position.y), dot.clone(), color);
    }
    if let Some(text) = suffix {
        ui.painter().galley(
            Pos2::new(
                left + bounds.width() + 4.0,
                music_center - text.size().y / 2.0,
            ),
            text.clone(),
            color,
        );
    }
}

struct ChordButtonLayout {
    duration: DurationGalleys,
    chord_galleys: Vec<Arc<Galley>>,
    mark: Option<Arc<Galley>>,
    text_width: f32,
    text_height: f32,
    minor_quality_height: f32,
    chord_y: f32,
    chord_bottom: f32,
    width: f32,
}

fn chord_button_layout(
    ui: &mut egui::Ui,
    chord: &ChordEvent,
    options: &ChartOptions,
    key: &MusicalKey,
    grouped: bool,
) -> ChordButtonLayout {
    let mut duration = duration_galleys(ui, chord.duration, theme::PAPER_INK);
    if grouped {
        duration.triplet = None;
    }
    let chord_galleys: Vec<_> = chord_parts(&chord.chord, options, key)
        .into_iter()
        .map(|(part, kind)| {
            ui.fonts_mut(|fonts| {
                fonts.layout_no_wrap(
                    part,
                    FontId::new(
                        match kind {
                            ChordPartKind::Quality => 12.0,
                            ChordPartKind::LargeQuality => LARGE_QUALITY_SIZE,
                            ChordPartKind::MusicQuality => MUSIC_QUALITY_HEIGHT * 2.0,
                            ChordPartKind::Normal | ChordPartKind::Accidental => 22.0,
                        },
                        if matches!(
                            kind,
                            ChordPartKind::Accidental | ChordPartKind::MusicQuality
                        ) {
                            theme::music_font()
                        } else {
                            FontFamily::Proportional
                        },
                    ),
                    theme::PAPER_INK,
                )
            })
        })
        .collect();
    let text_width = chord_galleys
        .iter()
        .map(|galley| galley.mesh_bounds.width())
        .sum::<f32>()
        + chord_galleys.len().saturating_sub(1) as f32;
    let text_height = chord_galleys
        .iter()
        .map(|galley| galley.mesh_bounds.height())
        .fold(0.0, f32::max);
    let minor_quality_height = chord_galleys
        .iter()
        .position(|galley| galley.job.text == "-")
        .map_or(0.0, |index| {
            chord_galleys
                .get(index + 1)
                .filter(|galley| galley.job.text.chars().all(|ch| ch.is_ascii_digit()))
                .map_or_else(
                    || {
                        ui.fonts_mut(|fonts| {
                            fonts
                                .layout_no_wrap(
                                    "7".into(),
                                    FontId::new(12.0, FontFamily::Proportional),
                                    theme::PAPER_INK,
                                )
                                .mesh_bounds
                                .height()
                        })
                    },
                    |galley| galley.mesh_bounds.height(),
                )
        });
    let music_width = duration.size().x;
    let mark = marking_glyph(chord.marking).map(|glyph| {
        ui.fonts_mut(|fonts| {
            fonts.layout_no_wrap(
                glyph.to_string(),
                FontId::new(24.0, theme::music_font()),
                theme::PAPER_INK,
            )
        })
    });
    let chord_width = if chord.marking == ChordMarking::Hold {
        2.0 * (text_width + 8.0)
    } else {
        text_width
    };
    let chord_y = if chord.marking == ChordMarking::Hold {
        text_height + 9.0
    } else if let Some(mark) = &mark {
        8.0 + mark.mesh_bounds.height() + text_height / 2.0
    } else {
        15.0
    };
    let chord_bottom = if chord.marking == ChordMarking::Hold {
        chord_y + text_height + 8.0
    } else {
        chord_y + text_height / 2.0
    };
    let width = chord_width
        .max(music_width)
        .max(mark.as_ref().map_or(0.0, |mark| mark.mesh_bounds.width()))
        .max(38.0)
        + 12.0;
    ChordButtonLayout {
        duration,
        chord_galleys,
        mark,
        text_width,
        text_height,
        minor_quality_height,
        chord_y,
        chord_bottom,
        width,
    }
}

fn chord_button(
    ui: &mut egui::Ui,
    chord: &ChordEvent,
    selected: bool,
    options: &ChartOptions,
    key: &MusicalKey,
) -> egui::Response {
    let layout = chord_button_layout(ui, chord, options, key, false);
    paint_chord_button(ui, chord, selected, options, key, layout, None)
}

fn paint_chord_button(
    ui: &mut egui::Ui,
    chord: &ChordEvent,
    selected: bool,
    options: &ChartOptions,
    key: &MusicalKey,
    layout: ChordButtonLayout,
    group: Option<(f32, f32)>,
) -> egui::Response {
    let ChordButtonLayout {
        duration,
        chord_galleys,
        mark,
        text_width,
        text_height,
        minor_quality_height,
        chord_y,
        chord_bottom,
        width,
    } = layout;
    let text = chord.chord.to_display_text(options, key);
    let duration_height = duration.size().y;
    let duration_top = group.map_or_else(
        || (53.0 - duration_height / 2.0).max(chord_bottom + 10.0),
        |(top, _)| top,
    );
    let height = group.map_or(
        (duration_top + duration_height + 8.0).max(76.0),
        |(_, height)| height,
    );
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(width, height), Sense::click_and_drag());
    if selected || response.hovered() {
        let fill = if selected {
            ui.visuals().selection.bg_fill
        } else {
            Color32::from_gray(237)
        };
        ui.painter().rect_filled(rect, 5, fill);
    }
    if response.has_focus() {
        ui.painter()
            .rect_stroke(rect, 5, ui.visuals().selection.stroke, StrokeKind::Inside);
    }
    if chord.callout.is_some() {
        ui.painter().circle_filled(
            Pos2::new(rect.right() - 5.0, rect.top() + 5.0),
            2.5,
            theme::PAPER_MUTED,
        );
    }
    let mut left = rect.center().x - text_width / 2.0;
    let chord_center = Pos2::new(rect.center().x, rect.top() + chord_y);
    let top = chord_center.y - text_height / 2.0;
    if chord.marking == ChordMarking::Hold {
        let half_width = text_width + 8.0;
        let half_height = text_height + 8.0;
        ui.painter().add(egui::Shape::closed_line(
            vec![
                chord_center + Vec2::new(0.0, -half_height),
                chord_center + Vec2::new(half_width, 0.0),
                chord_center + Vec2::new(0.0, half_height),
                chord_center + Vec2::new(-half_width, 0.0),
            ],
            Stroke::new(1.5, theme::PAPER_INK),
        ));
    }
    if let Some(mark) = mark {
        ui.painter().galley(
            Pos2::new(
                chord_center.x - mark.mesh_bounds.center().x,
                rect.top() + 4.0 - mark.mesh_bounds.min.y,
            ),
            mark,
            theme::PAPER_INK,
        );
    }
    for galley in chord_galleys {
        let bounds = galley.mesh_bounds;
        if galley.job.text == "-" {
            let sign = egui::Rect::from_min_size(
                Pos2::new(
                    left,
                    top + (minor_quality_height - MINOR_SIGN_THICKNESS) / 2.0,
                ),
                Vec2::new(bounds.width(), MINOR_SIGN_THICKNESS),
            );
            ui.painter().rect_filled(sign, 0, theme::PAPER_INK);
        } else {
            ui.painter().galley(
                Pos2::new(left - bounds.min.x, top - bounds.min.y),
                galley,
                theme::PAPER_INK,
            );
        }
        left += bounds.width() + 1.0;
    }
    paint_duration(
        ui,
        Pos2::new(
            rect.center().x,
            rect.top() + duration_top + duration_height / 2.0,
        ),
        &duration,
        theme::PAPER_INK,
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            format!(
                "{text}, {:?}, duration {}/{} quarter-note beats",
                chord.marking, chord.duration.numerator, chord.duration.denominator
            ),
        )
    });
    let callout = chord.callout.as_ref().map_or_else(String::new, |callout| {
        format!(
            "\nCallout: {}",
            if callout.svg_enabled {
                "SVG"
            } else {
                &callout.text
            }
        )
    });
    response.on_hover_text(format!(
        "Edit or drag {text} · duration {}/{} quarter-note beats{callout}",
        chord.duration.numerator, chord.duration.denominator
    ))
}

fn triplet_group_buttons(
    ui: &mut egui::Ui,
    chords: &[ChordEvent],
    selected: Option<usize>,
    options: &ChartOptions,
    key: &MusicalKey,
    scroll_to_selected: bool,
    mut chord_response: impl FnMut(&mut egui::Ui, usize, &egui::Response),
) -> (Option<usize>, Option<egui::Rect>) {
    let layouts: Vec<_> = chords
        .iter()
        .map(|chord| chord_button_layout(ui, chord, options, key, true))
        .collect();
    let label = ui.fonts_mut(|fonts| {
        fonts.layout_no_wrap(
            "3".into(),
            FontId::new(12.0, FontFamily::Proportional),
            theme::PAPER_INK,
        )
    });
    let duration_top = layouts
        .iter()
        .map(|layout| layout.chord_bottom)
        .fold(0.0, f32::max)
        + label.size().y
        + 22.0;
    let height = (duration_top
        + layouts
            .iter()
            .map(|layout| layout.duration.size().y)
            .fold(0.0, f32::max)
        + 8.0)
        .max(76.0);
    let width = layouts.iter().map(|layout| layout.width).sum::<f32>()
        + ui.spacing().item_spacing.x * chords.len().saturating_sub(1) as f32;
    let mut clicked = None;
    let mut scroll_target = None;
    ui.allocate_ui_with_layout(
        Vec2::new(width, height),
        Layout::left_to_right(Align::Min),
        |ui| {
            let mut centers = Vec::with_capacity(chords.len());
            for (index, (chord, layout)) in chords.iter().zip(layouts).enumerate() {
                let response = paint_chord_button(
                    ui,
                    chord,
                    selected == Some(index),
                    options,
                    key,
                    layout,
                    Some((duration_top, height)),
                );
                chord_response(ui, index, &response);
                centers.push(response.rect.center().x);
                if scroll_to_selected && selected == Some(index) {
                    scroll_target = Some(response.rect);
                    response.scroll_to_me(None);
                }
                if response.clicked() {
                    clicked = Some(index);
                }
            }
            let left = centers[0];
            let right = centers[centers.len() - 1];
            let note_top = ui.min_rect().top() + duration_top;
            let arc_y = note_top - 5.0;
            ui.painter()
                .add(egui::epaint::CubicBezierShape::from_points_stroke(
                    [
                        Pos2::new(left, arc_y),
                        Pos2::new(left, arc_y - 10.0),
                        Pos2::new(right, arc_y - 10.0),
                        Pos2::new(right, arc_y),
                    ],
                    false,
                    Color32::TRANSPARENT,
                    Stroke::new(1.2, theme::PAPER_INK),
                ));
            ui.painter().galley(
                Pos2::new(
                    (left + right - label.size().x) / 2.0,
                    note_top - 16.0 - label.size().y,
                ),
                label,
                theme::PAPER_INK,
            );
        },
    );
    (clicked, scroll_target)
}

fn duration_preset_button(
    ui: &mut egui::Ui,
    preset: &DurationPreset,
    selected: bool,
) -> egui::Response {
    let mut button = egui::Button::new("").selected(selected);
    if selected {
        button = button.fill(ui.visuals().selection.bg_fill);
    }
    let response = ui.add_sized(Vec2::new(46.0, 42.0), button);
    let color = if ui.is_enabled() {
        theme::INK
    } else {
        theme::MUTED
    };
    let music = duration_galleys(ui, preset.duration, color);
    paint_duration(ui, response.rect.center(), &music, color);
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            ui.is_enabled(),
            selected,
            format!("{} note", preset.name),
        )
    });
    response.on_hover_text(format!(
        "{} note ({} / {} quarter-note beats)",
        preset.name, preset.duration.numerator, preset.duration.denominator
    ))
}

enum PendingFile {
    Open(FileOperation),
    OpenSvg(FileOperation, SvgTarget),
    Save(FileOperation, ChartDocument),
    Export(FileOperation, ExportFormat),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SvgTarget {
    Section(usize),
    Measure(usize, usize),
    Chord(Selection),
    Page(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExportFormat {
    Svg,
    Pdf,
    MusicXml,
    Midi,
}

impl ExportFormat {
    fn label(self) -> &'static str {
        match self {
            Self::Svg => "SVG",
            Self::Pdf => "PDF",
            Self::MusicXml => "MusicXML",
            Self::Midi => "MIDI",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum ControlsTab {
    #[default]
    Chart,
    Chord,
    Measure,
    Options,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum OptionsTab {
    #[default]
    Notation,
    Page,
    Spacing,
}

pub struct GigCraftApp {
    chart: ChartDocument,
    saved_chart: ChartDocument,
    selection: Option<Selection>,
    scroll_to_selection: bool,
    measure_selection: Option<(usize, usize)>,
    controls_tab: ControlsTab,
    options_tab: OptionsTab,
    pending: Option<PendingFile>,
    confirm_open: bool,
    confirm_close: bool,
    force_close: bool,
    status: Option<(bool, String)>,
    preview_open: bool,
    preview_chart: Option<ChartDocument>,
    preview_textures: Vec<egui::TextureHandle>,
    preview_error: Option<String>,
    #[cfg(target_os = "windows")]
    midi_drag_requested: bool,
    #[cfg(target_os = "windows")]
    midi_drag_reset_pointer: bool,
    #[cfg(target_os = "windows")]
    midi_drag_files: Vec<tempfile::TempPath>,
}

impl GigCraftApp {
    pub fn new(context: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&context.egui_ctx);
        let chart = ChartDocument::default();
        Self {
            saved_chart: chart.clone(),
            chart,
            selection: None,
            scroll_to_selection: false,
            measure_selection: None,
            controls_tab: ControlsTab::default(),
            options_tab: OptionsTab::default(),
            pending: None,
            confirm_open: false,
            confirm_close: false,
            force_close: false,
            status: None,
            preview_open: false,
            preview_chart: None,
            preview_textures: Vec::new(),
            preview_error: None,
            #[cfg(target_os = "windows")]
            midi_drag_requested: false,
            #[cfg(target_os = "windows")]
            midi_drag_reset_pointer: false,
            #[cfg(target_os = "windows")]
            midi_drag_files: Vec::new(),
        }
    }

    fn is_dirty(&self) -> bool {
        self.chart != self.saved_chart
    }

    fn start_open(&mut self, context: &egui::Context) {
        self.confirm_open = false;
        self.pending = Some(PendingFile::Open(file_io::open(context.clone())));
    }

    fn start_save(&mut self, context: &egui::Context) {
        let issues = self.chart.validate();
        if !issues.is_empty() {
            let messages = issues
                .iter()
                .map(|issue| format!("{}: {}", issue.path, issue.message))
                .collect::<Vec<_>>()
                .join("\n");
            self.status = Some((true, format!("Fix these issues before saving:\n{messages}")));
            return;
        }
        match self.chart.to_json() {
            Ok(json) => {
                self.pending = Some(PendingFile::Save(
                    file_io::save(context.clone(), json),
                    self.chart.clone(),
                ));
            }
            Err(error) => self.status = Some((true, format!("Could not encode chart: {error}"))),
        }
    }

    fn start_export(&mut self, context: &egui::Context, format: ExportFormat) {
        let issues = self.chart.validate();
        if !issues.is_empty() {
            let messages = issues
                .iter()
                .map(|issue| format!("{}: {}", issue.path, issue.message))
                .collect::<Vec<_>>()
                .join("\n");
            self.status = Some((
                true,
                format!("Fix these issues before exporting:\n{messages}"),
            ));
            return;
        }
        let operation = match format {
            ExportFormat::Svg => svg::render_pages(&self.chart)
                .map(|pages| file_io::export_svg(context.clone(), pages)),
            ExportFormat::Pdf => svg::render_pages(&self.chart)
                .and_then(|pages| pdf::render_pages(&pages))
                .map(|bytes| file_io::export_pdf(context.clone(), bytes)),
            ExportFormat::MusicXml => musicxml::render(&self.chart)
                .map(|xml| file_io::export_musicxml(context.clone(), xml)),
            ExportFormat::Midi => {
                midi::render(&self.chart).map(|midi| file_io::export_midi(context.clone(), midi))
            }
        };
        match operation {
            Ok(operation) => self.pending = Some(PendingFile::Export(operation, format)),
            Err(error) => {
                self.status = Some((
                    true,
                    format!("Could not render {}: {error}", format.label()),
                ))
            }
        }
    }

    fn finish_file_operation(&mut self) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        match pending {
            PendingFile::Open(promise) => match promise.try_take() {
                Ok(Ok(FileResult::Opened(json))) => match ChartDocument::from_json(&json) {
                    Ok(chart) => {
                        let source: ChartDocument = serde_json::from_str(&json)
                            .expect("chart JSON was already parsed successfully");
                        let migrated = source != chart;
                        let converted_key = source.schema_version == 1
                            && source.metadata.preferred_key.mode == KeyMode::Minor;
                        self.saved_chart = source;
                        self.chart = chart;
                        self.selection = None;
                        self.measure_selection = None;
                        self.status = Some((
                            false,
                            if converted_key {
                                "Chart upgraded: minor key converted to its relative major. Save to keep the upgrade.".to_owned()
                            } else if migrated {
                                "Chart opened and upgraded. Save to keep the upgrade.".to_owned()
                            } else {
                                "Chart opened.".to_owned()
                            },
                        ));
                    }
                    Err(error) => {
                        self.status = Some((true, format!("Could not open chart: {error}")))
                    }
                },
                Ok(Ok(FileResult::Cancelled)) => {}
                Ok(Ok(FileResult::Saved)) => unreachable!("open operation cannot save"),
                Ok(Err(error)) => self.status = Some((true, error)),
                Err(promise) => self.pending = Some(PendingFile::Open(promise)),
            },
            PendingFile::OpenSvg(promise, target) => match promise.try_take() {
                Ok(Ok(FileResult::Opened(source))) => {
                    let source = source.trim_start_matches('\u{feff}').to_owned();
                    match svg::snippet(&source) {
                        Err(error) => {
                            self.status = Some((true, format!("Could not open SVG: {error}")))
                        }
                        Ok(_) => {
                            let destination = match target {
                                SvgTarget::Section(section) => self
                                    .chart
                                    .sections
                                    .get_mut(section)
                                    .and_then(|section| section.callout.as_mut())
                                    .and_then(|callout| callout.svg.as_mut())
                                    .map(|svg| &mut svg.source),
                                SvgTarget::Measure(section, measure) => self
                                    .chart
                                    .sections
                                    .get_mut(section)
                                    .and_then(|section| section.measures.get_mut(measure))
                                    .and_then(|measure| measure.callout.as_mut())
                                    .and_then(|callout| callout.svg.as_mut())
                                    .map(|svg| &mut svg.source),
                                SvgTarget::Chord(selection) => self
                                    .chart
                                    .sections
                                    .get_mut(selection.section)
                                    .and_then(|section| section.measures.get_mut(selection.measure))
                                    .and_then(|measure| measure.chords.get_mut(selection.chord))
                                    .and_then(|chord| chord.callout.as_mut())
                                    .and_then(|callout| callout.svg.as_mut())
                                    .map(|svg| &mut svg.source),
                                SvgTarget::Page(index) => self
                                    .chart
                                    .page_svgs
                                    .get_mut(index)
                                    .map(|svg| &mut svg.source),
                            };
                            if let Some(destination) = destination {
                                *destination = source;
                                self.status = Some((false, "SVG opened.".to_owned()));
                            } else {
                                self.status = Some((
                                    true,
                                    "Could not open SVG: its destination no longer exists."
                                        .to_owned(),
                                ));
                            }
                        }
                    }
                }
                Ok(Ok(FileResult::Cancelled)) => {}
                Ok(Ok(FileResult::Saved)) => unreachable!("open operation cannot save"),
                Ok(Err(error)) => {
                    self.status = Some((true, format!("Could not open SVG: {error}")))
                }
                Err(promise) => self.pending = Some(PendingFile::OpenSvg(promise, target)),
            },
            PendingFile::Save(promise, snapshot) => match promise.try_take() {
                Ok(Ok(FileResult::Saved)) => {
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        self.saved_chart = snapshot;
                        self.status = Some((false, "Chart saved.".to_owned()));
                    }
                    #[cfg(target_arch = "wasm32")]
                    {
                        let _ = snapshot;
                        self.status = Some((
                            false,
                            "Download requested. Verify it completed before leaving this page."
                                .to_owned(),
                        ));
                    }
                }
                Ok(Ok(FileResult::Cancelled)) => {}
                Ok(Ok(FileResult::Opened(_))) => unreachable!("save operation cannot open"),
                Ok(Err(error)) => self.status = Some((true, error)),
                Err(promise) => self.pending = Some(PendingFile::Save(promise, snapshot)),
            },
            PendingFile::Export(promise, format) => match promise.try_take() {
                Ok(Ok(FileResult::Saved)) => {
                    #[cfg(not(target_arch = "wasm32"))]
                    let mut message = format!("{} exported.", format.label());
                    #[cfg(target_arch = "wasm32")]
                    let mut message =
                        format!("{} download requested. Verify it completed.", format.label());
                    if format == ExportFormat::MusicXml {
                        message.push_str(" MusicXML does not include SVG graphics or GigCraft page layout.");
                    }
                    self.status = Some((false, message));
                }
                Ok(Ok(FileResult::Cancelled)) => {}
                Ok(Ok(FileResult::Opened(_))) => unreachable!("export operation cannot open"),
                Ok(Err(error)) => self.status = Some((true, error)),
                Err(promise) => self.pending = Some(PendingFile::Export(promise, format)),
            },
        }
    }

    fn show_toolbar(&mut self, ui: &mut egui::Ui) {
        Frame::new()
            .fill(theme::PANEL)
            .stroke(Stroke::new(1.0, theme::HAIRLINE))
            .inner_margin(egui::Margin::symmetric(24, 14))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("GigCraft")
                            .size(23.0)
                            .strong()
                            .color(theme::INK),
                    );
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new("NASHVILLE CHART STUDIO")
                            .small()
                            .strong()
                            .color(theme::MUTED),
                    );
                    ui.add_space(16.0);
                    if ui.button("Open...").clicked() {
                        if self.is_dirty() {
                            self.confirm_open = true;
                        } else {
                            self.start_open(ui.ctx());
                        }
                    }
                    if ui.button("Save as...").clicked() {
                        self.start_save(ui.ctx());
                    }
                    ui.menu_button("Export...", |ui| {
                        for format in [
                            ExportFormat::Svg,
                            ExportFormat::Pdf,
                            ExportFormat::MusicXml,
                            ExportFormat::Midi,
                        ] {
                            if ui.button(format!("{}...", format.label())).clicked() {
                                ui.close();
                                self.start_export(ui.ctx(), format);
                            }
                        }
                    });
                    if ui.button("Preview").clicked() {
                        self.preview_open = !self.preview_open;
                    }
                    #[cfg(target_os = "windows")]
                    {
                        let response = ui
                            .add(egui::Button::new("Drag MIDI").sense(Sense::click_and_drag()))
                            .on_hover_text("Drag a MIDI file into another application");
                        if response.drag_started_by(egui::PointerButton::Primary) {
                            self.midi_drag_requested = true;
                        }
                    }
                    if self.is_dirty() {
                        ui.label(RichText::new("Unsaved changes").color(theme::MUTED));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{}/{}",
                                self.chart.metadata.time_signature.numerator,
                                self.chart.metadata.time_signature.denominator
                            ))
                            .monospace()
                            .color(theme::MUTED),
                        );
                        ui.label(RichText::new("TIME").small().color(theme::MUTED));
                    });
                });
            });
    }

    fn show_chart(&mut self, ui: &mut egui::Ui) {
        let scroll_to_selection = std::mem::take(&mut self.scroll_to_selection);
        let mut drop_target = None;
        egui::ScrollArea::vertical()
            .id_salt("chart_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut scroll_target = None;
                Frame::new()
                    .inner_margin(egui::Margin::symmetric(24, 20))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        let time_signature = self.chart.metadata.time_signature;
                        let chart_options = self.chart.options.clone();
                        let chart_key = self.chart.metadata.preferred_key.clone();
                        if let Some((is_error, message)) = &self.status {
                            ui.colored_label(
                                if *is_error {
                                    Color32::LIGHT_RED
                                } else {
                                    theme::INK
                                },
                                message,
                            );
                        }
                        ui.add_space(20.0);

                        Frame::new()
                            .fill(theme::PAPER)
                            .stroke(Stroke::new(1.0, Color32::from_rgb(212, 211, 199)))
                            .corner_radius(egui::CornerRadius::same(8))
                            .inner_margin(24)
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.style_mut().visuals = theme::paper_visuals();
                                ui.label(
                                    RichText::new("CHART")
                                        .small()
                                        .strong()
                                        .color(theme::PAPER_MUTED),
                                );
                                ui.add_space(8.0);
                                for section_index in 0..self.chart.sections.len() {
                                    let mut add_measure = false;
                                    let mut add_empty_chord = None;
                                    let section = &mut self.chart.sections[section_index];
                                    let header = ui.horizontal_wrapped(|ui| {
                                        drag_handle(ui, ChartDrag::Section(section_index), "Drag to reorder this section");
                                        ui.label(
                                            RichText::new("Section")
                                                .strong()
                                                .color(theme::PAPER_INK),
                                        );
                                        ui.add(
                                            egui::TextEdit::singleline(&mut section.name)
                                                .desired_width(150.0),
                                        );
                                        if ui.button("+ Measure").clicked() {
                                            add_measure = true;
                                        }
                                    });
                                    chart_drop_target(
                                        ui,
                                        header.response.rect,
                                        ChartDrag::Section(section_index),
                                        ChartDrag::Section(section_index + 1),
                                        true,
                                        &mut drop_target,
                                    );
                                    if section.measures.is_empty() {
                                        let target = ChartDrag::Measure { section: section_index, measure: 0 };
                                        chart_drop_target(ui, header.response.rect, target, target, false, &mut drop_target);
                                    }
                                    let open_svg = ui.push_id(("section_callout", section_index), |ui| {
                                        callout_editor(ui, "Section callout", &mut section.callout)
                                    }).inner;
                                    if open_svg {
                                        self.pending = Some(PendingFile::OpenSvg(file_io::open_svg(ui.ctx().clone()), SvgTarget::Section(section_index)));
                                    }
                                    ui.add_space(10.0);
                                    let available = ui.available_width();
                                    let spacing = 6.0;
                                    let min_card_width = 112.0;
                                    let eight_width = 8.0 * min_card_width
                                        + 8.0 * spacing
                                        + f32::from(chart_options.group_gutter);
                                    let columns = if available >= eight_width {
                                        8
                                    } else {
                                        (((available + spacing) / (min_card_width + spacing)) as usize)
                                            .clamp(1, 7)
                                    };
                                    let has_group_gutter = columns == 8;
                                    let grid_columns = columns + usize::from(has_group_gutter);
                                    let group_gutter = if has_group_gutter {
                                        f32::from(chart_options.group_gutter)
                                    } else {
                                        0.0
                                    };
                                    let measure_width = ((available
                                        - (grid_columns - 1) as f32 * spacing
                                        - group_gutter)
                                        / columns as f32
                                        - 14.0)
                                        .max(98.0);
                                    egui::Grid::new(("measure_grid", section_index))
                                        .num_columns(grid_columns)
                                        .spacing(Vec2::new(spacing, 8.0))
                                        .show(ui, |ui| {
                                            let mut ending_open = false;
                                            let mut column_index = 0;
                                            for (measure_index, measure) in
                                                section.measures.iter().enumerate()
                                            {
                                                if measure.line_break_before && column_index > 0 {
                                                    ui.end_row();
                                                    column_index = 0;
                                                }
                                                if !measure.ending_start.is_empty() {
                                                    ending_open = true;
                                                }
                                                let measure_status =
                                                    measure.duration_status(time_signature);
                                                let (fill, status_label) = match measure_status {
                                                    Some(std::cmp::Ordering::Less) => (
                                                        theme::MEASURE_WARNING,
                                                        Some("Too few beats"),
                                                    ),
                                                    Some(std::cmp::Ordering::Greater) => (
                                                        theme::MEASURE_WARNING,
                                                        Some("Too many beats"),
                                                    ),
                                                    Some(std::cmp::Ordering::Equal) => {
                                                        (Color32::WHITE, None)
                                                    }
                                                    None => (
                                                        theme::MEASURE_WARNING,
                                                        Some("Invalid duration"),
                                                    ),
                                                };
                                                Frame::new()
                                                    .fill(fill)
                                                    .stroke(Stroke::new(
                                                        1.0,
                                                        Color32::from_rgb(225, 225, 216),
                                                    ))
                                                    .corner_radius(egui::CornerRadius::same(5))
                                                    .inner_margin(egui::Margin::symmetric(6, 8))
                                                    .show(ui, |ui| {
                                                        ui.vertical(|ui| {
                                                            ui.set_width(measure_width);
                                                            let header = ui.horizontal_wrapped(|ui| {
                                                                drag_handle(ui, ChartDrag::Measure { section: section_index, measure: measure_index }, "Drag to move this measure");
                                                                ui.selectable_label(
                                                                    self.measure_selection
                                                                        == Some((
                                                                            section_index,
                                                                            measure_index,
                                                                        )),
                                                                    RichText::new(format!(
                                                                        "MEASURE {}",
                                                                        measure_index + 1
                                                                    ))
                                                                    .small()
                                                                    .color(theme::PAPER_MUTED),
                                                                )
                                                            });
                                                            chart_drop_target(
                                                                ui,
                                                                header.response.rect,
                                                                ChartDrag::Measure { section: section_index, measure: measure_index },
                                                                ChartDrag::Measure { section: section_index, measure: measure_index + 1 },
                                                                false,
                                                                &mut drop_target,
                                                            );
                                                            if header.inner.clicked() {
                                                                self.measure_selection = Some((
                                                                    section_index,
                                                                    measure_index,
                                                                ));
                                                                self.selection = None;
                                                                self.controls_tab = ControlsTab::Measure;
                                                            }
                                                            if let Some(status_label) = status_label
                                                            {
                                                                ui.label(
                                                                    RichText::new(status_label)
                                                                        .small()
                                                                        .color(theme::PAPER_INK),
                                                                );
                                                            }
                                                            if let Some(callout) = &measure.callout
                                                            {
                                                                ui.label(
                                                                    RichText::new(format!(
                                                                        "Callout: {}",
                                                                        if callout.svg_enabled { "SVG" } else { &callout.text }
                                                                    ))
                                                                    .small()
                                                                    .color(theme::PAPER_INK),
                                                                );
                                                            }
                                                            if measure.line_break_before {
                                                                ui.label(
                                                                    RichText::new("↵ New line")
                                                                        .small()
                                                                        .color(theme::PAPER_MUTED),
                                                                );
                                                            }
                                                            if ending_open {
                                                                let numbers = measure
                                                                    .ending_start
                                                                    .iter()
                                                                    .map(u16::to_string)
                                                                    .collect::<Vec<_>>()
                                                                    .join(", ");
                                                                let start = if numbers.is_empty() {
                                                                    "─".to_owned()
                                                                } else {
                                                                    format!("┌ {numbers}.")
                                                                };
                                                                let end = if measure.ending_end {
                                                                    " ─┘"
                                                                } else {
                                                                    " ─"
                                                                };
                                                                ui.label(
                                                                    RichText::new(format!(
                                                                        "{start}{end}"
                                                                    ))
                                                                    .color(theme::PAPER_INK),
                                                                );
                                                            }
                                                            let groups = triplet_groups(&measure.chords);
                                                            let mut draw_chords = |ui: &mut egui::Ui| ui.horizontal_wrapped(|ui| {
                                                                if measure.open_repeat {
                                                                    ui.label(
                                                                        RichText::new("|:")
                                                                            .size(22.0)
                                                                            .color(
                                                                                theme::PAPER_INK,
                                                                            ),
                                                                    );
                                                                }
                                                                if measure.coda {
                                                                    ui.label(
                                                                        RichText::new("⊕")
                                                                            .size(22.0)
                                                                            .color(
                                                                                theme::PAPER_INK,
                                                                            ),
                                                                    );
                                                                }
                                                                let mut chord_index = 0;
                                                                while chord_index < measure.chords.len() {
                                                                    if let Some(group) = groups.iter().find(|group| group.start == chord_index) {
                                                                        let selected = self.selection
                                                                            .filter(|selection| selection.section == section_index && selection.measure == measure_index && group.contains(&selection.chord))
                                                                            .map(|selection| selection.chord - group.start);
                                                                        let (clicked, target) = triplet_group_buttons(ui, &measure.chords[group.clone()], selected, &chart_options, &chart_key, scroll_to_selection, |ui, index, response| {
                                                                            chord_drag_target(ui, response, Selection { section: section_index, measure: measure_index, chord: group.start + index }, &mut drop_target);
                                                                        });
                                                                        if target.is_some() {
                                                                            scroll_target = target;
                                                                        }
                                                                        if let Some(clicked) = clicked {
                                                                            self.selection = Some(Selection { section: section_index, measure: measure_index, chord: group.start + clicked });
                                                                            self.measure_selection = Some((section_index, measure_index));
                                                                            self.controls_tab = ControlsTab::Chord;
                                                                        }
                                                                        chord_index = group.end;
                                                                        continue;
                                                                    }
                                                                    let chord = &measure.chords[chord_index];
                                                                    let selection = Selection {
                                                                        section: section_index,
                                                                        measure: measure_index,
                                                                        chord: chord_index,
                                                                    };
                                                                    let response = chord_button(
                                                                        ui,
                                                                        chord,
                                                                        self.selection
                                                                            == Some(selection),
                                                                        &chart_options,
                                                                        &chart_key,
                                                                    );
                                                                    chord_drag_target(ui, &response, selection, &mut drop_target);
                                                                    if scroll_to_selection && self.selection == Some(selection) {
                                                                        scroll_target = Some(response.rect);
                                                                        response.scroll_to_me(None);
                                                                    }
                                                                    if response.clicked() {
                                                                        self.selection =
                                                                            Some(selection);
                                                                        self.measure_selection =
                                                                            Some((
                                                                                section_index,
                                                                                measure_index,
                                                                            ));
                                                                        self.controls_tab = ControlsTab::Chord;
                                                                    }
                                                                    chord_index += 1;
                                                                }
                                                                if measure.chords.is_empty() {
                                                                    let response = ui.button("+ Chord");
                                                                    let target = ChartDrag::Chord(Selection { section: section_index, measure: measure_index, chord: 0 });
                                                                    chart_drop_target(ui, response.rect, target, target, false, &mut drop_target);
                                                                    if response.clicked() {
                                                                        add_empty_chord = Some(measure_index);
                                                                    }
                                                                }
                                                                if measure.close_repeat {
                                                                    ui.label(
                                                                        RichText::new(
                                                                            editor_repeat_label(
                                                                                measure,
                                                                            ),
                                                                        )
                                                                        .size(22.0)
                                                                        .color(theme::PAPER_INK),
                                                                    );
                                                                }
                                                            });
                                                            if groups.is_empty() {
                                                                draw_chords(ui);
                                                            } else {
                                                                egui::ScrollArea::horizontal()
                                                                    .id_salt(("measure_chords", section_index, measure_index))
                                                                    .show(ui, |ui| {
                                                                        ui.set_max_width(measure_width);
                                                                        draw_chords(ui);
                                                                        scroll_during_drag(ui, false);
                                                                    });
                                                            }
                                                        });
                                                        if measure.ending_end {
                                                            ending_open = false;
                                                        }
                                                    });
                                                column_index += 1;
                                                if has_group_gutter && column_index == 4 {
                                                    ui.allocate_exact_size(
                                                        Vec2::new(group_gutter, 1.0),
                                                        Sense::hover(),
                                                    );
                                                }
                                                if column_index == columns {
                                                    ui.end_row();
                                                    column_index = 0;
                                                }
                                            }
                                        });
                                    if add_measure {
                                        self.chart.add_measure(section_index);
                                    }
                                    if let Some(measure_index) = add_empty_chord {
                                        self.chart.sections[section_index].measures[measure_index]
                                            .chords
                                            .push(ChordEvent {
                                                chord: ChordSymbol::Degree {
                                                    root: ScaleDegree::new(
                                                        Degree::One,
                                                        Accidental::Natural,
                                                    ),
                                                    quality: ChordQuality::Major,
                                                    bass: None,
                                                },
                                                duration: BeatDuration::new(1, 1)
                                                    .expect("one beat is valid"),
                                                callout: None,
                                                marking: ChordMarking::None,
                                            });
                                        self.selection = Some(Selection {
                                            section: section_index,
                                            measure: measure_index,
                                            chord: 0,
                                        });
                                        self.measure_selection =
                                            Some((section_index, measure_index));
                                        self.controls_tab = ControlsTab::Chord;
                                    }
                                    if section_index + 1 < self.chart.sections.len() {
                                        ui.add_space(20.0);
                                        ui.separator();
                                        ui.add_space(16.0);
                                    }
                                }
                            });
                        if let Some(rect) = scroll_target {
                            ui.scroll_to_rect(rect, None);
                        }
                        scroll_during_drag(ui, true);
                    });
            });
        if ui.input(|input| input.pointer.any_released())
            && let Some(target) = drop_target
            && let Some(source) = egui::DragAndDrop::take_payload::<ChartDrag>(ui.ctx())
        {
            self.move_chart_item(*source, target);
            ui.ctx().request_repaint();
        }
    }

    fn show_controls(&mut self, ui: &mut egui::Ui) {
        Frame::new()
            .fill(theme::PANEL)
            .inner_margin(12)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    ui.spacing_mut().button_padding.x = 5.0;
                    ui.horizontal_wrapped(|ui| {
                        for (tab, label) in [
                            (ControlsTab::Chart, "Chart"),
                            (ControlsTab::Chord, "Chord"),
                            (ControlsTab::Measure, "Measure"),
                            (ControlsTab::Options, "Options"),
                        ] {
                            ui.selectable_value(
                                &mut self.controls_tab,
                                tab,
                                RichText::new(label).small(),
                            );
                        }
                    });
                });
                ui.add_space(4.0);
                ui.separator();
                ui.add_space(8.0);
                egui::ScrollArea::vertical()
                    .id_salt(("controls_scroll", self.controls_tab))
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.controls_tab {
                        ControlsTab::Chart => {
                            ui.label(
                                RichText::new("CHART SETTINGS")
                                    .small()
                                    .strong()
                                    .color(theme::ACCENT),
                            );
                            ui.label("Title");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.chart.metadata.title)
                                    .desired_width(ui.available_width()),
                            );
                            show_metadata(ui, &mut self.chart.metadata);
                            ui.add_space(8.0);
                            if ui.button("+ Add section").clicked() {
                                self.chart.add_section();
                            }
                        }
                        ControlsTab::Chord => self.show_chord_editor(ui),
                        ControlsTab::Measure => self.show_measure_editor(ui),
                        ControlsTab::Options => {
                            if let Some(index) = show_chart_options(
                                ui,
                                &mut self.chart.options,
                                &mut self.chart.page_svgs,
                                &mut self.options_tab,
                            ) {
                                self.pending = Some(PendingFile::OpenSvg(
                                    file_io::open_svg(ui.ctx().clone()),
                                    SvgTarget::Page(index),
                                ));
                            }
                        }
                    });
            });
    }

    fn show_chord_editor(&mut self, ui: &mut egui::Ui) {
        let Some(selection) = self.selection else {
            ui.label(
                RichText::new("CHORD EDITOR")
                    .small()
                    .strong()
                    .color(theme::ACCENT),
            );
            ui.add_space(6.0);
            ui.label(RichText::new("Select a chord in the chart to edit it.").color(theme::INK));
            return;
        };
        let Some(measure) = self
            .chart
            .sections
            .get_mut(selection.section)
            .and_then(|section| section.measures.get_mut(selection.measure))
        else {
            self.selection = None;
            return;
        };
        let Some(event) = measure.chords.get_mut(selection.chord) else {
            self.selection = None;
            return;
        };

        ui.label(
            RichText::new("CHORD EDITOR")
                .small()
                .strong()
                .color(theme::ACCENT),
        );
        ui.label(
            RichText::new(format!(
                "Section {}  /  Measure {}",
                selection.section + 1,
                selection.measure + 1
            ))
            .size(18.0)
            .strong()
            .color(theme::INK),
        );
        ui.add_space(6.0);
        let mut no_chord = matches!(event.chord, ChordSymbol::NoChord);
        if ui.checkbox(&mut no_chord, "No chord").changed() {
            event.chord = if no_chord {
                ChordSymbol::NoChord
            } else {
                ChordSymbol::Degree {
                    root: ScaleDegree::new(Degree::One, Accidental::Natural),
                    quality: ChordQuality::Major,
                    bass: None,
                }
            };
        }
        if let ChordSymbol::Degree {
            root,
            quality,
            bass,
        } = &mut event.chord
        {
            ui.label("Root and quality");
            ui.horizontal_wrapped(|ui| {
                degree_editor(ui, "root", root);
                egui::ComboBox::from_id_salt("quality")
                    .selected_text(chord_quality_label(*quality))
                    .show_ui(ui, |ui| {
                        for item in [
                            ChordQuality::Major,
                            ChordQuality::Minor,
                            ChordQuality::Diminished,
                            ChordQuality::Diminished7,
                            ChordQuality::HalfDiminished7,
                            ChordQuality::Augmented,
                            ChordQuality::Dominant7,
                            ChordQuality::Dominant7Sus4,
                            ChordQuality::Major7,
                            ChordQuality::Minor7,
                            ChordQuality::Sus2,
                            ChordQuality::Sus4,
                            ChordQuality::Add2,
                            ChordQuality::Add4,
                            ChordQuality::Add6,
                            ChordQuality::Add9,
                            ChordQuality::Six,
                            ChordQuality::Minor6,
                            ChordQuality::SixeAddNine,
                            ChordQuality::Nine,
                            ChordQuality::Minor9,
                            ChordQuality::Major9,
                            ChordQuality::SevenSharp9,
                            ChordQuality::SevenFlat9,
                            ChordQuality::Eleventh,
                            ChordQuality::Minor11th,
                            ChordQuality::Thirteenth,
                            ChordQuality::Minor13th,
                            ChordQuality::Power,
                        ] {
                            ui.selectable_value(quality, item, chord_quality_label(item));
                        }
                    });
            });
            let mut has_bass = bass.is_some();
            if ui.checkbox(&mut has_bass, "Slash bass").changed() {
                *bass = has_bass.then_some(ScaleDegree::new(Degree::One, Accidental::Natural));
            }
            if let Some(bass) = bass {
                ui.horizontal_wrapped(|ui| degree_editor(ui, "bass", bass));
            }
        }
        ui.label("Chord marking:");
        ui.horizontal_wrapped(|ui| {
            for marking in [
                ChordMarking::None,
                ChordMarking::Choke,
                ChordMarking::Push,
                ChordMarking::Hold,
            ] {
                ui.selectable_value(&mut event.marking, marking, format!("{marking:?}"));
            }
        });
        if callout_editor(ui, "Chord callout", &mut event.callout) {
            self.pending = Some(PendingFile::OpenSvg(
                file_io::open_svg(ui.ctx().clone()),
                SvgTarget::Chord(selection),
            ));
        }
        ui.label("Duration (quarter-note beats):");
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::DragValue::new(&mut event.duration.numerator).range(1..=64));
            ui.label("/");
            ui.add(egui::DragValue::new(&mut event.duration.denominator).range(1..=64));
        });
        ui.label("Note value:");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let current = matching_preset(event.duration);
            for preset in &DURATION_PRESETS {
                let selected = current.is_some_and(|(current, _)| current.glyph == preset.glyph);
                if duration_preset_button(ui, preset, selected).clicked() {
                    let modifier =
                        current.map_or(DurationModifier::Plain, |(_, modifier)| modifier);
                    event.duration = preset_duration(preset, modifier);
                }
            }
        });
        ui.label("Note modifier:");
        ui.horizontal_wrapped(|ui| {
            if let Some((preset, current)) = matching_preset(event.duration) {
                for (modifier, label) in [
                    (DurationModifier::Plain, "Normal"),
                    (DurationModifier::Dotted, "Dotted"),
                    (DurationModifier::Triplet, "Triplet"),
                ] {
                    if ui.selectable_label(current == modifier, label).clicked() {
                        event.duration = preset_duration(preset, modifier);
                    }
                }
            } else {
                ui.label("Choose a note value to apply a modifier.");
            }
        });
        let mut remove_chord = false;
        ui.horizontal(|ui| {
            if ui.button("+ Chord").clicked() {
                measure.chords.push(ChordEvent {
                    chord: ChordSymbol::Degree {
                        root: ScaleDegree::new(Degree::One, Accidental::Natural),
                        quality: ChordQuality::Major,
                        bass: None,
                    },
                    duration: BeatDuration::new(1, 1).expect("one beat is valid"),
                    callout: None,
                    marking: ChordMarking::None,
                });
                self.selection = Some(Selection {
                    chord: measure.chords.len() - 1,
                    ..selection
                });
            }
            if ui.button("Remove chord").clicked() {
                remove_chord = true;
            }
        });
        if remove_chord {
            self.remove_selected_chord();
        }
        let issues = self.chart.validate();
        if !issues.is_empty() {
            ui.colored_label(
                Color32::LIGHT_RED,
                "Chart has validation issues; save will show details.",
            );
        }
    }

    fn show_measure_editor(&mut self, ui: &mut egui::Ui) {
        let Some((section, measure_index)) = self.measure_selection else {
            ui.label(RichText::new("Select a measure to edit its markers.").color(theme::MUTED));
            return;
        };
        let Some(measure) = self
            .chart
            .sections
            .get_mut(section)
            .and_then(|section| section.measures.get_mut(measure_index))
        else {
            self.measure_selection = None;
            return;
        };
        ui.label(
            RichText::new(format!("MEASURE {} OPTIONS", measure_index + 1))
                .small()
                .strong()
                .color(theme::ACCENT),
        );
        ui.checkbox(&mut measure.open_repeat, "Open repeat");
        ui.checkbox(&mut measure.close_repeat, "Close repeat");
        if measure.close_repeat {
            ui.horizontal_wrapped(|ui| {
                ui.label("Total times played");
                ui.add(egui::DragValue::new(&mut measure.repeat_count).range(1..=u16::MAX));
            });
        }
        ui.checkbox(&mut measure.coda, "Coda at start");
        ui.checkbox(&mut measure.line_break_before, "New line before measure");
        ui.add_space(8.0);
        let mut start = !measure.ending_start.is_empty();
        if ui.checkbox(&mut start, "Ending starts here").changed() {
            measure.ending_start = if start { vec![1] } else { Vec::new() };
        }
        if start {
            ui.horizontal_wrapped(|ui| {
                let mut remove = None;
                let removable = measure.ending_start.len() > 1;
                for (index, number) in measure.ending_start.iter_mut().enumerate() {
                    ui.add(egui::DragValue::new(number).range(1..=u16::MAX));
                    if removable && ui.small_button("−").clicked() {
                        remove = Some(index);
                    }
                }
                if let Some(index) = remove {
                    measure.ending_start.remove(index);
                }
                if ui.small_button("+ Number").clicked() {
                    measure.ending_start.push(1);
                }
            });
        }
        ui.checkbox(&mut measure.ending_end, "Ending ends here");
        ui.label(
            RichText::new("Mark the start and end of each ending within the same section.")
                .small()
                .color(theme::MUTED),
        );
        if callout_editor(ui, "Measure callout", &mut measure.callout) {
            self.pending = Some(PendingFile::OpenSvg(
                file_io::open_svg(ui.ctx().clone()),
                SvgTarget::Measure(section, measure_index),
            ));
        }
        if ui.button("Remove measure").clicked() {
            self.remove_selected_measure();
        }
    }

    fn remove_selected_chord(&mut self) {
        let Some(selection) = self.selection else {
            return;
        };
        let Some(measure) = self
            .chart
            .sections
            .get_mut(selection.section)
            .and_then(|section| section.measures.get_mut(selection.measure))
        else {
            self.selection = None;
            return;
        };
        if selection.chord >= measure.chords.len() {
            self.selection = None;
            return;
        }
        measure.chords.remove(selection.chord);
        self.selection = if measure.chords.is_empty() {
            None
        } else {
            Some(Selection {
                chord: selection.chord.min(measure.chords.len() - 1),
                ..selection
            })
        };
    }

    fn move_chart_item(&mut self, source: ChartDrag, target: ChartDrag) {
        match (source, target) {
            (ChartDrag::Chord(from), ChartDrag::Chord(to)) => {
                let source_measure = self
                    .chart
                    .sections
                    .get(from.section)
                    .and_then(|section| section.measures.get(from.measure));
                let target_measure = self
                    .chart
                    .sections
                    .get(to.section)
                    .and_then(|section| section.measures.get(to.measure));
                if !source_measure.is_some_and(|measure| from.chord < measure.chords.len())
                    || !target_measure.is_some_and(|measure| to.chord <= measure.chords.len())
                {
                    self.status = Some((
                        true,
                        "Cannot move chord: the source or destination no longer exists.".to_owned(),
                    ));
                    return;
                }
                let same_measure = from.section == to.section && from.measure == to.measure;
                let index = to.chord - usize::from(same_measure && from.chord < to.chord);
                if same_measure && from.chord == index {
                    return;
                }
                let chord = self.chart.sections[from.section].measures[from.measure]
                    .chords
                    .remove(from.chord);
                self.chart.sections[to.section].measures[to.measure]
                    .chords
                    .insert(index, chord);
                self.selection = Some(Selection { chord: index, ..to });
                self.measure_selection = Some((to.section, to.measure));
                self.controls_tab = ControlsTab::Chord;
            }
            (
                ChartDrag::Measure {
                    section: from_section,
                    measure: from,
                },
                ChartDrag::Measure {
                    section: to_section,
                    measure: to,
                },
            ) => {
                let source_section = self.chart.sections.get(from_section);
                let target_section = self.chart.sections.get(to_section);
                if !source_section.is_some_and(|section| from < section.measures.len())
                    || !target_section.is_some_and(|section| to <= section.measures.len())
                {
                    self.status = Some((
                        true,
                        "Cannot move measure: the source or destination no longer exists."
                            .to_owned(),
                    ));
                    return;
                }
                let same_section = from_section == to_section;
                let index = to - usize::from(same_section && from < to);
                if same_section && from == index {
                    return;
                }
                let selected_chord = self
                    .selection
                    .filter(|selection| {
                        selection.section == from_section && selection.measure == from
                    })
                    .map(|selection| selection.chord);
                let measure = self.chart.sections[from_section].measures.remove(from);
                self.chart.sections[to_section]
                    .measures
                    .insert(index, measure);
                self.selection = selected_chord.map(|chord| Selection {
                    section: to_section,
                    measure: index,
                    chord,
                });
                self.measure_selection = Some((to_section, index));
                self.controls_tab = if self.selection.is_some() {
                    ControlsTab::Chord
                } else {
                    ControlsTab::Measure
                };
            }
            (ChartDrag::Section(from), ChartDrag::Section(to)) => {
                if from >= self.chart.sections.len() || to > self.chart.sections.len() {
                    self.status = Some((
                        true,
                        "Cannot move section: the source or destination no longer exists."
                            .to_owned(),
                    ));
                    return;
                }
                let index = to - usize::from(from < to);
                if from == index {
                    return;
                }
                let section = self.chart.sections.remove(from);
                self.chart.sections.insert(index, section);
                if let Some(selection) = &mut self.selection {
                    selection.section = reordered_index(selection.section, from, index);
                }
                if let Some((section, _)) = &mut self.measure_selection {
                    *section = reordered_index(*section, from, index);
                }
            }
            _ => {
                self.status = Some((
                    true,
                    "Cannot drop this item at that destination.".to_owned(),
                ));
                return;
            }
        }

        let issues = self.chart.validate();
        self.status = if issues.is_empty() {
            None
        } else {
            let details = issues
                .iter()
                .take(3)
                .map(|issue| format!("{}: {}", issue.path, issue.message))
                .collect::<Vec<_>>()
                .join("\n");
            let more = if issues.len() > 3 {
                "\nSee save for remaining issues."
            } else {
                ""
            };
            Some((
                true,
                format!(
                    "Move completed. Fix chart validation issues before saving:\n{details}{more}"
                ),
            ))
        };
    }

    fn arrow_chord_shortcut(&mut self, selection: Selection, right: bool, insert: bool) {
        let Some(measure) = self
            .chart
            .sections
            .get_mut(selection.section)
            .and_then(|section| section.measures.get_mut(selection.measure))
        else {
            self.selection = None;
            return;
        };
        let Some(event) = measure.chords.get(selection.chord) else {
            self.selection = None;
            return;
        };

        if insert {
            let chord = ChordEvent {
                chord: event.chord.clone(),
                duration: event.duration,
                marking: event.marking,
                callout: None,
            };
            let index = selection.chord + usize::from(right);
            measure.chords.insert(index, chord);
            self.selection = Some(Selection {
                chord: index,
                ..selection
            });
        } else {
            let chords = self
                .chart
                .sections
                .iter()
                .enumerate()
                .flat_map(|(section, value)| {
                    value
                        .measures
                        .iter()
                        .enumerate()
                        .flat_map(move |(measure, value)| {
                            (0..value.chords.len()).map(move |chord| Selection {
                                section,
                                measure,
                                chord,
                            })
                        })
                });
            let next = if right {
                chords.skip_while(|item| *item != selection).nth(1)
            } else {
                chords.take_while(|item| *item != selection).last()
            };
            if let Some(next) = next {
                self.selection = Some(next);
            }
        }
        if let Some(selected) = self.selection {
            self.measure_selection = Some((selected.section, selected.measure));
            self.scroll_to_selection = true;
        }
    }

    fn handle_chord_shortcuts(&mut self, context: &egui::Context) {
        if self.selection.is_none()
            || egui::DragAndDrop::has_any_payload(context)
            || self.pending.is_some()
            || self.confirm_open
            || self.confirm_close
            || context.text_edit_focused()
            || egui::Popup::is_any_open(context)
        {
            return;
        }
        let keys = context.input_mut(|input| {
            let mut keys = Vec::new();
            input.events.retain(|event| {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } = event
                    && ((*modifiers == egui::Modifiers::NONE
                        && matches!(
                            key,
                            egui::Key::Delete
                                | egui::Key::ArrowLeft
                                | egui::Key::ArrowRight
                                | egui::Key::Num1
                                | egui::Key::Num2
                                | egui::Key::Num3
                                | egui::Key::Num4
                                | egui::Key::Num5
                                | egui::Key::Num6
                                | egui::Key::Num7
                                | egui::Key::M
                                | egui::Key::D
                                | egui::Key::A
                                | egui::Key::S
                                | egui::Key::P
                        ))
                        || (*modifiers == egui::Modifiers::SHIFT
                            && matches!(
                                key,
                                egui::Key::M | egui::Key::ArrowLeft | egui::Key::ArrowRight
                            )))
                {
                    keys.push((*key, *modifiers));
                    return false;
                }
                true
            });
            keys
        });
        for (key, modifiers) in keys {
            if key == egui::Key::Delete {
                self.remove_selected_chord();
                context.request_repaint();
                continue;
            }
            let Some(selection) = self.selection else {
                break;
            };
            if matches!(key, egui::Key::ArrowLeft | egui::Key::ArrowRight) {
                self.arrow_chord_shortcut(
                    selection,
                    key == egui::Key::ArrowRight,
                    modifiers == egui::Modifiers::SHIFT,
                );
                context.request_repaint();
                continue;
            }
            let Some(event) = self
                .chart
                .sections
                .get_mut(selection.section)
                .and_then(|section| section.measures.get_mut(selection.measure))
                .and_then(|measure| measure.chords.get_mut(selection.chord))
            else {
                self.selection = None;
                break;
            };
            if let Some(qualities) = chord_quality_shortcut(key, modifiers) {
                if let ChordSymbol::Degree { quality, .. } = &mut event.chord {
                    let next = qualities
                        .iter()
                        .position(|candidate| candidate == quality)
                        .map_or(0, |index| (index + 1) % qualities.len());
                    *quality = qualities[next];
                    context.request_repaint();
                }
                continue;
            }
            let degree = match key {
                egui::Key::Num1 => Degree::One,
                egui::Key::Num2 => Degree::Two,
                egui::Key::Num3 => Degree::Three,
                egui::Key::Num4 => Degree::Four,
                egui::Key::Num5 => Degree::Five,
                egui::Key::Num6 => Degree::Six,
                egui::Key::Num7 => Degree::Seven,
                _ => continue,
            };
            match &mut event.chord {
                ChordSymbol::Degree { root, .. } if root.degree == degree => {
                    root.accidental = match root.accidental {
                        Accidental::Natural => Accidental::Flat,
                        Accidental::Flat => Accidental::Sharp,
                        Accidental::Sharp => Accidental::Natural,
                    };
                }
                ChordSymbol::Degree { root, .. } => {
                    *root = ScaleDegree::new(degree, Accidental::Natural)
                }
                ChordSymbol::NoChord => {
                    event.chord = ChordSymbol::Degree {
                        root: ScaleDegree::new(degree, Accidental::Natural),
                        quality: ChordQuality::Major,
                        bass: None,
                    }
                }
            }
            context.request_repaint();
        }
    }

    fn remove_selected_measure(&mut self) {
        let Some((section_index, measure_index)) = self.measure_selection else {
            self.status = Some((true, "Select a measure before removing it.".to_owned()));
            return;
        };
        let Some(section) = self.chart.sections.get_mut(section_index) else {
            self.status = Some((true, "The selected section no longer exists.".to_owned()));
            self.measure_selection = None;
            self.selection = None;
            return;
        };
        if measure_index >= section.measures.len() {
            self.status = Some((true, "The selected measure no longer exists.".to_owned()));
            self.measure_selection = None;
            self.selection = None;
            return;
        }
        section.measures.remove(measure_index);
        self.measure_selection = None;
        self.selection = None;
        let ending_issues: Vec<_> = self
            .chart
            .validate()
            .into_iter()
            .filter(|issue| {
                issue
                    .path
                    .starts_with(&format!("sections[{section_index}]."))
                    && issue.message.contains("ending")
            })
            .map(|issue| format!("{}: {}", issue.path, issue.message))
            .collect();
        self.status = if ending_issues.is_empty() {
            Some((false, "Measure removed.".to_owned()))
        } else {
            Some((
                true,
                format!(
                    "Measure removed. Fix the ending markers before saving:\n{}",
                    ending_issues.join("\n")
                ),
            ))
        };
    }

    fn show_workspace(&mut self, ui: &mut egui::Ui) {
        let available = ui.available_width();
        let max_controls = (available - 280.0).max(0.0);
        let min_controls = 250.0_f32.min(max_controls);
        egui::Panel::right("controls_panel")
            .default_size((available / 2.0).clamp(min_controls, max_controls))
            .size_range(min_controls..=max_controls)
            .resizable(true)
            .show(ui, |ui| self.show_controls(ui));
        if self.preview_open {
            let available = ui.available_height();
            let max_preview = (available - 160.0).max(0.0);
            let min_preview = 120.0_f32.min(max_preview);
            egui::Panel::bottom("preview_panel")
                .default_size((available * 0.4).clamp(min_preview, max_preview))
                .size_range(min_preview..=max_preview)
                .resizable(true)
                .show(ui, |ui| self.show_preview(ui));
        }
        self.show_chart(ui);
    }

    fn show_preview(&mut self, ui: &mut egui::Ui) {
        if !self.preview_open {
            return;
        }
        if self.preview_chart.as_ref() != Some(&self.chart) {
            self.preview_chart = Some(self.chart.clone());
            let issues = self.chart.validate();
            let result = if issues.is_empty() {
                svg::render_pages(&self.chart).and_then(|pages| {
                    pages
                        .iter()
                        .map(|svg| rasterize_preview(svg))
                        .collect::<Result<Vec<_>, _>>()
                })
            } else {
                Err(issues
                    .iter()
                    .map(|issue| format!("{}: {}", issue.path, issue.message))
                    .collect::<Vec<_>>()
                    .join("\n"))
            };
            match result {
                Ok(images) => {
                    self.preview_textures = images
                        .into_iter()
                        .enumerate()
                        .map(|(index, image)| {
                            ui.ctx().load_texture(
                                format!("chart-preview-{index}"),
                                image,
                                egui::TextureOptions::LINEAR,
                            )
                        })
                        .collect();
                    self.preview_error = None;
                }
                Err(error) => {
                    self.preview_textures.clear();
                    self.preview_error = Some(error);
                }
            }
        }
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("CHART PREVIEW")
                    .small()
                    .strong()
                    .color(theme::ACCENT),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Close").clicked() {
                    self.preview_open = false;
                }
            });
        });
        ui.separator();
        egui::ScrollArea::both()
            .id_salt("preview_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if let Some(error) = &self.preview_error {
                    ui.colored_label(
                        Color32::LIGHT_RED,
                        format!("Cannot preview chart:\n{error}"),
                    );
                } else {
                    for texture in &self.preview_textures {
                        let scale = ui.available_width() / texture.size_vec2().x;
                        ui.image((texture.id(), texture.size_vec2() * scale));
                        ui.add_space(12.0);
                    }
                }
            });
    }

    fn show_confirmations(&mut self, context: &egui::Context) {
        if self.confirm_open {
            egui::Window::new("Discard unsaved changes?")
                .collapsible(false)
                .resizable(false)
                .show(context, |ui| {
                    ui.label("Opening another chart replaces your unsaved edits.");
                    ui.horizontal(|ui| {
                        if ui.button("Discard and open...").clicked() {
                            self.start_open(context);
                        }
                        if ui.button("Cancel").clicked() {
                            self.confirm_open = false;
                        }
                    });
                });
        }
        if self.confirm_close {
            egui::Window::new("Close without saving?")
                .collapsible(false)
                .resizable(false)
                .show(context, |ui| {
                    ui.label("Your chart has unsaved changes.");
                    ui.horizontal(|ui| {
                        if ui.button("Discard and close").clicked() {
                            self.confirm_close = false;
                            self.force_close = true;
                            context.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if ui.button("Cancel").clicked() {
                            self.confirm_close = false;
                        }
                    });
                });
        }
    }
}

fn editor_repeat_label(measure: &Measure) -> String {
    if measure.repeat_count > 1 {
        format!(":| ×{}", measure.repeat_count)
    } else {
        ":|".to_owned()
    }
}

fn svg_source_editor(ui: &mut egui::Ui, source: &mut String) -> bool {
    let open = ui.button("Open SVG...").clicked();
    ui.label("SVG markup");
    ui.add(
        egui::TextEdit::multiline(source)
            .desired_rows(3)
            .desired_width(ui.available_width()),
    );
    open
}

fn callout_editor(ui: &mut egui::Ui, label: &str, callout: &mut Option<Callout>) -> bool {
    ui.push_id(label, |ui| {
        let mut open = false;
        let mut enabled = callout.is_some();
        if ui.checkbox(&mut enabled, label).changed() {
            *callout = enabled.then(Callout::default);
        }
        if let Some(callout) = callout {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut callout.svg_enabled, false, "Text");
                ui.selectable_value(&mut callout.svg_enabled, true, "SVG");
            });
            if callout.svg_enabled {
                let svg = callout.svg.get_or_insert_with(CalloutSvg::default);
                open = svg_source_editor(ui, &mut svg.source);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Width");
                    ui.add(egui::DragValue::new(&mut svg.width).range(1..=1000));
                    ui.label("Height");
                    ui.add(egui::DragValue::new(&mut svg.height).range(1..=1000));
                    ui.label("SVG units");
                });
            } else {
                ui.add(
                    egui::TextEdit::multiline(&mut callout.text)
                        .desired_rows(2)
                        .desired_width(ui.available_width()),
                );
            }
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut callout.placement, CalloutPlacement::Above, "Above");
                ui.selectable_value(&mut callout.placement, CalloutPlacement::Below, "Below");
                if !callout.svg_enabled {
                    ui.checkbox(&mut callout.boxed, "Boxed");
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("X offset");
                ui.add(egui::DragValue::new(&mut callout.x_offset));
                ui.label("Y offset");
                ui.add(egui::DragValue::new(&mut callout.y_offset));
                ui.label("SVG units");
            });
        }
        open
    })
    .inner
}

fn show_metadata(ui: &mut egui::Ui, metadata: &mut ChartMetadata) {
    ui.label("Composer");
    let mut composer = metadata.composer.clone().unwrap_or_default();
    if ui
        .add(
            egui::TextEdit::singleline(&mut composer)
                .id(egui::Id::new("chart_composer"))
                .hint_text("Optional")
                .desired_width(ui.available_width()),
        )
        .changed()
    {
        metadata.composer = if composer.is_empty() {
            None
        } else {
            Some(composer)
        };
    }

    ui.label("Key");
    ui.horizontal_wrapped(|ui| {
        let key = &mut metadata.preferred_key;
        egui::ComboBox::from_id_salt("key_letter")
            .selected_text(format!("{:?}", key.tonic.letter))
            .show_ui(ui, |ui| {
                for letter in [
                    Letter::C,
                    Letter::D,
                    Letter::E,
                    Letter::F,
                    Letter::G,
                    Letter::A,
                    Letter::B,
                ] {
                    ui.selectable_value(&mut key.tonic.letter, letter, format!("{letter:?}"));
                }
            });
        egui::ComboBox::from_id_salt("key_accidental")
            .selected_text(match key.tonic.accidental {
                Accidental::Natural => "Natural",
                Accidental::Sharp => "Sharp",
                Accidental::Flat => "Flat",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut key.tonic.accidental, Accidental::Natural, "Natural");
                ui.selectable_value(&mut key.tonic.accidental, Accidental::Sharp, "Sharp");
                ui.selectable_value(&mut key.tonic.accidental, Accidental::Flat, "Flat");
            });
    });
    ui.label("Time signature")
        .on_hover_text("Changing the time signature does not change existing chord durations.");
    ui.horizontal_wrapped(|ui| {
        ui.add(egui::DragValue::new(&mut metadata.time_signature.numerator).range(1..=u16::MAX));
        ui.label("/");
        egui::ComboBox::from_id_salt("time_signature_denominator")
            .selected_text(metadata.time_signature.denominator.to_string())
            .show_ui(ui, |ui| {
                for power in 0..=15 {
                    let denominator = 1_u16 << power;
                    ui.selectable_value(
                        &mut metadata.time_signature.denominator,
                        denominator,
                        denominator.to_string(),
                    );
                }
            });
    });
    let mut has_tempo = metadata.tempo.is_some();
    if ui.checkbox(&mut has_tempo, "Tempo").changed() {
        metadata.tempo = has_tempo.then_some(Tempo {
            beats_per_minute: 120,
            beat_unit: NoteValue::Quarter,
        });
    }
    ui.horizontal_wrapped(|ui| {
        if let Some(tempo) = &mut metadata.tempo {
            ui.add(egui::DragValue::new(&mut tempo.beats_per_minute).range(1..=u16::MAX));
            ui.label("BPM");
            let note_name = |note| match note {
                NoteValue::Whole => "Whole",
                NoteValue::Half => "Half",
                NoteValue::Quarter => "Quarter",
                NoteValue::Eighth => "Eighth",
                NoteValue::Sixteenth => "Sixteenth",
                NoteValue::ThirtySecond => "Thirty-second",
            };
            egui::ComboBox::from_id_salt("tempo_beat_unit")
                .selected_text(format!("{} note", note_name(tempo.beat_unit)))
                .show_ui(ui, |ui| {
                    for note in [
                        NoteValue::Whole,
                        NoteValue::Half,
                        NoteValue::Quarter,
                        NoteValue::Eighth,
                        NoteValue::Sixteenth,
                        NoteValue::ThirtySecond,
                    ] {
                        ui.selectable_value(
                            &mut tempo.beat_unit,
                            note,
                            format!("{} note", note_name(note)),
                        );
                    }
                });
        }
    });
}

fn show_chart_options(
    ui: &mut egui::Ui,
    options: &mut ChartOptions,
    page_svgs: &mut Vec<PageSvg>,
    tab: &mut OptionsTab,
) -> Option<usize> {
    let mut open_svg = None;
    ui.label(
        RichText::new("CHART OPTIONS")
            .small()
            .strong()
            .color(theme::ACCENT),
    );
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        ui.spacing_mut().button_padding.x = 5.0;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(tab, OptionsTab::Notation, "Notation");
            ui.selectable_value(tab, OptionsTab::Page, "Page");
            ui.selectable_value(tab, OptionsTab::Spacing, "Spacing");
        });
    });
    ui.add_space(8.0);
    match tab {
        OptionsTab::Notation => {
            ui.label("Chord display");
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut options.chord_display, ChordDisplay::Degrees, "Numbers");
                ui.selectable_value(
                    &mut options.chord_display,
                    ChordDisplay::NoteNames,
                    "Note names",
                );
            });
            ui.add_space(8.0);
            ui.label("Chord quality style");
            egui::Grid::new("chord_styles").show(ui, |ui| {
                for (label, style, letters, symbols) in [
                    ("Major seventh", &mut options.major_seventh, "maj", "Δ"),
                    ("Minor", &mut options.minor, "m", "−"),
                    ("Augmented", &mut options.augmented, "aug", "+"),
                    ("Diminished", &mut options.diminished, "dim", "\u{e870}"),
                ] {
                    ui.label(label);
                    let symbol_text = if label == "Diminished" {
                        RichText::new(symbols)
                            .font(FontId::new(MUSIC_QUALITY_HEIGHT * 2.0, theme::music_font()))
                    } else {
                        RichText::new(symbols)
                    };
                    egui::ComboBox::from_id_salt(("chord_style", label))
                        .selected_text(if *style == SymbolStyle::Letters {
                            RichText::new(letters)
                        } else {
                            symbol_text.clone()
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(style, SymbolStyle::Letters, letters);
                            ui.selectable_value(style, SymbolStyle::Symbols, symbol_text);
                        });
                    ui.end_row();
                }
            });
        }
        OptionsTab::Page => {
            ui.label("Page size");
            egui::ComboBox::from_id_salt("page_size")
                .selected_text(format!("{:?}", options.page_size))
                .show_ui(ui, |ui| {
                    for size in [
                        PageSize::Letter,
                        PageSize::Legal,
                        PageSize::Tabloid,
                        PageSize::A4,
                    ] {
                        ui.selectable_value(&mut options.page_size, size, format!("{size:?}"));
                    }
                });
            ui.add_space(8.0);
            ui.checkbox(&mut options.allow_multiple_pages, "Allow additional pages");
            ui.checkbox(&mut options.fit_to_page, "Fit chart to one page");
            ui.add_enabled_ui(!options.fit_to_page, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Scale");
                    ui.add(
                        egui::DragValue::new(&mut options.scale_percent)
                            .range(10..=200)
                            .suffix("%"),
                    );
                });
            });
            ui.separator();
            ui.label("Page SVGs");
            ui.label("Position and size are percentages of the page.");
            let mut remove = None;
            for (index, item) in page_svgs.iter_mut().enumerate() {
                ui.push_id(("page_svg", index), |ui| {
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("SVG {}", index + 1));
                        if ui.button("Remove").clicked() {
                            remove = Some(index);
                        }
                    });
                    if svg_source_editor(ui, &mut item.source) {
                        open_svg = Some(index);
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Page");
                        ui.add(egui::DragValue::new(&mut item.page).range(1..=u16::MAX));
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label("X");
                        ui.add(
                            egui::DragValue::new(&mut item.x_percent)
                                .range(0.0..=100.0)
                                .speed(0.1)
                                .suffix("%"),
                        );
                        ui.label("Y");
                        ui.add(
                            egui::DragValue::new(&mut item.y_percent)
                                .range(0.0..=100.0)
                                .speed(0.1)
                                .suffix("%"),
                        );
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Width");
                        ui.add(
                            egui::DragValue::new(&mut item.width_percent)
                                .range(0.1..=100.0)
                                .speed(0.1)
                                .suffix("%"),
                        );
                        ui.label("Height");
                        ui.add(
                            egui::DragValue::new(&mut item.height_percent)
                                .range(0.1..=100.0)
                                .speed(0.1)
                                .suffix("%"),
                        );
                    });
                });
            }
            if let Some(index) = remove {
                page_svgs.remove(index);
            }
            if ui.button("+ Add page SVG").clicked() {
                page_svgs.push(PageSvg::default());
            }
        }
        OptionsTab::Spacing => {
            ui.label("Section heading");
            egui::ComboBox::from_id_salt("heading_placement")
                .selected_text(if options.heading_placement == HeadingPlacement::Above {
                    "Above"
                } else {
                    "Left column"
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut options.heading_placement,
                        HeadingPlacement::Above,
                        "Above",
                    );
                    ui.selectable_value(
                        &mut options.heading_placement,
                        HeadingPlacement::Left,
                        "Left column",
                    );
                });
            ui.checkbox(&mut options.section_dividers, "Section dividers");
            ui.checkbox(
                &mut options.measure_barlines,
                "Vertical barlines between measures",
            );
            ui.add_space(8.0);
            ui.label("Score spacing (SVG units)");
            egui::Grid::new("score_spacing").show(ui, |ui| {
                for (label, value) in [
                    ("Chords", &mut options.chord_gutter),
                    ("Measures", &mut options.measure_gutter),
                    ("Groups of four", &mut options.group_gutter),
                    ("Between rows", &mut options.row_gap),
                    ("Before heading", &mut options.heading_margin_before),
                    ("After heading", &mut options.heading_margin_after),
                    ("Left column gap", &mut options.heading_column_gap),
                    ("Between sections", &mut options.section_margin),
                ] {
                    ui.label(label);
                    ui.add(egui::DragValue::new(value).range(0..=200));
                    ui.end_row();
                }
            });
        }
    }
    open_svg
}

fn rasterize_preview(svg: &str) -> Result<egui::ColorImage, String> {
    let tree = svg::parse(svg)?;
    let size = tree.size();
    let scale = (1000.0 / size.width()).min(8192.0 / size.height()).min(1.0);
    let width = (size.width() * scale).round().max(1.0) as u32;
    let height = (size.height() * scale).round().max(1.0) as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| format!("Could not allocate {width}×{height} preview"))?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(
            width as f32 / size.width(),
            height as f32 / size.height(),
        ),
        &mut pixmap.as_mut(),
    );
    Ok(egui::ColorImage::from_rgba_premultiplied(
        [width as usize, height as usize],
        pixmap.data(),
    ))
}

fn chord_quality_shortcut(
    key: egui::Key,
    modifiers: egui::Modifiers,
) -> Option<&'static [ChordQuality]> {
    use ChordQuality::*;
    match (key, modifiers) {
        (egui::Key::M, egui::Modifiers::SHIFT) => Some(&[Major, Major7, Major9, Six, SixeAddNine]),
        (egui::Key::M, egui::Modifiers::NONE) => {
            Some(&[Minor, Minor6, Minor7, Minor9, Minor11th, Minor13th])
        }
        (egui::Key::P, egui::Modifiers::NONE) => Some(&[Power, Major]),
        (egui::Key::D, egui::Modifiers::NONE) => Some(&[
            Dominant7,
            Nine,
            SevenFlat9,
            SevenSharp9,
            Eleventh,
            Thirteenth,
            Dominant7Sus4,
        ]),
        (egui::Key::A, egui::Modifiers::NONE) => Some(&[Add2, Add4, Add6, Add9]),
        (egui::Key::S, egui::Modifiers::NONE) => Some(&[Sus2, Sus4, Dominant7Sus4]),

        _ => None,
    }
}

fn chord_quality_label(quality: ChordQuality) -> String {
    match quality {
        ChordQuality::Diminished7 => "Diminished 7th".to_owned(),
        ChordQuality::HalfDiminished7 => "Half diminished 7th".to_owned(),
        _ => format!("{quality:?}"),
    }
}

fn degree_editor(ui: &mut egui::Ui, id: &str, degree: &mut ScaleDegree) {
    egui::ComboBox::from_id_salt((id, "accidental"))
        .selected_text(match degree.accidental {
            Accidental::Natural => "Natural",
            Accidental::Sharp => "Sharp",
            Accidental::Flat => "Flat",
        })
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut degree.accidental, Accidental::Natural, "Natural");
            ui.selectable_value(&mut degree.accidental, Accidental::Sharp, "Sharp");
            ui.selectable_value(&mut degree.accidental, Accidental::Flat, "Flat");
        });
    egui::ComboBox::from_id_salt((id, "degree"))
        .selected_text(degree.to_string())
        .show_ui(ui, |ui| {
            for (value, label) in [
                (Degree::One, "1"),
                (Degree::Two, "2"),
                (Degree::Three, "3"),
                (Degree::Four, "4"),
                (Degree::Five, "5"),
                (Degree::Six, "6"),
                (Degree::Seven, "7"),
            ] {
                ui.selectable_value(&mut degree.degree, value, label);
            }
        });
}

impl eframe::App for GigCraftApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.finish_file_operation();
        if ui.input(|input| input.viewport().close_requested())
            && self.is_dirty()
            && !self.force_close
        {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm_close = true;
        }
        if self.pending.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        Frame::new()
            .fill(theme::APP_BACKGROUND)
            .inner_margin(egui::Margin::same(0))
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                ui.add_enabled_ui(
                    self.pending.is_none() && !self.confirm_open && !self.confirm_close,
                    |ui| {
                        self.show_toolbar(ui);
                        self.show_workspace(ui);
                    },
                );
            });
        self.handle_chord_shortcuts(ui.ctx());
        self.show_confirmations(ui.ctx());
        #[cfg(target_os = "windows")]
        if std::mem::take(&mut self.midi_drag_requested) {
            match crate::midi_drag::prepare(&self.chart) {
                Ok(file) => {
                    let result = crate::midi_drag::start(_frame, &file);
                    self.midi_drag_files.push(file);
                    self.midi_drag_reset_pointer = true;
                    if let Err(error) = result {
                        self.status = Some((true, error));
                    }
                }
                Err(error) => self.status = Some((true, error)),
            }
            ui.ctx().request_repaint();
        }
    }

    #[cfg(target_os = "windows")]
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        if std::mem::take(&mut self.midi_drag_reset_pointer) {
            if let Some(pos) = ctx.input(|input| input.pointer.interact_pos()) {
                input.events.insert(
                    0,
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PitchClass;
    use poll_promise::Promise;

    fn key_event(
        key: egui::Key,
        pressed: bool,
        repeat: bool,
        modifiers: egui::Modifiers,
    ) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat,
            modifiers,
        }
    }

    fn run_shortcut(app: &mut GigCraftApp, context: &egui::Context, events: Vec<egui::Event>) {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(1000.0, 800.0),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                app.show_workspace(ui);
                app.handle_chord_shortcuts(ui.ctx());
            },
        );
        output.textures_delta.clear();
    }

    fn tap_shortcut(app: &mut GigCraftApp, context: &egui::Context, key: egui::Key) {
        tap_shortcut_with_modifiers(app, context, key, egui::Modifiers::NONE);
    }

    fn tap_shortcut_with_modifiers(
        app: &mut GigCraftApp,
        context: &egui::Context,
        key: egui::Key,
        modifiers: egui::Modifiers,
    ) {
        run_shortcut(app, context, vec![key_event(key, true, false, modifiers)]);
        run_shortcut(app, context, vec![key_event(key, false, false, modifiers)]);
    }

    fn app() -> GigCraftApp {
        let chart = ChartDocument::default();
        GigCraftApp {
            saved_chart: chart.clone(),
            chart,
            selection: None,
            scroll_to_selection: false,
            measure_selection: None,
            controls_tab: ControlsTab::default(),
            options_tab: OptionsTab::default(),
            pending: None,
            confirm_open: false,
            confirm_close: false,
            force_close: false,
            status: None,
            preview_open: false,
            preview_chart: None,
            preview_textures: Vec::new(),
            preview_error: None,
            #[cfg(target_os = "windows")]
            midi_drag_requested: false,
            #[cfg(target_os = "windows")]
            midi_drag_reset_pointer: false,
            #[cfg(target_os = "windows")]
            midi_drag_files: Vec::new(),
        }
    }

    fn chart_frame(
        app: &mut GigCraftApp,
        context: &egui::Context,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(1200.0, 1000.0),
                )),
                events,
                ..Default::default()
            },
            |ui| app.show_chart(ui),
        );
        output.textures_delta.clear();
        output
    }

    fn chart_text_centers(output: &egui::FullOutput, label: &str) -> Vec<Pos2> {
        output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == label => {
                    Some(text.pos + text.galley.mesh_bounds.center().to_vec2())
                }
                _ => None,
            })
            .collect()
    }

    fn chart_handle_centers(output: &egui::FullOutput) -> Vec<Pos2> {
        let dots: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Circle(circle)
                    if circle.radius == 1.15 && circle.fill == theme::PAPER_MUTED =>
                {
                    Some(circle.center)
                }
                _ => None,
            })
            .collect();
        assert_eq!(dots.len() % 6, 0);
        dots.chunks_exact(6)
            .map(|dots| dots[0] + Vec2::new(2.5, 5.0))
            .collect()
    }

    fn drag_chart(app: &mut GigCraftApp, context: &egui::Context, from: Pos2, to: Pos2) {
        chart_frame(
            app,
            context,
            vec![
                egui::Event::PointerMoved(from),
                egui::Event::PointerButton {
                    pos: from,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        chart_frame(app, context, vec![egui::Event::PointerMoved(to)]);
        chart_frame(
            app,
            context,
            vec![
                egui::Event::PointerButton {
                    pos: to,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
        );
    }

    #[test]
    fn chord_drag_moves_into_another_measure_and_warns_when_overfull() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        let source = &mut app.chart.sections[0].measures[0].chords[0];
        source.marking = ChordMarking::Hold;
        source.callout = Some(Callout {
            text: "keep".into(),
            ..Callout::default()
        });
        let original = source.clone();
        if let ChordSymbol::Degree { root, .. } =
            &mut app.chart.sections[0].measures[1].chords[0].chord
        {
            root.degree = Degree::Two;
        }
        let output = chart_frame(&mut app, &context, Vec::new());
        let from = chart_text_centers(&output, "1")[0];
        let to = chart_text_centers(&output, "2")[0] - Vec2::new(12.0, 0.0);
        drag_chart(&mut app, &context, from, to);
        assert!(app.chart.sections[0].measures[0].chords.is_empty());
        assert_eq!(app.chart.sections[0].measures[1].chords[0], original);
        assert_eq!(
            app.selection,
            Some(Selection {
                section: 0,
                measure: 1,
                chord: 0
            })
        );
        assert_eq!(app.measure_selection, Some((0, 1)));
        assert!(
            app.status
                .as_ref()
                .is_some_and(|(error, message)| *error && message.contains("exceed"))
        );
    }

    #[test]
    fn measure_and_section_handles_move_items_across_sections() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        app.chart.sections[0].measures.truncate(1);
        app.chart.sections[0].measures[0].coda = true;
        let mut second = app.chart.sections[0].clone();
        second.name = "Chorus".into();
        second.measures[0].coda = false;
        app.chart.sections.push(second);
        app.selection = Some(Selection {
            section: 0,
            measure: 0,
            chord: 0,
        });
        app.measure_selection = Some((0, 0));
        let output = chart_frame(&mut app, &context, Vec::new());
        let handles = chart_handle_centers(&output);
        assert_eq!(handles.len(), 4);
        let headings = chart_text_centers(&output, "MEASURE 1");
        drag_chart(
            &mut app,
            &context,
            handles[1],
            headings[1] + Vec2::new(10.0, 0.0),
        );
        assert!(app.chart.sections[0].measures.is_empty());
        assert_eq!(app.chart.sections[1].measures.len(), 2);
        assert!(app.chart.sections[1].measures[1].coda);
        assert_eq!(
            app.selection,
            Some(Selection {
                section: 1,
                measure: 1,
                chord: 0
            })
        );
        assert_eq!(app.measure_selection, Some((1, 1)));

        let output = chart_frame(&mut app, &context, Vec::new());
        let handles = chart_handle_centers(&output);
        assert_eq!(handles.len(), 4);
        drag_chart(
            &mut app,
            &context,
            handles[0],
            handles[1] + Vec2::new(0.0, 5.0),
        );
        assert_eq!(app.chart.sections[0].name, "Chorus");
        assert_eq!(app.chart.sections[1].name, "Verse");
        assert_eq!(
            app.selection,
            Some(Selection {
                section: 0,
                measure: 1,
                chord: 0
            })
        );
        assert_eq!(app.measure_selection, Some((0, 1)));
    }

    #[test]
    fn triplet_chord_drag_can_fill_an_empty_measure_and_escape_cancels() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        app.chart.sections[0].measures.truncate(2);
        let measure = &mut app.chart.sections[0].measures[0];
        let mut triplet = measure.chords[0].clone();
        triplet.duration = BeatDuration::new(1, 3).unwrap();
        measure.chords = vec![triplet.clone(), triplet.clone(), triplet];
        if let ChordSymbol::Degree { root, .. } = &mut measure.chords[0].chord {
            root.degree = Degree::Seven;
        }
        let moved = measure.chords[0].clone();
        app.chart.sections[0].measures[1].chords.clear();
        chart_frame(&mut app, &context, Vec::new());
        let output = chart_frame(&mut app, &context, Vec::new());
        let from = chart_text_centers(&output, "7")[0];
        let to = chart_text_centers(&output, "+ Chord")[0];
        chart_frame(
            &mut app,
            &context,
            vec![
                egui::Event::PointerMoved(from),
                egui::Event::PointerButton {
                    pos: from,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        chart_frame(&mut app, &context, vec![egui::Event::PointerMoved(to)]);
        chart_frame(
            &mut app,
            &context,
            vec![key_event(
                egui::Key::Escape,
                true,
                false,
                egui::Modifiers::NONE,
            )],
        );
        chart_frame(
            &mut app,
            &context,
            vec![egui::Event::PointerButton {
                pos: to,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(app.chart.sections[0].measures[0].chords.len(), 3);
        assert!(app.chart.sections[0].measures[1].chords.is_empty());
        drag_chart(&mut app, &context, from, to);
        assert_eq!(app.chart.sections[0].measures[0].chords.len(), 2);
        assert_eq!(app.chart.sections[0].measures[1].chords, vec![moved]);
    }

    #[test]
    fn measure_drag_can_fill_an_empty_section() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        app.chart.sections[0].measures.truncate(1);
        app.chart.add_section();
        let output = chart_frame(&mut app, &context, Vec::new());
        let handles = chart_handle_centers(&output);
        assert_eq!(handles.len(), 3);
        drag_chart(&mut app, &context, handles[1], handles[2]);
        assert!(app.chart.sections[0].measures.is_empty());
        assert_eq!(app.chart.sections[1].measures.len(), 1);
        assert_eq!(app.measure_selection, Some((1, 0)));
    }

    #[test]
    fn dragging_near_the_chart_edge_scrolls_the_chart() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        for _ in 0..64 {
            app.chart.add_measure(0);
        }
        let output = chart_frame(&mut app, &context, Vec::new());
        let initial_y = chart_text_centers(&output, "MEASURE 1")[0].y;
        let from = chart_text_centers(&output, "1")[0];
        chart_frame(
            &mut app,
            &context,
            vec![
                egui::Event::PointerMoved(from),
                egui::Event::PointerButton {
                    pos: from,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        chart_frame(
            &mut app,
            &context,
            vec![egui::Event::PointerMoved(Pos2::new(200.0, 990.0))],
        );
        let mut output = chart_frame(&mut app, &context, Vec::new());
        for _ in 0..6 {
            output = chart_frame(&mut app, &context, Vec::new());
        }
        assert!(
            chart_text_centers(&output, "MEASURE 1")
                .first()
                .is_none_or(|point| point.y < initial_y)
        );
    }

    #[test]
    fn moves_handle_reordering_empty_destinations_and_ending_warnings() {
        let mut app = app();
        app.chart.sections[0].measures.truncate(2);
        let chord = app.chart.sections[0].measures[0].chords[0].clone();
        let mut second_chord = chord.clone();
        second_chord.marking = ChordMarking::Push;
        app.chart.sections[0].measures[0]
            .chords
            .push(second_chord.clone());
        app.move_chart_item(
            ChartDrag::Chord(Selection {
                section: 0,
                measure: 0,
                chord: 0,
            }),
            ChartDrag::Chord(Selection {
                section: 0,
                measure: 0,
                chord: 2,
            }),
        );
        assert_eq!(
            app.chart.sections[0].measures[0].chords,
            vec![second_chord, chord]
        );
        app.chart.sections[0].measures[1].chords.clear();
        app.move_chart_item(
            ChartDrag::Chord(Selection {
                section: 0,
                measure: 0,
                chord: 1,
            }),
            ChartDrag::Chord(Selection {
                section: 0,
                measure: 1,
                chord: 0,
            }),
        );
        assert_eq!(app.chart.sections[0].measures[1].chords.len(), 1);
        app.chart.sections[0].measures[0].ending_start = vec![1];
        app.chart.sections[0].measures[1].ending_end = true;
        app.chart.add_section();
        app.move_chart_item(
            ChartDrag::Measure {
                section: 0,
                measure: 0,
            },
            ChartDrag::Measure {
                section: 1,
                measure: 0,
            },
        );
        assert_eq!(app.chart.sections[1].measures[0].ending_start, vec![1]);
        assert!(app.chart.sections[0].measures[0].ending_end);
        assert!(
            app.status
                .as_ref()
                .is_some_and(|(error, message)| *error && message.contains("ending"))
        );
    }

    #[test]
    fn degree_shortcuts_cycle_accidentals_and_preserve_chord_details() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        app.selection = Some(Selection {
            section: 0,
            measure: 0,
            chord: 0,
        });
        app.chart.sections[0].measures[0].chords[0].chord = ChordSymbol::Degree {
            root: ScaleDegree::new(Degree::One, Accidental::Natural),
            quality: ChordQuality::Minor7,
            bass: Some(ScaleDegree::new(Degree::Five, Accidental::Flat)),
        };
        for accidental in [Accidental::Flat, Accidental::Sharp, Accidental::Natural] {
            tap_shortcut(&mut app, &context, egui::Key::Num1);
            assert_eq!(
                app.chart.sections[0].measures[0].chords[0].chord,
                ChordSymbol::Degree {
                    root: ScaleDegree::new(Degree::One, accidental),
                    quality: ChordQuality::Minor7,
                    bass: Some(ScaleDegree::new(Degree::Five, Accidental::Flat)),
                }
            );
        }
        tap_shortcut(&mut app, &context, egui::Key::Num1);
        for (key, degree) in [
            (egui::Key::Num2, Degree::Two),
            (egui::Key::Num3, Degree::Three),
            (egui::Key::Num4, Degree::Four),
            (egui::Key::Num5, Degree::Five),
            (egui::Key::Num6, Degree::Six),
            (egui::Key::Num7, Degree::Seven),
            (egui::Key::Num1, Degree::One),
        ] {
            tap_shortcut(&mut app, &context, key);
            assert!(matches!(app.chart.sections[0].measures[0].chords[0].chord,
                ChordSymbol::Degree { root: ScaleDegree { degree: value, accidental: Accidental::Natural }, quality: ChordQuality::Minor7, .. } if value == degree));
        }
        app.chart.sections[0].measures[0].chords[0].chord = ChordSymbol::NoChord;
        tap_shortcut(&mut app, &context, egui::Key::Num6);
        assert!(matches!(
            app.chart.sections[0].measures[0].chords[0].chord,
            ChordSymbol::Degree {
                root: ScaleDegree {
                    degree: Degree::Six,
                    accidental: Accidental::Natural
                },
                quality: ChordQuality::Major,
                bass: None
            }
        ));
    }

    #[test]
    fn quality_shortcuts_cycle_each_family_and_preserve_chord_details() {
        use ChordQuality::*;
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        app.selection = Some(Selection {
            section: 0,
            measure: 0,
            chord: 0,
        });
        let root = ScaleDegree::new(Degree::Three, Accidental::Flat);
        let bass = Some(ScaleDegree::new(Degree::Five, Accidental::Sharp));
        let original = app.chart.sections[0].measures[0].chords[0].clone();
        let families: &[(egui::Key, egui::Modifiers, &[ChordQuality])] = &[
            (
                egui::Key::M,
                egui::Modifiers::SHIFT,
                &[Major, Major7, Major9, Six, SixeAddNine],
            ),
            (
                egui::Key::M,
                egui::Modifiers::NONE,
                &[Minor, Minor6, Minor7, Minor9, Minor11th, Minor13th],
            ),
            (
                egui::Key::P,
                egui::Modifiers::NONE,
                &[Power,Major],
            ),            
            (
                egui::Key::D,
                egui::Modifiers::NONE,
                &[
                    Dominant7,
                    Nine,
                    SevenFlat9,
                    SevenSharp9,
                    Eleventh,
                    Thirteenth,
                    Dominant7Sus4,
                ],
            ),
            (
                egui::Key::A,
                egui::Modifiers::NONE,
                &[Add2, Add4, Add6, Add9],
            ),
            (
                egui::Key::S,
                egui::Modifiers::NONE,
                &[Sus2, Sus4, Dominant7Sus4],
            ),
        ];
        for &(key, modifiers, qualities) in families {
            app.chart.sections[0].measures[0].chords[0].chord = ChordSymbol::Degree {
                root,
                quality: Diminished,
                bass,
            };
            for &quality in qualities.iter().chain(&qualities[..1]) {
                tap_shortcut_with_modifiers(&mut app, &context, key, modifiers);
                let event = &app.chart.sections[0].measures[0].chords[0];
                assert_eq!(
                    event.chord,
                    ChordSymbol::Degree {
                        root,
                        quality,
                        bass
                    }
                );
                assert_eq!(event.duration, original.duration);
                assert_eq!(event.callout, original.callout);
                assert_eq!(event.marking, original.marking);
            }
        }
    }

    #[test]
    fn quality_shortcuts_ignore_no_chord_extra_modifiers_and_repeats() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        let original = app.chart.sections[0].measures[0].chords[0].clone();
        tap_shortcut(&mut app, &context, egui::Key::M);
        assert_eq!(app.chart.sections[0].measures[0].chords[0], original);
        app.selection = Some(Selection {
            section: 0,
            measure: 0,
            chord: 0,
        });
        for (key, modifiers, repeat) in [
            (egui::Key::M, egui::Modifiers::CTRL, false),
            (
                egui::Key::M,
                egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
                false,
            ),
            (egui::Key::A, egui::Modifiers::SHIFT, false),
            (egui::Key::M, egui::Modifiers::NONE, true),
        ] {
            run_shortcut(
                &mut app,
                &context,
                vec![key_event(key, true, repeat, modifiers)],
            );
            assert_eq!(app.chart.sections[0].measures[0].chords[0], original);
        }
        app.chart.sections[0].measures[0].chords[0].chord = ChordSymbol::NoChord;
        tap_shortcut(&mut app, &context, egui::Key::M);
        assert_eq!(
            app.chart.sections[0].measures[0].chords[0].chord,
            ChordSymbol::NoChord
        );
    }

    #[test]
    fn arrow_shortcuts_navigate_chords_across_empty_measures_and_sections() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        let section = &mut app.chart.sections[0];
        let chord = section.measures[0].chords[0].clone();
        section.measures[0].chords.push(chord);
        section.measures[1].chords.clear();
        let mut next_section = section.clone();
        next_section.measures = vec![Measure::default(), section.measures[0].clone()];
        app.chart.sections.push(next_section);
        let positions = [
            Selection {
                section: 0,
                measure: 0,
                chord: 0,
            },
            Selection {
                section: 0,
                measure: 0,
                chord: 1,
            },
            Selection {
                section: 0,
                measure: 2,
                chord: 0,
            },
            Selection {
                section: 0,
                measure: 3,
                chord: 0,
            },
            Selection {
                section: 1,
                measure: 1,
                chord: 0,
            },
            Selection {
                section: 1,
                measure: 1,
                chord: 1,
            },
        ];
        let original = app.chart.clone();
        app.selection = Some(positions[0]);
        tap_shortcut(&mut app, &context, egui::Key::ArrowLeft);
        assert_eq!(app.selection, Some(positions[0]));
        for &position in &positions[1..] {
            tap_shortcut(&mut app, &context, egui::Key::ArrowRight);
            assert_eq!(app.selection, Some(position));
            assert_eq!(
                app.measure_selection,
                Some((position.section, position.measure))
            );
        }
        tap_shortcut(&mut app, &context, egui::Key::ArrowRight);
        assert_eq!(app.selection, positions.last().copied());
        for &position in positions[..positions.len() - 1].iter().rev() {
            tap_shortcut(&mut app, &context, egui::Key::ArrowLeft);
            assert_eq!(app.selection, Some(position));
        }
        assert_eq!(app.chart, original);
    }

    #[test]
    fn shift_arrows_insert_and_select_copies_without_callouts() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        let event = &mut app.chart.sections[0].measures[0].chords[0];
        event.chord = ChordSymbol::Degree {
            root: ScaleDegree::new(Degree::Three, Accidental::Flat),
            quality: ChordQuality::Minor7,
            bass: Some(ScaleDegree::new(Degree::Five, Accidental::Sharp)),
        };
        event.duration = BeatDuration::new(2, 3).unwrap();
        event.marking = ChordMarking::Push;
        event.callout = Some(Callout::default());
        let original = event.clone();
        let mut copy = original.clone();
        copy.callout = None;
        app.selection = Some(Selection {
            section: 0,
            measure: 0,
            chord: 0,
        });

        tap_shortcut_with_modifiers(
            &mut app,
            &context,
            egui::Key::ArrowLeft,
            egui::Modifiers::SHIFT,
        );
        assert_eq!(
            app.chart.sections[0].measures[0].chords,
            vec![copy.clone(), original.clone()]
        );
        assert_eq!(app.selection.unwrap().chord, 0);
        assert_eq!(app.measure_selection, Some((0, 0)));
        tap_shortcut(&mut app, &context, egui::Key::ArrowRight);
        tap_shortcut_with_modifiers(
            &mut app,
            &context,
            egui::Key::ArrowRight,
            egui::Modifiers::SHIFT,
        );
        assert_eq!(
            app.chart.sections[0].measures[0].chords,
            vec![copy.clone(), original, copy]
        );
        assert_eq!(app.selection.unwrap().chord, 2);
        assert!(app.is_dirty());
        app.chart.sections[0].measures[0].chords[2].chord = ChordSymbol::NoChord;
        tap_shortcut_with_modifiers(
            &mut app,
            &context,
            egui::Key::ArrowRight,
            egui::Modifiers::SHIFT,
        );
        assert_eq!(
            app.chart.sections[0].measures[0].chords[3].chord,
            ChordSymbol::NoChord
        );
    }

    #[test]
    fn arrow_shortcuts_respect_focus_modifiers_and_repeat() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        let selected = Selection {
            section: 0,
            measure: 0,
            chord: 0,
        };
        app.selection = Some(selected);
        let original = app.chart.clone();
        let mut output = context.run_ui(Default::default(), |ui| {
            ui.text_edit_singleline(&mut app.chart.metadata.title)
                .request_focus();
        });
        output.textures_delta.clear();
        let mut output = context.run_ui(
            egui::RawInput {
                events: vec![
                    key_event(egui::Key::ArrowRight, true, false, egui::Modifiers::NONE),
                    key_event(egui::Key::ArrowRight, true, false, egui::Modifiers::SHIFT),
                ],
                ..Default::default()
            },
            |ui| {
                ui.text_edit_singleline(&mut app.chart.metadata.title);
                app.handle_chord_shortcuts(ui.ctx());
            },
        );
        output.textures_delta.clear();
        assert_eq!(app.selection, Some(selected));
        assert_eq!(app.chart, original);
        context.memory_mut(|memory| memory.surrender_focus(memory.focused().unwrap()));
        for (modifiers, repeat) in [
            (egui::Modifiers::CTRL, false),
            (egui::Modifiers::CTRL | egui::Modifiers::SHIFT, false),
            (egui::Modifiers::SHIFT, true),
        ] {
            run_shortcut(
                &mut app,
                &context,
                vec![key_event(egui::Key::ArrowRight, true, repeat, modifiers)],
            );
            assert_eq!(app.selection, Some(selected));
            assert_eq!(app.chart, original);
        }
        app.preview_open = true;
        run_shortcut(&mut app, &context, Vec::new());
        tap_shortcut_with_modifiers(
            &mut app,
            &context,
            egui::Key::ArrowLeft,
            egui::Modifiers::SHIFT,
        );
        assert_eq!(app.selection, Some(selected));
        assert_eq!(
            app.chart.sections[0].measures[0].chords.len(),
            original.sections[0].measures[0].chords.len() + 1
        );
    }

    #[test]
    fn arrow_navigation_scrolls_to_an_offscreen_triplet_chord() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        for _ in 0..10 {
            app.chart.add_measure(0);
        }
        let measure_index = app.chart.sections[0].measures.len() - 1;
        let measure = &mut app.chart.sections[0].measures[measure_index];
        let mut triplet = measure.chords[0].clone();
        triplet.duration = BeatDuration::new(1, 3).unwrap();
        measure.chords = vec![triplet.clone(), triplet.clone(), triplet];
        if let ChordSymbol::Degree { root, .. } = &mut measure.chords[2].chord {
            root.degree = Degree::Seven;
        }
        app.selection = Some(Selection {
            section: 0,
            measure: measure_index,
            chord: 1,
        });
        let mut time = 0.0;
        let mut render = |events| {
            time += 1.0;
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(250.0, 400.0),
                    )),
                    events,
                    time: Some(time),
                    ..Default::default()
                },
                |ui| {
                    app.show_chart(ui);
                    app.handle_chord_shortcuts(ui.ctx());
                },
            );
            output.textures_delta.clear();
            output
        };
        render(Vec::new());
        render(vec![key_event(
            egui::Key::ArrowRight,
            true,
            false,
            egui::Modifiers::NONE,
        )]);
        for _ in 0..5 {
            render(Vec::new());
        }
        let output = render(Vec::new());
        let target = output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.job.text == "7" => Some((
                text.pos + text.galley.mesh_bounds.center().to_vec2(),
                shape.clip_rect,
            )),
            _ => None,
        });
        assert!(
            target.is_some_and(|(point, clip)| clip.contains(point)),
            "{target:?}"
        );
    }

    #[test]
    fn delete_shortcut_matches_button_selection_and_does_not_repeat() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        let measure = &mut app.chart.sections[0].measures[0];
        measure.chords.push(measure.chords[0].clone());
        app.selection = Some(Selection {
            section: 0,
            measure: 0,
            chord: 0,
        });
        app.measure_selection = Some((0, 0));
        run_shortcut(
            &mut app,
            &context,
            vec![key_event(
                egui::Key::Delete,
                true,
                false,
                egui::Modifiers::NONE,
            )],
        );
        assert_eq!(app.chart.sections[0].measures[0].chords.len(), 1);
        assert!(app.selection.is_some());
        run_shortcut(
            &mut app,
            &context,
            vec![key_event(
                egui::Key::Delete,
                true,
                true,
                egui::Modifiers::NONE,
            )],
        );
        assert_eq!(app.chart.sections[0].measures[0].chords.len(), 1);
        run_shortcut(
            &mut app,
            &context,
            vec![key_event(
                egui::Key::Delete,
                false,
                false,
                egui::Modifiers::NONE,
            )],
        );
        tap_shortcut(&mut app, &context, egui::Key::Delete);
        assert!(app.chart.sections[0].measures[0].chords.is_empty());
        assert!(app.selection.is_none());
        assert_eq!(app.measure_selection, Some((0, 0)));
    }

    #[test]
    fn chord_shortcuts_respect_text_and_modifiers_with_preview_open() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        app.selection = Some(Selection {
            section: 0,
            measure: 0,
            chord: 0,
        });
        let original = app.chart.sections[0].measures[0].chords[0].clone();
        let mut output = context.run_ui(Default::default(), |ui| {
            ui.text_edit_singleline(&mut app.chart.metadata.title)
                .request_focus();
        });
        output.textures_delta.clear();
        let mut output = context.run_ui(
            egui::RawInput {
                events: vec![
                    key_event(egui::Key::Num7, true, false, egui::Modifiers::NONE),
                    egui::Event::Text("7".into()),
                    key_event(egui::Key::M, true, false, egui::Modifiers::NONE),
                    egui::Event::Text("m".into()),
                ],
                ..Default::default()
            },
            |ui| {
                ui.text_edit_singleline(&mut app.chart.metadata.title);
                app.handle_chord_shortcuts(ui.ctx());
            },
        );
        output.textures_delta.clear();
        assert!(app.chart.metadata.title.contains('7'));
        assert!(app.chart.metadata.title.contains('m'));
        assert_eq!(app.chart.sections[0].measures[0].chords[0], original);
        let mut output = context.run_ui(
            egui::RawInput {
                events: vec![key_event(
                    egui::Key::Delete,
                    true,
                    false,
                    egui::Modifiers::NONE,
                )],
                ..Default::default()
            },
            |ui| {
                ui.text_edit_singleline(&mut app.chart.metadata.title);
                app.handle_chord_shortcuts(ui.ctx());
            },
        );
        output.textures_delta.clear();
        assert_eq!(app.chart.sections[0].measures[0].chords[0], original);
        context.memory_mut(|memory| memory.surrender_focus(memory.focused().unwrap()));
        run_shortcut(
            &mut app,
            &context,
            vec![key_event(
                egui::Key::Num6,
                true,
                false,
                egui::Modifiers::CTRL,
            )],
        );
        assert_eq!(app.chart.sections[0].measures[0].chords[0], original);
        app.preview_open = true;
        run_shortcut(&mut app, &context, Vec::new());
        tap_shortcut(&mut app, &context, egui::Key::Num5);
        assert!(matches!(
            app.chart.sections[0].measures[0].chords[0].chord,
            ChordSymbol::Degree {
                root: ScaleDegree {
                    degree: Degree::Five,
                    ..
                },
                ..
            }
        ));
        assert_eq!(app.preview_chart.as_ref(), Some(&app.chart));
    }

    #[test]
    fn clicking_a_chord_enables_number_and_arrow_shortcuts() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(1000.0, 800.0),
                )),
                ..Default::default()
            },
            |ui| app.show_workspace(ui),
        );
        let position = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == "1" => {
                    Some(text.pos + text.galley.mesh_bounds.center().to_vec2())
                }
                _ => None,
            })
            .unwrap();
        output.textures_delta.clear();
        run_shortcut(
            &mut app,
            &context,
            vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        run_shortcut(
            &mut app,
            &context,
            vec![egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(app.selection.is_some());
        assert_eq!(app.controls_tab, ControlsTab::Chord);
        tap_shortcut(&mut app, &context, egui::Key::Num2);
        assert!(matches!(
            app.chart.sections[0].measures[0].chords[0].chord,
            ChordSymbol::Degree {
                root: ScaleDegree {
                    degree: Degree::Two,
                    accidental: Accidental::Natural
                },
                ..
            }
        ));
        tap_shortcut(&mut app, &context, egui::Key::ArrowRight);
        assert_eq!(
            app.selection,
            Some(Selection {
                section: 0,
                measure: 1,
                chord: 0,
            })
        );
        tap_shortcut_with_modifiers(
            &mut app,
            &context,
            egui::Key::ArrowRight,
            egui::Modifiers::SHIFT,
        );
        assert_eq!(app.selection.unwrap().chord, 1);
        assert_eq!(app.chart.sections[0].measures[1].chords.len(), 2);
    }

    #[test]
    fn callout_type_switch_preserves_both_contents() {
        fn render(
            context: &egui::Context,
            callout: &mut Option<Callout>,
            events: Vec<egui::Event>,
        ) -> egui::FullOutput {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(500.0, 500.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    callout_editor(ui, "Chord callout", callout);
                },
            );
            output.textures_delta.clear();
            output
        }
        fn click(context: &egui::Context, callout: &mut Option<Callout>, label: &str) {
            let output = render(context, callout, Vec::new());
            let pos = chart_text_centers(&output, label)[0];
            render(
                context,
                callout,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            render(
                context,
                callout,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        let context = egui::Context::default();
        let mut callout = Some(Callout {
            text: "cue".into(),
            ..Callout::default()
        });
        click(&context, &mut callout, "SVG");
        let item = callout.as_mut().unwrap();
        assert!(item.svg_enabled);
        item.svg.as_mut().unwrap().source = "<rect width=\"50\" height=\"50\"/>".into();
        click(&context, &mut callout, "Text");
        assert_eq!(callout.as_ref().unwrap().text, "cue");
        click(&context, &mut callout, "SVG");
        assert_eq!(
            callout.unwrap().svg.unwrap().source,
            "<rect width=\"50\" height=\"50\"/>"
        );
    }

    #[test]
    fn svg_open_buttons_identify_the_requested_item() {
        fn render(
            context: &egui::Context,
            callout: &mut Option<Callout>,
            pages: &mut Vec<PageSvg>,
            page_mode: bool,
            events: Vec<egui::Event>,
        ) -> (egui::FullOutput, Option<SvgTarget>) {
            let mut action = None;
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(700.0, 1000.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    if page_mode {
                        action = show_chart_options(
                            ui,
                            &mut ChartOptions::default(),
                            pages,
                            &mut OptionsTab::Page,
                        )
                        .map(SvgTarget::Page);
                    } else if callout_editor(ui, "Section callout", callout) {
                        action = Some(SvgTarget::Section(0));
                    }
                },
            );
            output.textures_delta.clear();
            (output, action)
        }
        let context = egui::Context::default();
        let mut callout = Some(Callout {
            svg_enabled: true,
            ..Callout::default()
        });
        let mut pages = vec![PageSvg::default(), PageSvg::default()];
        for (page_mode, button, expected) in [
            (false, 0, SvgTarget::Section(0)),
            (true, 1, SvgTarget::Page(1)),
        ] {
            let (output, _) = render(&context, &mut callout, &mut pages, page_mode, vec![]);
            let pos = chart_text_centers(&output, "Open SVG...")[button];
            render(
                &context,
                &mut callout,
                &mut pages,
                page_mode,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            let (_, action) = render(
                &context,
                &mut callout,
                &mut pages,
                page_mode,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            assert_eq!(action, Some(expected));
        }
    }

    #[test]
    fn controls_tabs_fit_and_preserve_options_at_minimum_width() {
        fn render(
            app: &mut GigCraftApp,
            context: &egui::Context,
            events: Vec<egui::Event>,
        ) -> egui::FullOutput {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(250.0, 900.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| app.show_controls(ui),
            );
            output.textures_delta.clear();
            output
        }

        fn click(app: &mut GigCraftApp, context: &egui::Context, label: &str) {
            let output = render(app, context, Vec::new());
            let position = chart_text_centers(&output, label)[0];
            render(
                app,
                context,
                vec![
                    egui::Event::PointerMoved(position),
                    egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            render(
                app,
                context,
                vec![egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        fn assert_labels_fit(output: &egui::FullOutput, labels: &[&str]) {
            for label in labels {
                let (bounds, clip) = output
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Text(text) if text.galley.job.text == *label => Some((
                            text.galley.mesh_bounds.translate(text.pos.to_vec2()),
                            shape.clip_rect,
                        )),
                        _ => None,
                    })
                    .expect("label is present");
                assert!(
                    bounds.left() >= clip.left() && bounds.right() <= clip.right(),
                    "{label}"
                );
            }
        }

        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        let output = render(&mut app, &context, Vec::new());
        let tabs: Vec<_> = ["Chart", "Chord", "Measure", "Options"]
            .iter()
            .map(|label| chart_text_centers(&output, label)[0])
            .collect();
        assert!(
            tabs.iter()
                .all(|pos| (pos.y - tabs[0].y).abs() < 2.0 && pos.x < 238.0),
            "{tabs:?}"
        );

        click(&mut app, &context, "Options");
        assert_eq!(app.controls_tab, ControlsTab::Options);
        let output = render(&mut app, &context, Vec::new());
        assert_labels_fit(&output, &["Notation", "Page", "Spacing", "Diminished"]);
        click(&mut app, &context, "Note names");
        assert_eq!(app.chart.options.chord_display, ChordDisplay::NoteNames);
        click(&mut app, &context, "Page");
        assert_eq!(app.options_tab, OptionsTab::Page);
        let previous = app.chart.options.allow_multiple_pages;
        click(&mut app, &context, "Allow additional pages");
        assert_ne!(app.chart.options.allow_multiple_pages, previous);
        click(&mut app, &context, "+ Add page SVG");
        assert_eq!(app.chart.page_svgs.len(), 1);
        click(&mut app, &context, "Remove");
        assert!(app.chart.page_svgs.is_empty());
        click(&mut app, &context, "Spacing");
        assert_eq!(app.options_tab, OptionsTab::Spacing);
        let output = render(&mut app, &context, Vec::new());
        assert_labels_fit(&output, &["Groups of four", "Between sections"]);
        click(&mut app, &context, "Notation");
        assert_eq!(app.chart.options.chord_display, ChordDisplay::NoteNames);
    }

    #[test]
    fn selecting_measure_opens_its_controls_tab() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        let output = chart_frame(&mut app, &context, Vec::new());
        let position = chart_text_centers(&output, "MEASURE 1")[0];
        chart_frame(
            &mut app,
            &context,
            vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        chart_frame(
            &mut app,
            &context,
            vec![egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(app.measure_selection, Some((0, 0)));
        assert_eq!(app.controls_tab, ControlsTab::Measure);
    }

    #[test]
    fn duration_notation_handles_equivalent_dotted_and_custom_values() {
        assert_eq!(
            duration_notation(BeatDuration {
                numerator: 2,
                denominator: 2
            }),
            ('\u{e1d5}', false, None, false)
        );
        assert_eq!(
            duration_notation(BeatDuration::new(3, 2).unwrap()),
            ('\u{e1d5}', true, None, false)
        );
        assert_eq!(
            duration_notation(BeatDuration::new(1, 3).unwrap()),
            ('\u{e1d7}', false, None, true)
        );
        assert_eq!(
            duration_notation(BeatDuration::new(5, 7).unwrap()),
            ('\u{e1d5}', false, Some("× 5/7".to_owned()), false)
        );
    }

    #[test]
    fn editor_repeat_count_is_hidden_for_one_total_play() {
        let mut measure = Measure::default();
        assert_eq!(editor_repeat_label(&measure), ":|");
        measure.repeat_count = 2;
        assert_eq!(editor_repeat_label(&measure), ":| ×2");
    }

    #[test]
    fn editor_shows_markers_and_ending_continuation() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        app.chart.sections[0].measures[0].open_repeat = true;
        app.chart.sections[0].measures[0].coda = true;
        app.chart.sections[0].measures[0].ending_start = vec![1, 2];
        app.chart.sections[0].measures[1].ending_end = true;
        app.chart.sections[0].measures[1].close_repeat = true;
        app.chart.sections[0].measures[1].repeat_count = 2;
        app.chart.sections[0].measures[1].line_break_before = true;
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(1200.0, 1200.0),
                )),
                ..Default::default()
            },
            |ui| app.show_chart(ui),
        );
        let labels: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.job.text.as_str()),
                _ => None,
            })
            .collect();
        for expected in ["|:", "⊕", "┌ 1, 2. ─", "─ ─┘", ":| ×2", "↵ New line"] {
            assert!(labels.contains(&expected), "missing {expected}");
        }
        output.textures_delta.clear();
    }

    #[test]
    fn editor_measure_grid_shows_eight_with_group_gutter() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        while app.chart.sections[0].measures.len() < 16 {
            app.chart.add_measure(0);
        }

        chart_frame(&mut app, &context, Vec::new());
        let mut output = chart_frame(&mut app, &context, Vec::new());
        let mut measure_labels: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => text
                    .galley
                    .job
                    .text
                    .strip_prefix("MEASURE ")
                    .and_then(|label| label.parse::<usize>().ok())
                    .map(|index| (index, text.pos)),
                _ => None,
            })
            .collect();
        measure_labels.sort_by_key(|(index, _)| *index);

        assert_eq!(measure_labels.len(), 16);
        assert!(
            measure_labels[..8]
                .iter()
                .all(|(_, pos)| pos.y == measure_labels[0].1.y)
        );
        assert!(
            measure_labels[8..]
                .iter()
                .all(|(_, pos)| pos.y == measure_labels[8].1.y)
        );
        assert!(measure_labels[8].1.y > measure_labels[0].1.y);
        let regular_gap = measure_labels[1].1.x - measure_labels[0].1.x;
        let group_gap = measure_labels[4].1.x - measure_labels[3].1.x;
        assert!(group_gap > regular_gap + 30.0);
        assert!((measure_labels[8].1.x - measure_labels[0].1.x).abs() < 1.0);
        let paper = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) if rect.fill == theme::PAPER => Some(rect.rect),
                _ => None,
            })
            .expect("chart paper is visible");
        let cards: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect)
                    if rect.stroke.color == Color32::from_rgb(225, 225, 216) =>
                {
                    Some(rect.rect)
                }
                _ => None,
            })
            .collect();
        assert_eq!(cards.len(), 16);
        assert!(
            cards
                .iter()
                .all(|card| card.right() <= paper.right() - 20.0)
        );
        output.textures_delta.clear();

        app.chart.sections[0].measures[2].line_break_before = true;
        chart_frame(&mut app, &context, Vec::new());
        let output = chart_frame(&mut app, &context, Vec::new());
        let position = |index| chart_text_centers(&output, &format!("MEASURE {index}"))[0];
        assert!(position(3).y > position(2).y);
        assert_eq!(position(3).y, position(10).y);
        assert!(position(11).y > position(10).y);
        assert!(position(7).x - position(6).x > position(4).x - position(3).x + 30.0);
    }

    #[test]
    fn editor_measure_grid_wraps_at_narrow_window_width() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        while app.chart.sections[0].measures.len() < 8 {
            app.chart.add_measure(0);
        }
        app.chart.sections[0].measures[0].callout = Some(Callout {
            text: "A longer measure callout".into(),
            ..Default::default()
        });
        for _ in 0..3 {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(900.0, 900.0),
                    )),
                    ..Default::default()
                },
                |ui| app.show_chart(ui),
            );
            let first = chart_text_centers(&output, "MEASURE 1")[0];
            let last = chart_text_centers(&output, "MEASURE 8")[0];
            assert!(last.y > first.y);
            let paper = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect) if rect.fill == theme::PAPER => Some(rect.rect),
                    _ => None,
                })
                .expect("chart paper is visible");
            let cards: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect)
                        if rect.stroke.color == Color32::from_rgb(225, 225, 216) =>
                    {
                        Some(rect.rect)
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(cards.len(), 8);
            assert!(
                cards
                    .iter()
                    .all(|card| card.right() <= paper.right() - 20.0)
            );
            output.textures_delta.clear();
        }
    }

    #[test]
    fn chart_scroll_does_not_move_the_controls() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        for _ in 0..24 {
            app.chart.add_measure(0);
        }
        let mut render = |events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(1000.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| app.show_workspace(ui),
            );
            output.textures_delta.clear();
            output
        };
        let find_y = |output: &egui::FullOutput, label: &str| {
            output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == label => Some(text.pos.y),
                _ => None,
            })
        };
        let before = render(Vec::new());
        let settings_y = find_y(&before, "CHART SETTINGS").unwrap();
        let measure_y = find_y(&before, "MEASURE 1").unwrap();
        render(vec![egui::Event::PointerMoved(Pos2::new(150.0, 250.0))]);
        render(vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: Vec2::new(0.0, -120.0),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
        }]);
        let after = render(Vec::new());
        assert_eq!(find_y(&after, "CHART SETTINGS").unwrap(), settings_y);
        assert!(find_y(&after, "MEASURE 1").is_none_or(|y| y < measure_y));
    }

    #[test]
    fn chord_note_and_preset_note_are_clickable() {
        fn click_at(draw: impl Fn(&mut egui::Ui) -> egui::Response, target_right: bool) {
            let context = egui::Context::default();
            theme::apply(&context);
            let render = |events: Vec<egui::Event>| {
                let mut rect = egui::Rect::NOTHING;
                let mut clicked = false;
                let mut output = context.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            Pos2::ZERO,
                            Vec2::new(500.0, 300.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        let response = draw(ui);
                        rect = response.rect;
                        clicked |= response.clicked();
                    },
                );
                output.textures_delta.clear();
                (rect, clicked)
            };
            let (rect, _) = render(Vec::new());
            let position = if target_right {
                Pos2::new(rect.right() - 12.0, rect.center().y)
            } else {
                Pos2::new(rect.center().x, rect.bottom() - 15.0)
            };
            let (_, pressed) = render(vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            let (_, released) = render(vec![egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }]);
            assert!(pressed || released);
        }

        let chord = ChartDocument::default().sections[0].measures[0].chords[0].clone();
        click_at(
            |ui| {
                chord_button(
                    ui,
                    &chord,
                    false,
                    &ChartOptions::default(),
                    &MusicalKey::default(),
                )
            },
            false,
        );
        click_at(
            |ui| duration_preset_button(ui, &DURATION_PRESETS[2], false),
            true,
        );
    }

    #[test]
    fn chord_accidentals_and_numbers_share_the_same_top() {
        let context = egui::Context::default();
        theme::apply(&context);
        for accidental in [Accidental::Flat, Accidental::Sharp] {
            let mut chord = ChartDocument::default().sections[0].measures[0].chords[0].clone();
            chord.chord = ChordSymbol::Degree {
                root: ScaleDegree::new(Degree::Two, accidental),
                quality: ChordQuality::Minor7,
                bass: Some(ScaleDegree::new(Degree::Five, accidental)),
            };
            let mut rect = egui::Rect::NOTHING;
            let mut output = context.run_ui(Default::default(), |ui| {
                rect = chord_button(
                    ui,
                    &chord,
                    false,
                    &ChartOptions::default(),
                    &MusicalKey::default(),
                )
                .rect;
            });
            let shapes: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(text)
                        if ["2", "5", "\u{e260}", "\u{e262}", "7", "/"]
                            .contains(&text.galley.job.text.as_str()) =>
                    {
                        Some((
                            text.galley.job.text.clone(),
                            text.pos + text.galley.mesh_bounds.min.to_vec2(),
                            text.galley.mesh_bounds.size(),
                        ))
                    }
                    _ => None,
                })
                .collect();
            output.textures_delta.clear();
            assert_eq!(shapes.len(), 6);
            let top = shapes[0].1.y;
            for (_, position, size) in &shapes {
                assert!((position.y - top).abs() < 0.1);
                assert!(position.y >= rect.top() && position.y + size.y <= rect.bottom());
            }
            assert!(
                shapes
                    .windows(2)
                    .all(|pair| pair[0].1.x + pair[0].2.x <= pair[1].1.x)
            );
        }
    }

    #[test]
    fn editor_draws_leland_diminished_glyphs_and_larger_plus_minus() {
        let context = egui::Context::default();
        theme::apply(&context);
        let options = ChartOptions {
            diminished: SymbolStyle::Symbols,
            minor: SymbolStyle::Symbols,
            augmented: SymbolStyle::Symbols,
            ..ChartOptions::default()
        };
        for (quality, symbol) in [
            (ChordQuality::Diminished, crate::notation::DIMINISHED_GLYPH),
            (ChordQuality::Diminished7, crate::notation::DIMINISHED_GLYPH),
            (
                ChordQuality::HalfDiminished7,
                crate::notation::HALF_DIMINISHED_GLYPH,
            ),
            (ChordQuality::Augmented, '+'),
        ] {
            let mut chord = ChartDocument::default().sections[0].measures[0].chords[0].clone();
            chord.chord = ChordSymbol::Degree {
                root: ScaleDegree::new(Degree::One, Accidental::Natural),
                quality,
                bass: None,
            };
            let mut rect = egui::Rect::NOTHING;
            let mut output = context.run_ui(Default::default(), |ui| {
                rect = chord_button(ui, &chord, false, &options, &MusicalKey::default()).rect;
            });
            let part = output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == symbol.to_string() => {
                    Some((text.galley.clone(), text.pos))
                }
                _ => None,
            });
            let root = output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == "1" => {
                    Some(text.galley.mesh_bounds.translate(text.pos.to_vec2()))
                }
                _ => None,
            });
            output.textures_delta.clear();
            let (galley, pos) = part.expect("quality glyph");
            let bounds = galley.mesh_bounds.translate(pos.to_vec2());
            assert!(rect.contains_rect(bounds));
            if symbol == '+' {
                assert_eq!(
                    galley.job.sections[0].format.font_id.size,
                    LARGE_QUALITY_SIZE
                );
            } else {
                assert_eq!(
                    galley.job.sections[0].format.font_id.family,
                    theme::music_font()
                );
                assert!(
                    (6.0..=10.5).contains(&bounds.height()),
                    "{symbol:?}: {}",
                    bounds.height()
                );
                let root = root.expect("root glyph");
                assert!(bounds.height() < root.height() * 0.75);
                assert!((bounds.top() - root.top()).abs() < 0.1);
            }
        }
    }

    #[test]
    fn minor_sign_is_bold_and_centered_on_quality_text() {
        let context = egui::Context::default();
        theme::apply(&context);
        for quality in [
            ChordQuality::Minor,
            ChordQuality::Minor7,
            ChordQuality::Minor6,
            ChordQuality::Minor9,
            ChordQuality::Minor11th,
            ChordQuality::Minor13th,
        ] {
            let mut chord = ChartDocument::default().sections[0].measures[0].chords[0].clone();
            chord.chord = ChordSymbol::Degree {
                root: ScaleDegree::new(Degree::One, Accidental::Sharp),
                quality,
                bass: Some(ScaleDegree::new(Degree::Five, Accidental::Flat)),
            };
            chord.marking = ChordMarking::Hold;
            let options = ChartOptions {
                minor: SymbolStyle::Symbols,
                ..ChartOptions::default()
            };
            let mut rect = egui::Rect::NOTHING;
            let mut fallback_height = 0.0;
            let mut output = context.run_ui(Default::default(), |ui| {
                fallback_height = ui.fonts_mut(|fonts| {
                    fonts
                        .layout_no_wrap(
                            "7".into(),
                            FontId::new(12.0, FontFamily::Proportional),
                            theme::PAPER_INK,
                        )
                        .mesh_bounds
                        .height()
                });
                rect = chord_button(ui, &chord, false, &options, &MusicalKey::default()).rect;
            });
            let sign = output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect)
                    if rect.fill == theme::PAPER_INK && (rect.rect.height() - 2.0).abs() < 0.1 =>
                {
                    Some(rect.rect)
                }
                _ => None,
            });
            let root = output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == "1" => {
                    Some(text.galley.mesh_bounds.translate(text.pos.to_vec2()))
                }
                _ => None,
            });
            let suffix = output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text)
                    if ["6", "7", "9", "11", "13"].contains(&text.galley.job.text.as_str()) =>
                {
                    Some(text.galley.mesh_bounds.translate(text.pos.to_vec2()))
                }
                _ => None,
            });
            output.textures_delta.clear();
            let sign = sign.expect("bold minor sign");
            let root = root.expect("root");
            assert!(rect.contains_rect(sign));
            assert!(sign.width() >= 4.0 && sign.height() >= 1.9);
            let quality_center = suffix.map_or(root.top() + fallback_height / 2.0, |suffix| {
                suffix.center().y
            });
            assert!(
                (sign.center().y - quality_center).abs() < 0.1,
                "{quality:?}"
            );
        }
    }

    #[test]
    fn diminished_style_control_displays_the_leland_symbol() {
        let context = egui::Context::default();
        theme::apply(&context);
        context.style_mut_of(egui::Theme::Dark, |style| style.animation_time = 0.0);
        let mut options = ChartOptions {
            diminished: SymbolStyle::Symbols,
            ..ChartOptions::default()
        };
        let mut tab = OptionsTab::Notation;
        let mut page_svgs = Vec::new();
        let mut render = |events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(900.0, 900.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    show_chart_options(ui, &mut options, &mut page_svgs, &mut tab);
                },
            );
            output.textures_delta.clear();
            output
        };
        let output = render(Vec::new());
        assert!(
            output
                .shapes
                .iter()
                .any(|shape| matches!(&shape.shape, egui::Shape::Text(text)
            if text.galley.job.text == crate::notation::DIMINISHED_GLYPH.to_string()
                && text.galley.job.sections[0].format.font_id.family == theme::music_font()))
        );
    }

    #[test]
    fn chart_display_control_and_key_update_chord_labels() {
        let context = egui::Context::default();
        theme::apply(&context);
        egui_material_icons::initialize(&context);
        context.style_mut_of(egui::Theme::Dark, |style| style.animation_time = 0.0);
        let mut options = ChartOptions::default();
        let mut tab = OptionsTab::Notation;
        let mut page_svgs = Vec::new();
        let mut render_options = |events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(900.0, 900.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    show_chart_options(ui, &mut options, &mut page_svgs, &mut tab);
                },
            );
            output.textures_delta.clear();
            output
        };
        let output = render_options(Vec::new());
        let note_names = chart_text_centers(&output, "Note names")[0];
        render_options(vec![
            egui::Event::PointerMoved(note_names),
            egui::Event::PointerButton {
                pos: note_names,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        render_options(vec![egui::Event::PointerButton {
            pos: note_names,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        drop(render_options);
        assert_eq!(options.chord_display, ChordDisplay::NoteNames);

        let mut app = app();
        app.chart.sections[0].measures.truncate(1);
        if let ChordSymbol::Degree { root, .. } =
            &mut app.chart.sections[0].measures[0].chords[0].chord
        {
            root.degree = Degree::Seven;
        }
        app.chart.options = options;
        app.chart.metadata.preferred_key.tonic.letter = Letter::G;
        let output = chart_frame(&mut app, &context, Vec::new());
        assert!(!chart_text_centers(&output, "F").is_empty());
        assert!(!chart_text_centers(&output, "\u{e262}").is_empty());
        app.chart.metadata.preferred_key.tonic.letter = Letter::B;
        app.chart.metadata.preferred_key.tonic.accidental = Accidental::Flat;
        let output = chart_frame(&mut app, &context, Vec::new());
        assert!(!chart_text_centers(&output, "A").is_empty());
    }

    #[test]
    fn chord_markings_are_visible_and_fit_editor_buttons() {
        let context = egui::Context::default();
        theme::apply(&context);
        for marking in [ChordMarking::Choke, ChordMarking::Push, ChordMarking::Hold] {
            let mut chord = ChartDocument::default().sections[0].measures[0].chords[0].clone();
            chord.chord = ChordSymbol::Degree {
                root: ScaleDegree::new(Degree::Two, Accidental::Sharp),
                quality: ChordQuality::Major7,
                bass: Some(ScaleDegree::new(Degree::Five, Accidental::Flat)),
            };
            chord.marking = marking;
            chord.duration = BeatDuration::new(1, 8).unwrap();
            let mut rect = egui::Rect::NOTHING;
            let mut output = context.run_ui(Default::default(), |ui| {
                rect = chord_button(
                    ui,
                    &chord,
                    false,
                    &ChartOptions::default(),
                    &MusicalKey::default(),
                )
                .rect;
            });
            let mut found = false;
            let mut marking_bottom = 0.0_f32;
            let mut note_top = f32::INFINITY;
            for shape in &output.shapes {
                match &shape.shape {
                    egui::Shape::Text(text) => {
                        let bounds = text.galley.mesh_bounds.translate(text.pos.to_vec2());
                        assert!(
                            rect.contains_rect(bounds),
                            "{marking:?}: {bounds:?} outside {rect:?}"
                        );
                        if marking_glyph(marking)
                            .is_some_and(|glyph| text.galley.job.text == glyph.to_string())
                        {
                            found = true;
                            marking_bottom = bounds.bottom();
                        }
                        if text.galley.job.text == "\u{e1db}" {
                            note_top = bounds.top();
                        }
                    }
                    egui::Shape::Path(path) if marking == ChordMarking::Hold => {
                        assert_eq!(path.points.len(), 4);
                        assert!(path.points.iter().all(|point| rect.contains(*point)));
                        marking_bottom =
                            path.points.iter().map(|point| point.y).fold(0.0, f32::max);
                        found = true;
                    }
                    _ => {}
                }
            }
            assert!(found, "missing {marking:?}");
            assert!(marking_bottom < note_top);
            output.textures_delta.clear();
        }
    }

    #[test]
    fn chord_editor_selects_one_marking_at_a_time() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        app.selection = Some(Selection {
            section: 0,
            measure: 0,
            chord: 0,
        });
        for (label, expected) in [
            ("Choke", ChordMarking::Choke),
            ("Hold", ChordMarking::Hold),
            ("None", ChordMarking::None),
        ] {
            let mut render = |events| {
                let mut output = context.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            Pos2::ZERO,
                            Vec2::new(900.0, 900.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| app.show_chord_editor(ui),
                );
                output.textures_delta.clear();
                output
            };
            let initial = render(Vec::new());
            let position = initial
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.job.text == label => {
                        Some(text.pos + text.galley.size() / 2.0)
                    }
                    _ => None,
                })
                .unwrap();
            render(vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            render(vec![egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }]);
            assert_eq!(
                app.chart.sections[0].measures[0].chords[0].marking,
                expected
            );
        }
    }

    #[test]
    fn note_modifier_controls_update_duration_and_preserve_the_selected_modifier() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        app.selection = Some(Selection {
            section: 0,
            measure: 0,
            chord: 0,
        });
        for (label, expected) in [
            ("Dotted", BeatDuration::new(6, 1).unwrap()),
            ("Triplet", BeatDuration::new(8, 3).unwrap()),
            ("\u{e1d7}", BeatDuration::new(1, 3).unwrap()),
            ("Normal", BeatDuration::new(1, 2).unwrap()),
        ] {
            let mut render = |events| {
                let mut output = context.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            Pos2::ZERO,
                            Vec2::new(900.0, 900.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| app.show_chord_editor(ui),
                );
                output.textures_delta.clear();
                output
            };
            let initial = render(Vec::new());
            let position = initial
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.job.text == label => {
                        Some(text.pos + text.galley.mesh_bounds.center().to_vec2())
                    }
                    _ => None,
                })
                .expect("duration control");
            render(vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            render(vec![egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }]);
            assert_eq!(
                app.chart.sections[0].measures[0].chords[0].duration,
                expected
            );
        }
    }

    #[test]
    fn triplet_indicator_fits_above_note_and_round_trips() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut chart = ChartDocument::default();
        let event = &mut chart.sections[0].measures[0].chords[0];
        event.duration = BeatDuration::new(1, 3).unwrap();
        let mut rect = egui::Rect::NOTHING;
        let mut output = context.run_ui(Default::default(), |ui| {
            rect = chord_button(
                ui,
                event,
                false,
                &ChartOptions::default(),
                &MusicalKey::default(),
            )
            .rect;
        });
        let bounds = |label: &str| {
            output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.job.text == label => {
                        Some(text.galley.mesh_bounds.translate(text.pos.to_vec2()))
                    }
                    _ => None,
                })
                .unwrap()
        };
        let triplet = bounds("3");
        let note = bounds("\u{e1d7}");
        assert!(rect.contains_rect(triplet) && rect.contains_rect(note));
        assert!(triplet.bottom() < note.top());
        output.textures_delta.clear();
        let measure = &mut chart.sections[0].measures[0];
        let triplet_chord = measure.chords[0].clone();
        let mut remaining = triplet_chord.clone();
        remaining.duration = BeatDuration::new(3, 1).unwrap();
        measure.chords = vec![
            triplet_chord.clone(),
            triplet_chord.clone(),
            triplet_chord,
            remaining,
        ];
        assert_eq!(
            measure.duration_status(chart.metadata.time_signature),
            Some(std::cmp::Ordering::Equal)
        );
        assert_eq!(
            ChartDocument::from_json(&chart.to_json().unwrap()).unwrap(),
            chart
        );
    }

    #[test]
    fn dotted_notes_clear_chords_and_markings_for_every_preset() {
        let context = egui::Context::default();
        theme::apply(&context);
        for preset in &DURATION_PRESETS {
            for marking in [
                ChordMarking::None,
                ChordMarking::Choke,
                ChordMarking::Push,
                ChordMarking::Hold,
            ] {
                let mut chord = ChartDocument::default().sections[0].measures[0].chords[0].clone();
                chord.duration = preset_duration(preset, DurationModifier::Dotted);
                chord.marking = marking;
                let mut rect = egui::Rect::NOTHING;
                let mut output = context.run_ui(Default::default(), |ui| {
                    rect = chord_button(
                        ui,
                        &chord,
                        false,
                        &ChartOptions::default(),
                        &MusicalKey::default(),
                    )
                    .rect;
                });
                let mut chord_bottom = f32::NEG_INFINITY;
                let mut note_bounds = egui::Rect::NOTHING;
                let mut dot_bounds = egui::Rect::NOTHING;
                let mut note_origin_y = f32::NAN;
                let mut dot_origin_y = f32::NAN;
                for shape in &output.shapes {
                    match &shape.shape {
                        egui::Shape::Text(text) => {
                            let bounds = text.galley.mesh_bounds.translate(text.pos.to_vec2());
                            if text.galley.job.text == preset.glyph.to_string() {
                                note_bounds = bounds;
                                note_origin_y = text.pos.y;
                            } else if text.galley.job.text == "\u{e1e7}" {
                                dot_bounds = bounds;
                                dot_origin_y = text.pos.y;
                            } else {
                                chord_bottom = chord_bottom.max(bounds.bottom());
                            }
                        }
                        egui::Shape::Path(path) if marking == ChordMarking::Hold => {
                            chord_bottom = chord_bottom.max(
                                path.points
                                    .iter()
                                    .map(|point| point.y)
                                    .fold(f32::NEG_INFINITY, f32::max),
                            );
                        }
                        _ => {}
                    }
                }
                output.textures_delta.clear();
                assert!(
                    rect.contains_rect(note_bounds) && rect.contains_rect(dot_bounds),
                    "{} {marking:?}",
                    preset.name
                );
                assert!(
                    note_bounds.top().min(dot_bounds.top()) >= chord_bottom + 9.9,
                    "{} {marking:?}: {note_bounds:?}, {chord_bottom}",
                    preset.name
                );
                assert!(
                    dot_bounds.left() - note_bounds.right() >= 8.3,
                    "{} {marking:?}",
                    preset.name
                );
                assert_eq!(note_origin_y, dot_origin_y);
            }
        }
    }

    #[test]
    fn grouped_triplet_buttons_share_one_slur_and_remain_clickable() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut chords =
            vec![ChartDocument::default().sections[0].measures[0].chords[0].clone(); 3];
        for (index, chord) in chords.iter_mut().enumerate() {
            chord.duration =
                preset_duration(&DURATION_PRESETS[index + 1], DurationModifier::Triplet);
        }
        chords[1].marking = ChordMarking::Hold;
        let render = |events| {
            let mut clicked = None;
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(500.0, 300.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    clicked = triplet_group_buttons(
                        ui,
                        &chords,
                        None,
                        &ChartOptions::default(),
                        &MusicalKey::default(),
                        false,
                        |_, _, _| {},
                    )
                    .0
                },
            );
            output.textures_delta.clear();
            (output, clicked)
        };
        let (output, _) = render(Vec::new());
        let curves: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::CubicBezier(curve) => Some(curve),
                _ => None,
            })
            .collect();
        let labels: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == "3" => {
                    Some(text.galley.mesh_bounds.translate(text.pos.to_vec2()))
                }
                _ => None,
            })
            .collect();
        let notes: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text)
                    if ["\u{e1d3}", "\u{e1d5}", "\u{e1d7}"]
                        .contains(&text.galley.job.text.as_str()) =>
                {
                    Some(text.galley.mesh_bounds.translate(text.pos.to_vec2()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(curves.len(), 1);
        assert_eq!(labels.len(), 1);
        assert_eq!(notes.len(), 3);
        let hold_bottom = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Path(path) if path.points.len() == 4 => Some(
                    path.points
                        .iter()
                        .map(|point| point.y)
                        .fold(f32::NEG_INFINITY, f32::max),
                ),
                _ => None,
            })
            .next()
            .unwrap();
        assert!(labels[0].top() >= hold_bottom + 5.0);
        assert!(labels[0].bottom() < curves[0].points[0].y - 7.0);
        assert!(notes.iter().all(|note| note.top() > curves[0].points[0].y));
        assert!((curves[0].points[0].x - notes[0].center().x).abs() < 0.1);
        assert!((curves[0].points[3].x - notes[2].center().x).abs() < 0.1);
        let target = notes[1].center();
        render(vec![
            egui::Event::PointerMoved(target),
            egui::Event::PointerButton {
                pos: target,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        let (_, clicked) = render(vec![egui::Event::PointerButton {
            pos: target,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert_eq!(clicked, Some(1));
    }

    #[test]
    fn controls_panel_resizes_by_dragging_its_divider() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        let mut render = |events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(1000.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| app.show_workspace(ui),
            );
            output.textures_delta.clear();
        };
        render(Vec::new());
        let panel = || {
            egui::containers::panel::PanelState::load(&context, egui::Id::new("controls_panel"))
                .unwrap()
                .outer_rect
        };
        let before = panel();
        let start = Pos2::new(before.left(), before.center().y);
        let end = start + Vec2::new(-100.0, 0.0);
        render(vec![
            egui::Event::PointerMoved(start),
            egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        render(vec![egui::Event::PointerMoved(end)]);
        render(vec![egui::Event::PointerButton {
            pos: end,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        render(Vec::new());
        assert!(panel().width() > before.width() + 50.0);
    }

    #[test]
    fn remove_measure_button_clears_selection_and_warns_about_endings() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        app.chart.sections[0].measures[0].ending_start = vec![1];
        app.chart.sections[0].measures[1].ending_end = true;
        app.measure_selection = Some((0, 0));
        app.selection = Some(Selection {
            section: 0,
            measure: 0,
            chord: 0,
        });
        let mut render = |events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(900.0, 900.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| app.show_measure_editor(ui),
            );
            output.textures_delta.clear();
            output
        };
        let initial = render(Vec::new());
        let position = initial
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == "Remove measure" => {
                    Some(text.pos + text.galley.size() / 2.0)
                }
                _ => None,
            })
            .expect("remove measure button");
        render(vec![
            egui::Event::PointerMoved(position),
            egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        render(vec![egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert_eq!(app.chart.sections[0].measures.len(), 3);
        assert!(app.measure_selection.is_none());
        assert!(app.selection.is_none());
        assert!(
            app.status
                .as_ref()
                .is_some_and(|(error, message)| *error && message.contains("ending"))
        );
        assert!(app.is_dirty());
    }

    #[test]
    fn preset_note_glyphs_fit_their_buttons() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut output = context.run_ui(Default::default(), |ui| {
            for preset in &DURATION_PRESETS {
                let music = duration_galleys(ui, preset.duration, theme::INK);
                assert!(music.size().x <= 46.0, "{} note", preset.name);
                assert!(music.size().y <= 42.0, "{} note", preset.name);
            }
        });
        output.textures_delta.clear();
    }

    #[test]
    fn narrow_measure_wraps_triplet_group_and_scrolls_to_all_chords() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        app.chart.sections[0].measures.truncate(1);
        let measure = &mut app.chart.sections[0].measures[0];
        let mut triplet = measure.chords[0].clone();
        triplet.duration = BeatDuration::new(1, 3).unwrap();
        measure.chords = vec![
            measure.chords[0].clone(),
            triplet.clone(),
            triplet.clone(),
            triplet,
        ];
        let mut render = |events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(250.0, 900.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| app.show_chart(ui),
            );
            output.textures_delta.clear();
            output
        };
        for _ in 0..3 {
            render(Vec::new());
        }

        let output = render(Vec::new());
        let (curve, clip) = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::CubicBezier(curve) => Some((curve.clone(), shape.clip_rect)),
                _ => None,
            })
            .expect("group slur");
        let plain_note = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == "\u{e1d2}" => {
                    Some(text.galley.mesh_bounds.translate(text.pos.to_vec2()))
                }
                _ => None,
            })
            .unwrap();
        assert!(curve.points[0].y > plain_note.bottom());
        let paper = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) if rect.fill == theme::PAPER => Some(rect.rect),
                _ => None,
            })
            .unwrap();
        assert!(paper.right() <= 226.0, "paper extends to {}", paper.right());
        assert!(
            curve.points[3].x > clip.right(),
            "test requires horizontal overflow: curve {:?}, clip {:?}, paper {:?}",
            curve.points,
            clip,
            paper
        );
        let target = Pos2::new(clip.center().x, curve.points[0].y);
        render(vec![
            egui::Event::PointerMoved(target),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(-300.0, 0.0),
                phase: egui::TouchPhase::Move,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        let scrolled = render(Vec::new());
        let (after, after_clip) = scrolled
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::CubicBezier(curve) => Some((curve, shape.clip_rect)),
                _ => None,
            })
            .expect("scrolled slur");
        assert!(after.points[0].x < curve.points[0].x);
        assert!(after.points[3].x <= after_clip.right());
        let note = scrolled
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text)
                    if text.galley.job.text == "\u{e1d7}"
                        && shape
                            .clip_rect
                            .contains(text.pos + text.galley.mesh_bounds.center().to_vec2()) =>
                {
                    Some(text.pos + text.galley.mesh_bounds.center().to_vec2())
                }
                _ => None,
            })
            .max_by(|a, b| a.x.total_cmp(&b.x))
            .expect("visible scrolled note");
        render(vec![
            egui::Event::PointerMoved(note),
            egui::Event::PointerButton {
                pos: note,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        render(vec![egui::Event::PointerButton {
            pos: note,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert!(app.selection.is_some_and(|selection| selection.chord == 3));
    }

    #[test]
    fn chart_panels_keep_right_margin_with_dense_measures() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        app.chart.add_section();
        for _ in 0..4 {
            app.chart.add_measure(1);
        }
        let chord = app.chart.sections[1].measures[0].chords[0].clone();
        app.chart.sections[1].measures[0].chords = vec![chord; 4];

        for _ in 0..4 {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(920.0, 900.0),
                    )),
                    ..Default::default()
                },
                |ui| app.show_chart(ui),
            );
            let paper = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect) if rect.fill == theme::PAPER => Some(rect.rect),
                    _ => None,
                })
                .expect("chart paper is visible");
            output.textures_delta.clear();
            assert!(paper.right() <= 896.0, "paper extends to {}", paper.right());
        }
    }

    #[test]
    fn toolbar_fits_at_minimum_window_width() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        app.chart.metadata.title = "Unsaved".into();
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(900.0, 600.0),
                )),
                ..Default::default()
            },
            |ui| app.show_toolbar(ui),
        );
        let right = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.pos.x + text.galley.mesh_bounds.max.x),
                _ => None,
            })
            .fold(0.0_f32, f32::max);
        output.textures_delta.clear();
        assert!(right <= 900.0, "toolbar text extends to {right}");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn midi_drag_handle_requests_drag_only_after_pointer_moves() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        let render = |app: &mut GigCraftApp, events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(900.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| app.show_toolbar(ui),
            );
            output.textures_delta.clear();
            output
        };
        let output = render(&mut app, Vec::new());
        let position = chart_text_centers(&output, "Drag MIDI")[0];
        render(
            &mut app,
            vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert!(!app.midi_drag_requested);
        render(
            &mut app,
            vec![egui::Event::PointerMoved(position + Vec2::new(20.0, 0.0))],
        );
        assert!(app.midi_drag_requested);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn midi_drag_restores_pointer_release_after_native_drag() {
        let context = egui::Context::default();
        let mut app = app();
        let position = Pos2::new(50.0, 50.0);
        let mut output = context.run_ui(
            egui::RawInput {
                events: vec![egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |_| {},
        );
        output.textures_delta.clear();
        app.midi_drag_reset_pointer = true;
        let mut input = egui::RawInput::default();
        eframe::App::raw_input_hook(&mut app, &context, &mut input);
        assert!(matches!(
            input.events.as_slice(),
            [egui::Event::PointerButton {
                button: egui::PointerButton::Primary,
                pressed: false,
                ..
            }]
        ));
        let mut output = context.run_ui(input, |_| {});
        output.textures_delta.clear();
        assert!(!context.input(|input| input.pointer.primary_down()));
    }

    #[test]
    fn export_menu_shows_formats_at_minimum_width() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        let mut render = |events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(900.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| app.show_toolbar(ui),
            );
            output.textures_delta.clear();
            output
        };
        let output = render(Vec::new());
        let position = chart_text_centers(&output, "Export...")[0];
        render(vec![
            egui::Event::PointerMoved(position),
            egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        render(vec![egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        let output = render(Vec::new());
        for label in ["SVG...", "PDF...", "MusicXML...", "MIDI..."] {
            let (bounds, clip) = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.job.text == label => Some((
                        text.galley.mesh_bounds.translate(text.pos.to_vec2()),
                        shape.clip_rect,
                    )),
                    _ => None,
                })
                .expect("export option is visible");
            assert!(clip.contains_rect(bounds), "{label} is clipped");
        }
    }

    #[test]
    fn export_does_not_mark_edits_as_saved() {
        let mut app = app();
        app.chart.metadata.title = "Unsaved edits".into();
        for format in [
            ExportFormat::Svg,
            ExportFormat::Pdf,
            ExportFormat::MusicXml,
            ExportFormat::Midi,
        ] {
            app.pending = Some(PendingFile::Export(
                Promise::from_ready(Ok(FileResult::Saved)),
                format,
            ));
            app.finish_file_operation();
            assert!(app.is_dirty());
            assert!(
                app.status
                    .as_ref()
                    .is_some_and(|(error, message)| !error && message.contains(format.label()))
            );
        }
    }

    #[test]
    fn invalid_chart_cannot_start_export() {
        let mut app = app();
        app.chart.metadata.title.clear();
        for format in [
            ExportFormat::Svg,
            ExportFormat::Pdf,
            ExportFormat::MusicXml,
            ExportFormat::Midi,
        ] {
            app.start_export(&egui::Context::default(), format);
            assert!(app.pending.is_none());
            assert!(app.status.as_ref().unwrap().0);
        }
    }

    #[test]
    fn musicxml_export_reports_unrepresentable_sections_before_opening_a_dialog() {
        let mut app = app();
        app.chart.sections[0].measures.clear();
        app.start_export(&egui::Context::default(), ExportFormat::MusicXml);
        assert!(app.pending.is_none());
        assert!(
            app.status
                .as_ref()
                .is_some_and(|(error, message)| *error && message.contains("section"))
        );
    }

    #[test]
    fn docked_preview_resizes_scrolls_and_can_be_closed() {
        fn render(
            app: &mut GigCraftApp,
            context: &egui::Context,
            events: Vec<egui::Event>,
        ) -> egui::FullOutput {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(900.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    app.show_toolbar(ui);
                    app.show_workspace(ui);
                },
            );
            output.textures_delta.clear();
            output
        }
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        app.preview_open = true;
        render(&mut app, &context, Vec::new());
        let output = render(&mut app, &context, Vec::new());
        let preview = || {
            egui::containers::panel::PanelState::load(&context, egui::Id::new("preview_panel"))
                .unwrap()
                .outer_rect
        };
        let controls =
            egui::containers::panel::PanelState::load(&context, egui::Id::new("controls_panel"))
                .unwrap()
                .outer_rect;
        let before = preview();
        assert!(before.right() <= controls.left() + 1.0);
        assert!(chart_text_centers(&output, "CHART")[0].y < before.top());
        assert!(chart_text_centers(&output, "CHART PREVIEW")[0].y > before.top());
        assert!(before.top() >= 160.0);

        let start = Pos2::new(before.center().x, before.top() + 2.0);
        let end = start - Vec2::new(0.0, 70.0);
        render(
            &mut app,
            &context,
            vec![
                egui::Event::PointerMoved(start),
                egui::Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        render(&mut app, &context, vec![egui::Event::PointerMoved(end)]);
        render(
            &mut app,
            &context,
            vec![egui::Event::PointerButton {
                pos: end,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let output = render(&mut app, &context, Vec::new());
        assert!(
            preview().height() > before.height() + 40.0,
            "before {before:?}, after {:?}",
            preview()
        );
        let texture = app.preview_textures[0].id();
        let image_top = |output: &egui::FullOutput| {
            output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect) if rect.fill_texture_id() == texture => {
                        Some(rect.rect.top())
                    }
                    _ => None,
                })
                .expect("preview image")
        };
        let top = image_top(&output);
        let pointer = preview().center();
        render(
            &mut app,
            &context,
            vec![
                egui::Event::PointerMoved(pointer),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: Vec2::new(0.0, -100.0),
                    phase: egui::TouchPhase::Move,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let output = render(&mut app, &context, Vec::new());
        assert!(image_top(&output) < top);

        let close = chart_text_centers(&output, "Close")[0];
        render(
            &mut app,
            &context,
            vec![
                egui::Event::PointerMoved(close),
                egui::Event::PointerButton {
                    pos: close,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        render(
            &mut app,
            &context,
            vec![egui::Event::PointerButton {
                pos: close,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!app.preview_open);
        let output = render(&mut app, &context, Vec::new());
        assert!(chart_text_centers(&output, "CHART PREVIEW").is_empty());
        let open = chart_text_centers(&output, "Preview")[0];
        render(
            &mut app,
            &context,
            vec![
                egui::Event::PointerMoved(open),
                egui::Event::PointerButton {
                    pos: open,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        render(
            &mut app,
            &context,
            vec![egui::Event::PointerButton {
                pos: open,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(app.preview_open);
        assert!(
            !chart_text_centers(&render(&mut app, &context, Vec::new()), "CHART PREVIEW")
                .is_empty()
        );
    }

    #[test]
    fn unsupported_fractional_duration_reports_preview_and_export_errors() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        app.chart.sections[0].measures[0].chords[0].duration = BeatDuration::new(5, 7).unwrap();
        app.start_export(&context, ExportFormat::Pdf);
        assert!(app.pending.is_none());
        assert!(app.status.as_ref().is_some_and(|(error, message)| *error
            && message.contains("measure 1, chord 1")
            && message.contains("5/7")));
        app.preview_open = true;
        let mut output = context.run_ui(Default::default(), |ui| app.show_preview(ui));
        output.textures_delta.clear();
        assert!(
            app.preview_error.as_ref().is_some_and(
                |error| error.contains("5/7") && error.contains("Choose a standard note")
            )
        );
    }

    #[test]
    fn preview_rasterizes_text_and_tracks_chart_edits() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut app = app();
        app.chart.options.measure_barlines = true;
        app.chart.sections[0].measures[0].chords[0].marking = ChordMarking::Hold;
        app.chart.sections[0].measures[1].chords[0].marking = ChordMarking::Push;
        app.chart.sections[0].measures[2].chords[0].marking = ChordMarking::Choke;
        let svg = svg::render_pages(&app.chart).unwrap().remove(0);
        let image = rasterize_preview(&svg).unwrap();
        let fonts = egui::FontDefinitions::default();
        let font = ttf_parser::Face::parse(&fonts.font_data["Ubuntu-Light"].font, 0).unwrap();
        for ch in ['b', '#', 'Δ', '°', '—'] {
            assert!(font.glyph_index(ch).is_some(), "preview font lacks {ch}");
        }
        let mut dark_pixels = 0;
        for y in 45..80 {
            for x in 110..400 {
                if image.pixels[y * image.size[0] + x].r() < 160 {
                    dark_pixels += 1;
                }
            }
        }
        assert!(dark_pixels > 30, "title text must appear in preview");

        app.preview_open = true;
        let mut output = context.run_ui(Default::default(), |ui| app.show_preview(ui));
        output.textures_delta.clear();
        assert!(!app.preview_textures.is_empty());
        app.chart.metadata.title.clear();
        let mut output = context.run_ui(Default::default(), |ui| app.show_preview(ui));
        output.textures_delta.clear();
        assert!(app.preview_textures.is_empty());
        assert!(app.preview_error.is_some());
        app.chart.metadata.title = "Updated".into();
        let mut output = context.run_ui(Default::default(), |ui| app.show_preview(ui));
        output.textures_delta.clear();
        assert!(!app.preview_textures.is_empty());
        assert_eq!(
            app.preview_chart.as_ref().unwrap().metadata.title,
            "Updated"
        );
    }

    #[test]
    fn migrated_chart_is_unsaved_until_written() {
        let mut app = app();
        let mut legacy = ChartDocument {
            schema_version: 1,
            ..ChartDocument::default()
        };
        legacy.metadata.preferred_key.tonic.letter = Letter::A;
        legacy.metadata.preferred_key.mode = KeyMode::Minor;
        app.pending = Some(PendingFile::Open(Promise::from_ready(Ok(
            FileResult::Opened(legacy.to_json().unwrap()),
        ))));
        app.finish_file_operation();
        assert!(app.is_dirty());
        assert_eq!(app.chart.metadata.preferred_key.tonic.letter, Letter::C);
    }

    #[test]
    fn opening_a_keyless_older_chart_defaults_to_c_and_is_unsaved() {
        let mut value = serde_json::to_value(ChartDocument::default()).unwrap();
        value["schema_version"] = serde_json::json!(7);
        value["metadata"]["preferred_key"] = serde_json::Value::Null;
        value["options"]
            .as_object_mut()
            .unwrap()
            .remove("chord_display");
        let mut app = app();
        app.pending = Some(PendingFile::Open(Promise::from_ready(Ok(
            FileResult::Opened(value.to_string()),
        ))));
        app.finish_file_operation();
        assert!(app.is_dirty());
        assert_eq!(app.chart.metadata.preferred_key, MusicalKey::default());
        assert_eq!(app.chart.options.chord_display, ChordDisplay::Degrees);
    }

    #[test]
    fn metadata_editor_keeps_optional_values_and_accepts_composer_input() {
        let context = egui::Context::default();
        theme::apply(&context);
        let mut metadata = ChartMetadata::default();
        let before = metadata.clone();
        let mut output = context.run_ui(Default::default(), |ui| {
            show_metadata(ui, &mut metadata);
        });
        output.textures_delta.clear();
        assert_eq!(metadata, before);

        context.memory_mut(|memory| memory.request_focus(egui::Id::new("chart_composer")));
        let mut output = context.run_ui(
            egui::RawInput {
                events: vec![egui::Event::Text("Composer".to_owned())],
                ..Default::default()
            },
            |ui| show_metadata(ui, &mut metadata),
        );
        output.textures_delta.clear();
        assert_eq!(metadata.composer.as_deref(), Some("Composer"));
        assert_eq!(metadata.preferred_key, MusicalKey::default());
        assert!(metadata.tempo.is_none());
    }

    #[test]
    fn metadata_round_trips_without_changing_chord_durations() {
        let mut chart = ChartDocument::default();
        let original = chart.sections[0].measures[0].chords[0].duration;
        chart.metadata.composer = Some("Composer".to_owned());
        chart.metadata.preferred_key = MusicalKey {
            tonic: PitchClass {
                letter: Letter::B,
                accidental: Accidental::Flat,
            },
            mode: KeyMode::Major,
        };
        chart.metadata.time_signature = crate::model::TimeSignature {
            numerator: 6,
            denominator: 8,
        };
        chart.metadata.tempo = Some(Tempo {
            beats_per_minute: 90,
            beat_unit: NoteValue::Eighth,
        });
        assert_eq!(
            chart.sections[0].measures[0].duration_status(chart.metadata.time_signature),
            Some(std::cmp::Ordering::Greater)
        );
        assert_eq!(chart.sections[0].measures[0].chords[0].duration, original);

        for measure in &mut chart.sections[0].measures {
            measure.chords[0].duration = BeatDuration::new(3, 1).unwrap();
        }
        let restored = ChartDocument::from_json(&chart.to_json().unwrap()).unwrap();
        assert_eq!(restored, chart);
    }

    #[test]
    fn invalid_open_preserves_the_current_chart() {
        let mut app = app();
        app.chart.metadata.title = "My edits".to_owned();
        let original = app.chart.clone();
        app.pending = Some(PendingFile::Open(Promise::from_ready(Ok(
            FileResult::Opened("not json".to_owned()),
        ))));

        app.finish_file_operation();

        assert_eq!(app.chart, original);
        assert!(app.is_dirty());
        assert!(matches!(app.status, Some((true, _))));
    }

    #[test]
    fn svg_file_import_targets_and_errors_preserve_existing_content() {
        let mut app = app();
        let callout = Callout {
            svg_enabled: true,
            svg: Some(CalloutSvg {
                source: "<circle r=\"5\"/>".into(),
                ..CalloutSvg::default()
            }),
            ..Callout::default()
        };
        app.chart.sections[0].callout = Some(callout.clone());
        app.chart.sections[0].measures[0].callout = Some(callout.clone());
        app.chart.sections[0].measures[0].chords[0].callout = Some(callout);
        app.chart.page_svgs.push(PageSvg::default());
        let selection = Selection {
            section: 0,
            measure: 0,
            chord: 0,
        };
        let source = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\"><rect width=\"10\" height=\"10\"/></svg>";
        for target in [
            SvgTarget::Section(0),
            SvgTarget::Measure(0, 0),
            SvgTarget::Chord(selection),
            SvgTarget::Page(0),
        ] {
            app.pending = Some(PendingFile::OpenSvg(
                Promise::from_ready(Ok(FileResult::Opened(format!("\u{feff}{source}")))),
                target,
            ));
            app.finish_file_operation();
            assert!(app.status.as_ref().is_some_and(|(error, _)| !error));
        }
        let section = &app.chart.sections[0];
        assert_eq!(
            section
                .callout
                .as_ref()
                .unwrap()
                .svg
                .as_ref()
                .unwrap()
                .source,
            source
        );
        assert_eq!(
            section.measures[0]
                .callout
                .as_ref()
                .unwrap()
                .svg
                .as_ref()
                .unwrap()
                .source,
            source
        );
        assert_eq!(
            section.measures[0].chords[0]
                .callout
                .as_ref()
                .unwrap()
                .svg
                .as_ref()
                .unwrap()
                .source,
            source
        );
        assert_eq!(app.chart.page_svgs[0].source, source);
        assert!(app.is_dirty());
        let original = app.chart.clone();
        for result in [
            Ok(FileResult::Opened("<svg".into())),
            Ok(FileResult::Cancelled),
            Err("read failed".into()),
        ] {
            let cancelled = matches!(&result, Ok(FileResult::Cancelled));
            app.pending = Some(PendingFile::OpenSvg(
                Promise::from_ready(result),
                SvgTarget::Page(0),
            ));
            app.finish_file_operation();
            assert_eq!(app.chart, original);
            if !cancelled {
                assert!(app.status.as_ref().is_some_and(|(error, _)| *error));
            }
        }
        app.pending = Some(PendingFile::OpenSvg(
            Promise::from_ready(Ok(FileResult::Opened(source.into()))),
            SvgTarget::Page(99),
        ));
        app.finish_file_operation();
        assert!(app.status.as_ref().unwrap().1.contains("destination"));
        assert_eq!(app.chart, original);
    }

    #[test]
    fn successful_save_tracks_the_saved_snapshot() {
        let mut app = app();
        app.chart.metadata.title = "Saved version".to_owned();
        let snapshot = app.chart.clone();
        app.pending = Some(PendingFile::Save(
            Promise::from_ready(Ok(FileResult::Saved)),
            snapshot,
        ));
        app.chart.metadata.title = "Newer edit".to_owned();

        app.finish_file_operation();

        assert_eq!(app.saved_chart.metadata.title, "Saved version");
        assert!(app.is_dirty());
    }

    #[test]
    fn opening_a_valid_chart_resets_selection_and_dirty_state() {
        let mut app = app();
        let mut chart = ChartDocument::default();
        chart.metadata.title = "Loaded".to_owned();
        app.selection = Some(Selection {
            section: 0,
            measure: 0,
            chord: 0,
        });
        app.pending = Some(PendingFile::Open(Promise::from_ready(Ok(
            FileResult::Opened(chart.to_json().unwrap()),
        ))));

        app.finish_file_operation();

        assert_eq!(app.chart, chart);
        assert!(!app.is_dirty());
        assert!(app.selection.is_none());
    }
}
