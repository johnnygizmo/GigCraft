use std::fmt::Write;

use crate::{
    model::{
        BeatDuration, Callout, CalloutPlacement, ChartDocument, ChartOptions, ChordEvent,
        ChordMarking, ChordSymbol, HeadingPlacement, Measure, MusicalKey, NoteValue, Section,
        TimeSignature,
    },
    notation::{
        AUGMENTATION_DOT_GAP_EM, ChordPartKind, DurationModifier, DurationPreset,
        LARGE_QUALITY_SIZE, MINOR_SIGN_THICKNESS, MUSIC_QUALITY_HEIGHT, accidental_glyph,
        chord_parts, marking_glyph, matching_preset, same_duration, triplet_groups,
    },
};

const PAGE_WIDTH: f32 = 1000.0;
const LEFT: f32 = 50.0;
const CONTENT_WIDTH: f32 = 900.0;
const RHYTHM_NOTE_SIZE: f32 = 14.0;

pub(crate) fn parse(svg: &str) -> Result<resvg::usvg::Tree, String> {
    let fonts = eframe::egui::FontDefinitions::default();
    let font = fonts
        .font_data
        .get("Ubuntu-Light")
        .ok_or("Built-in score font is unavailable")?;
    let mut options = resvg::usvg::Options::default();
    options.fontdb_mut().load_font_data(font.font.to_vec());
    options.fontdb_mut().set_sans_serif_family("Ubuntu");
    resvg::usvg::Tree::from_data(svg.as_bytes(), &options)
        .map_err(|error| format!("Could not parse rendered SVG: {error}"))
}

pub(crate) fn snippet(source: &str) -> Result<String, String> {
    let source = source.trim();
    if source.is_empty() {
        return Err("SVG cannot be empty".into());
    }
    let wrapped;
    let svg = if source.starts_with("<svg") || source.starts_with("<?xml") {
        source
    } else {
        wrapped = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\">{source}</svg>"
        );
        &wrapped
    };
    let mut options = resvg::usvg::Options::default();
    let has_image = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let external = has_image.clone();
    options.image_href_resolver.resolve_string = Box::new(move |_, _| {
        external.store(true, std::sync::atomic::Ordering::Relaxed);
        None
    });
    let embedded = has_image.clone();
    options.image_href_resolver.resolve_data = Box::new(move |_, _, _| {
        embedded.store(true, std::sync::atomic::Ordering::Relaxed);
        None
    });
    let fonts = eframe::egui::FontDefinitions::default();
    let font = fonts
        .font_data
        .get("Ubuntu-Light")
        .ok_or("Built-in score font is unavailable")?;
    options.fontdb_mut().load_font_data(font.font.to_vec());
    options.fontdb_mut().set_sans_serif_family("Ubuntu");
    let tree = resvg::usvg::Tree::from_data(svg.as_bytes(), &options)
        .map_err(|error| format!("Invalid SVG: {error}"))?;
    if has_image.load(std::sync::atomic::Ordering::Relaxed) {
        return Err("SVG snippets cannot reference images".into());
    }
    Ok(tree.to_string(&resvg::usvg::WriteOptions::default()))
}

fn svg_image(
    svg: &mut String,
    source: &str,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    class: &str,
) -> Result<(), String> {
    let source = snippet(source)?;
    let mut encoded = String::new();
    for byte in source.bytes() {
        write!(encoded, "%{byte:02X}").unwrap();
    }
    writeln!(svg, "<image class=\"{class}\" x=\"{x}\" y=\"{y}\" width=\"{width}\" height=\"{height}\" preserveAspectRatio=\"xMidYMid meet\" href=\"data:image/svg+xml,{encoded}\"/>").unwrap();
    Ok(())
}

struct RhythmNote {
    glyph: ttf_parser::GlyphId,
    bounds: ttf_parser::Rect,
    dot: Option<(ttf_parser::GlyphId, ttf_parser::Rect)>,
    scale: f32,
}

impl RhythmNote {
    fn new(
        music: &ttf_parser::Face<'_>,
        preset: &DurationPreset,
        dotted: bool,
    ) -> Result<Self, String> {
        let glyph = music
            .glyph_index(preset.glyph)
            .ok_or("Rhythm note is missing from Leland")?;
        let bounds = music
            .glyph_bounding_box(glyph)
            .ok_or("Rhythm note has no bounds")?;
        let dot = if dotted {
            let glyph = music
                .glyph_index('\u{e1e7}')
                .ok_or("Augmentation dot is missing from Leland")?;
            let bounds = music
                .glyph_bounding_box(glyph)
                .ok_or("Augmentation dot has no bounds")?;
            Some((glyph, bounds))
        } else {
            None
        };
        Ok(Self {
            glyph,
            bounds,
            dot,
            scale: RHYTHM_NOTE_SIZE / f32::from(music.units_per_em()),
        })
    }

    fn width(&self) -> f32 {
        f32::from(self.bounds.x_max - self.bounds.x_min) * self.scale
            + self.dot.map_or(0.0, |(_, bounds)| {
                RHYTHM_NOTE_SIZE * AUGMENTATION_DOT_GAP_EM
                    + f32::from(bounds.x_max - bounds.x_min) * self.scale
            })
    }

    fn height(&self) -> f32 {
        f32::from(self.bounds.y_max - self.bounds.y_min) * self.scale
    }

    fn draw(
        &self,
        svg: &mut String,
        music: &ttf_parser::Face<'_>,
        x: f32,
        bottom: f32,
    ) -> Result<(), String> {
        let origin_x = x - self.width() / 2.0 - f32::from(self.bounds.x_min) * self.scale;
        let origin_y = bottom + f32::from(self.bounds.y_min) * self.scale;
        let mut path = SvgPath(String::new());
        music
            .outline_glyph(self.glyph, &mut path)
            .ok_or("Could not outline rhythm note")?;
        writeln!(svg, "<path class=\"rhythm-note\" d=\"{}\" transform=\"translate({origin_x} {origin_y}) scale({} -{})\"/>", path.0, self.scale, self.scale).unwrap();
        if let Some((glyph, bounds)) = self.dot {
            let mut path = SvgPath(String::new());
            music
                .outline_glyph(glyph, &mut path)
                .ok_or("Could not outline augmentation dot")?;
            let dot_x = origin_x
                + f32::from(self.bounds.x_max - bounds.x_min) * self.scale
                + RHYTHM_NOTE_SIZE * AUGMENTATION_DOT_GAP_EM;
            writeln!(svg, "<path class=\"rhythm-dot\" d=\"{}\" transform=\"translate({dot_x} {origin_y}) scale({} -{})\"/>", path.0, self.scale, self.scale).unwrap();
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Column {
    content_width: f32,
    left_pad: f32,
    right_pad: f32,
}

impl Column {
    fn width(self) -> f32 {
        self.content_width + self.left_pad + self.right_pad
    }
}

struct MeasurePosition {
    index: usize,
    x: f32,
    baseline: f32,
    column: Column,
}

struct RenderSettings<'a> {
    time_signature: TimeSignature,
    options: &'a ChartOptions,
    key: &'a MusicalKey,
    font: &'a ttf_parser::Face<'a>,
    music: &'a ttf_parser::Face<'a>,
}

struct SvgPath(String);

impl ttf_parser::OutlineBuilder for SvgPath {
    fn move_to(&mut self, x: f32, y: f32) {
        write!(self.0, "M{x} {y}").unwrap();
    }
    fn line_to(&mut self, x: f32, y: f32) {
        write!(self.0, "L{x} {y}").unwrap();
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        write!(self.0, "Q{x1} {y1} {x} {y}").unwrap();
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        write!(self.0, "C{x1} {y1} {x2} {y2} {x} {y}").unwrap();
    }
    fn close(&mut self) {
        self.0.push('Z');
    }
}

fn tempo_glyph(svg: &mut String, unit: NoteValue, x: f32, y: f32) -> Result<(), String> {
    let character = match unit {
        NoteValue::Whole => '\u{e1d2}',
        NoteValue::Half => '\u{e1d3}',
        NoteValue::Quarter => '\u{e1d5}',
        NoteValue::Eighth => '\u{e1d7}',
        NoteValue::Sixteenth => '\u{e1d9}',
        NoteValue::ThirtySecond => '\u{e1db}',
    };
    let font = ttf_parser::Face::parse(include_bytes!(env!("LELAND_FONT_PATH")), 0)
        .map_err(|error| format!("Could not read Leland font: {error:?}"))?;
    let id = font
        .glyph_index(character)
        .ok_or("Tempo glyph missing from Leland")?;
    let bounds = font
        .glyph_bounding_box(id)
        .ok_or("Tempo glyph has no bounds")?;
    let mut path = SvgPath(String::new());
    font.outline_glyph(id, &mut path)
        .ok_or("Could not outline tempo glyph")?;
    let scale = 28.0 / f32::from(font.units_per_em());
    let cx = (f32::from(bounds.x_min) + f32::from(bounds.x_max)) / 2.0;
    let cy = (f32::from(bounds.y_min) + f32::from(bounds.y_max)) / 2.0;
    writeln!(svg, "<path class=\"tempo-note\" d=\"{}\" transform=\"translate({x} {y}) scale({scale} -{scale}) translate({} {})\"/>", path.0, -cx, -cy).unwrap();
    Ok(())
}

fn draw_marking(
    svg: &mut String,
    music: &ttf_parser::Face<'_>,
    marking: ChordMarking,
    x: f32,
    y: f32,
) -> Result<(), String> {
    let Some(character) = marking_glyph(marking) else {
        return Ok(());
    };
    let id = music
        .glyph_index(character)
        .ok_or("Chord marking is missing from Leland")?;
    let bounds = music
        .glyph_bounding_box(id)
        .ok_or("Chord marking has no bounds")?;
    let scale = 14.0 / f32::from(bounds.y_max - bounds.y_min);
    let mut path = SvgPath(String::new());
    music
        .outline_glyph(id, &mut path)
        .ok_or("Could not outline chord marking")?;
    let cx = f32::from(bounds.x_min + bounds.x_max) / 2.0;
    let cy = f32::from(bounds.y_min + bounds.y_max) / 2.0;
    writeln!(svg, "<path class=\"chord-marking\" data-marking=\"{}\" d=\"{}\" transform=\"translate({x} {y}) scale({scale} -{scale}) translate({} {})\"/>",
        if marking == ChordMarking::Choke { "choke" } else { "push" }, path.0, -cx, -cy).unwrap();
    Ok(())
}

fn escape(text: &str) -> String {
    let mut result = String::new();
    for ch in text.chars() {
        match ch {
            '&' => result.push_str("&amp;"),
            '<' => result.push_str("&lt;"),
            '>' => result.push_str("&gt;"),
            '"' => result.push_str("&quot;"),
            '\'' => result.push_str("&apos;"),
            '\t' | '\n' | '\r' => result.push(' '),
            ch if ch >= '\u{20}' && ch != '\u{fffe}' && ch != '\u{ffff}' => result.push(ch),
            _ => result.push('\u{fffd}'),
        }
    }
    result
}

fn text(svg: &mut String, x: f32, y: f32, size: u32, max_width: f32, value: &str, extra: &str) {
    let length = value.chars().count() as f32 * size as f32 * 0.65;
    let fit = if length > max_width {
        format!(" textLength=\"{max_width}\" lengthAdjust=\"spacingAndGlyphs\"")
    } else {
        String::new()
    };
    writeln!(
        svg,
        "<text x=\"{x}\" y=\"{y}\" font-size=\"{size}\"{fit} {extra}>{}</text>",
        escape(value)
    )
    .unwrap();
}

fn callout_lines(callout: &Callout) -> Vec<String> {
    let mut result = Vec::new();
    for line in callout.text.split('\n') {
        let chars: Vec<_> = line.trim_end_matches('\r').chars().collect();
        if chars.is_empty() {
            result.push(String::new());
        } else {
            result.extend(chars.chunks(24).map(|chunk| chunk.iter().collect()));
        }
    }
    result
}

fn callout_size(callout: &Callout) -> (f32, f32) {
    if let Some(svg) = callout.svg.as_ref().filter(|_| callout.svg_enabled) {
        return (f32::from(svg.width), f32::from(svg.height));
    }
    let lines = callout_lines(callout);
    let width = lines
        .iter()
        .map(|line| line.chars().count())
        .max()
        .unwrap_or(0) as f32
        * 8.0
        + 14.0;
    (width.max(20.0), lines.len() as f32 * 16.0 + 8.0)
}

fn draw_callout(
    svg: &mut String,
    callout: &Callout,
    center_x: f32,
    top: f32,
    target: &str,
) -> Result<(), String> {
    let (width, height) = callout_size(callout);
    let x = center_x - width / 2.0 + f32::from(callout.x_offset);
    let top = top + f32::from(callout.y_offset);
    writeln!(
        svg,
        "<g class=\"callout\" data-target=\"{target}\" data-placement=\"{}\">",
        if callout.placement == CalloutPlacement::Above {
            "above"
        } else {
            "below"
        }
    )
    .unwrap();
    if let Some(image) = callout.svg.as_ref().filter(|_| callout.svg_enabled) {
        svg_image(svg, &image.source, x, top, width, height, "callout-svg")?;
    } else {
        if callout.boxed {
            writeln!(svg, "<rect x=\"{x}\" y=\"{top}\" width=\"{width}\" height=\"{height}\" fill=\"white\" stroke=\"#222\"/>").unwrap();
        }
        for (index, line) in callout_lines(callout).iter().enumerate() {
            text(
                svg,
                x + 7.0,
                top + 16.0 + index as f32 * 16.0,
                12,
                width - 14.0,
                line,
                "class=\"callout-text\"",
            );
        }
    }
    svg.push_str("</g>\n");
    Ok(())
}

#[derive(Default)]
struct RowCallouts {
    section_above: f32,
    measure_above: f32,
    chord_above: f32,
    section_below: f32,
    measure_below: f32,
    chord_below: f32,
    bottom_extra: f32,
    top_extra: f32,
    top: f32,
}

impl RowCallouts {
    fn above(&self) -> f32 {
        self.section_above + self.measure_above + self.chord_above + self.top_extra
    }
    fn below(&self) -> f32 {
        self.section_below + self.measure_below + self.chord_below
    }
    fn bottom(&self) -> f32 {
        if self.below() > 0.0 {
            30.0 + self.below() + self.bottom_extra
        } else {
            23.0 + self.bottom_extra
        }
    }
    fn top(&self) -> f32 {
        self.top.max(23.0)
    }
}

fn row_callouts(
    section: &Section,
    start: usize,
    count: usize,
    time_signature: TimeSignature,
    font: &ttf_parser::Face<'_>,
    music: &ttf_parser::Face<'_>,
    options: &ChartOptions,
    key: &MusicalKey,
) -> Result<RowCallouts, String> {
    let mut lanes = RowCallouts::default();
    let mut has_ending = false;
    let add = |callout: &Option<Callout>, above: &mut f32, below: &mut f32| {
        if let Some(callout) = callout {
            let height = callout_size(callout).1 + 6.0;
            let lane = if callout.placement == CalloutPlacement::Above {
                above
            } else {
                below
            };
            *lane = (*lane).max(height);
        }
    };
    if let Some(callout) = &section.callout
        && ((callout.placement == CalloutPlacement::Above && start == 0)
            || (callout.placement == CalloutPlacement::Below
                && start + count == section.measures.len()))
    {
        add(
            &section.callout,
            &mut lanes.section_above,
            &mut lanes.section_below,
        );
    }
    for measure in &section.measures[start..start + count] {
        if !measure.ending_start.is_empty() {
            has_ending = true;
        }
        let mut marking_top = 0.0_f32;
        add(
            &measure.callout,
            &mut lanes.measure_above,
            &mut lanes.measure_below,
        );
        for chord in &measure.chords {
            match chord.marking {
                ChordMarking::Choke | ChordMarking::Push => marking_top = marking_top.min(-42.0),
                ChordMarking::Hold => {
                    let outline = chord_outline(font, music, &chord.chord, options, key)?;
                    let (_, _, half_height, center_y) = outline.diamond();
                    marking_top = marking_top.min(center_y - half_height);
                    lanes.bottom_extra = lanes
                        .bottom_extra
                        .max((center_y + half_height - 2.0).max(0.0));
                }
                ChordMarking::None => {}
            }
            add(
                &chord.callout,
                &mut lanes.chord_above,
                &mut lanes.chord_below,
            );
        }
        lanes.top = lanes.top.max(-marking_top);
        let (_, rhythm_top) = rhythm_lane(measure, time_signature, music, marking_top)?;
        lanes.top = lanes.top.max(-rhythm_top);
        if measure
            .chords
            .iter()
            .any(|chord| rhythm_count(chord.duration, time_signature).1 != 1)
        {
            lanes.top_extra = lanes.top_extra.max((-54.0 - rhythm_top).max(0.0));
        }
        if measure
            .chords
            .iter()
            .any(|chord| is_triplet(chord.duration))
        {
            let triplet_top = rhythm_top - 28.0;
            lanes.top = lanes.top.max(-triplet_top);
            lanes.top_extra = lanes.top_extra.max((-54.0 - triplet_top).max(0.0));
        }
    }
    lanes.top = (lanes.top - lanes.top_extra).max(0.0);
    if has_ending {
        lanes.top = lanes.top.max(76.0);
    }
    if lanes.section_above + lanes.measure_above + lanes.chord_above > 0.0 {
        lanes.top = lanes.top.max(86.0);
    }
    Ok(lanes)
}

struct ChordOutline {
    paths: String,
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
}

impl ChordOutline {
    fn diamond(&self) -> (f32, f32, f32, f32) {
        (
            (self.left + self.right) / 2.0,
            self.right - self.left + 8.0,
            self.bottom - self.top + 8.0,
            (self.top + self.bottom) / 2.0,
        )
    }
}

fn chord_outline(
    font: &ttf_parser::Face<'_>,
    music: &ttf_parser::Face<'_>,
    chord: &ChordSymbol,
    options: &ChartOptions,
    key: &MusicalKey,
) -> Result<ChordOutline, String> {
    let mut pen = 0.0;
    let mut left = f32::INFINITY;
    let mut right = f32::NEG_INFINITY;
    let mut top = f32::INFINITY;
    let mut bottom = f32::NEG_INFINITY;
    let mut paths = String::new();
    let root_top = font
        .glyph_index('1')
        .and_then(|id| font.glyph_bounding_box(id))
        .ok_or("Score font lacks degree glyph")?
        .y_max as f32
        * 22.0
        / f32::from(font.units_per_em());
    let parts = chord_parts(chord, options, key);
    let minor_quality_height = if let Some(index) = parts.iter().position(|(value, _)| value == "-")
    {
        let digits = parts
            .get(index + 1)
            .filter(|(_, kind)| *kind == ChordPartKind::Quality)
            .map_or("7", |(value, _)| value.as_str());
        let mut height = 0.0_f32;
        for ch in digits.chars() {
            let bounds = font
                .glyph_index(ch)
                .and_then(|id| font.glyph_bounding_box(id))
                .ok_or("Score font lacks quality glyph")?;
            height = height.max(
                f32::from(bounds.y_max - bounds.y_min) * 11.0 / f32::from(font.units_per_em()),
            );
        }
        height
    } else {
        0.0
    };
    for (value, kind) in parts {
        for ch in value.chars() {
            let face = if matches!(
                kind,
                ChordPartKind::Accidental | ChordPartKind::MusicQuality
            ) {
                music
            } else {
                font
            };
            let id = face
                .glyph_index(ch)
                .ok_or_else(|| format!("Chord font lacks {ch:?}"))?;
            if let Some(bounds) = face.glyph_bounding_box(id) {
                let scale = match kind {
                    ChordPartKind::Accidental => 21.0 / f32::from(bounds.y_max - bounds.y_min),
                    ChordPartKind::MusicQuality => {
                        MUSIC_QUALITY_HEIGHT / f32::from(bounds.y_max - bounds.y_min)
                    }
                    ChordPartKind::Quality => 11.0 / f32::from(face.units_per_em()),
                    ChordPartKind::LargeQuality => {
                        LARGE_QUALITY_SIZE / f32::from(face.units_per_em())
                    }
                    ChordPartKind::Normal => 22.0 / f32::from(face.units_per_em()),
                };
                let offset_y = if kind != ChordPartKind::Normal {
                    -root_top + f32::from(bounds.y_max) * scale
                } else {
                    0.0
                };
                if kind == ChordPartKind::LargeQuality && ch == '-' {
                    let sign_left = pen + f32::from(bounds.x_min) * scale;
                    let sign_width = f32::from(bounds.x_max - bounds.x_min) * scale;
                    let sign_top = -root_top + (minor_quality_height - MINOR_SIGN_THICKNESS) / 2.0;
                    left = left.min(sign_left);
                    right = right.max(sign_left + sign_width);
                    top = top.min(sign_top);
                    bottom = bottom.max(sign_top + MINOR_SIGN_THICKNESS);
                    write!(paths, "<path class=\"quality\" data-minor-sign=\"true\" d=\"M{sign_left} {sign_top}h{sign_width}v{MINOR_SIGN_THICKNESS}h-{sign_width}Z\"/>").unwrap();
                    pen += f32::from(
                        face.glyph_hor_advance(id)
                            .ok_or("Chord glyph has no advance")?,
                    ) * scale;
                    continue;
                }
                left = left.min(pen + f32::from(bounds.x_min) * scale);
                right = right.max(pen + f32::from(bounds.x_max) * scale);
                top = top.min(offset_y - f32::from(bounds.y_max) * scale);
                bottom = bottom.max(offset_y - f32::from(bounds.y_min) * scale);
                let mut path = SvgPath(String::new());
                face.outline_glyph(id, &mut path)
                    .ok_or_else(|| format!("Could not outline chord character {ch:?}"))?;
                write!(
                paths,
                "<path class=\"{}\" d=\"{}\" transform=\"translate({pen} {offset_y}) scale({scale} -{scale})\"/>",
                if matches!(kind, ChordPartKind::Quality | ChordPartKind::LargeQuality | ChordPartKind::MusicQuality) { "quality" } else if kind == ChordPartKind::Accidental { "accidental" } else { "degree" }, path.0
            )
            .unwrap();
                pen += f32::from(
                    face.glyph_hor_advance(id)
                        .ok_or("Chord glyph has no advance")?,
                ) * scale;
            } else {
                return Err(format!("Chord glyph has no bounds: {ch:?}"));
            }
        }
    }
    if !left.is_finite() {
        return Err("Chord has no visible glyphs".to_owned());
    }
    Ok(ChordOutline {
        paths,
        left,
        right,
        top,
        bottom,
    })
}

fn rhythm_count(duration: BeatDuration, time_signature: TimeSignature) -> (u128, u128) {
    let numerator = u128::from(duration.numerator) * u128::from(time_signature.denominator);
    let denominator = u128::from(duration.denominator) * 4;
    let (mut a, mut b) = (numerator, denominator);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    (numerator / a, denominator / a)
}

fn needs_rhythm(measure: &Measure, time_signature: TimeSignature) -> bool {
    if measure.chords.is_empty() {
        return false;
    }
    measure.duration_status(time_signature) != Some(std::cmp::Ordering::Equal)
        || measure
            .chords
            .iter()
            .skip(1)
            .any(|event| !same_duration(event.duration, measure.chords[0].duration))
}

fn is_triplet(duration: BeatDuration) -> bool {
    matches!(
        matching_preset(duration),
        Some((_, DurationModifier::Triplet))
    )
}

fn rhythm_note(
    duration: BeatDuration,
    time_signature: TimeSignature,
    music: &ttf_parser::Face<'_>,
) -> Result<Option<RhythmNote>, String> {
    let Some((preset, modifier)) = matching_preset(duration) else {
        return Ok(None);
    };
    if modifier == DurationModifier::Triplet || rhythm_count(duration, time_signature).1 != 1 {
        Ok(Some(RhythmNote::new(
            music,
            preset,
            modifier == DurationModifier::Dotted,
        )?))
    } else {
        Ok(None)
    }
}

fn rhythm_lane(
    measure: &Measure,
    time_signature: TimeSignature,
    music: &ttf_parser::Face<'_>,
    marking_top: f32,
) -> Result<(f32, f32), String> {
    let bottom = (-35.0_f32).min(marking_top - 5.0);
    let mut height = if needs_rhythm(measure, time_signature) {
        11.0_f32
    } else {
        0.0
    };
    for event in &measure.chords {
        if let Some(note) = rhythm_note(event.duration, time_signature, music)? {
            height = height.max(note.height());
        }
    }
    let top = if height > 0.0 {
        bottom - height
    } else {
        marking_top.min(-23.0)
    };
    Ok((bottom, top))
}

fn rhythm_label(duration: BeatDuration, time_signature: TimeSignature) -> Option<String> {
    let (numerator, denominator) = rhythm_count(duration, time_signature);
    debug_assert_eq!(denominator, 1);
    if numerator <= 6 {
        None
    } else {
        Some(format!("{numerator} beats"))
    }
}

fn chord_footprint(
    event: &ChordEvent,
    outline: &ChordOutline,
    time_signature: TimeSignature,
    show_rhythm: bool,
    music: &ttf_parser::Face<'_>,
) -> Result<f32, String> {
    let chord = if event.marking == ChordMarking::Hold {
        2.0 * outline.diamond().1 + 1.5
    } else {
        outline.right - outline.left
    };
    let marking_width = if let Some(character) = marking_glyph(event.marking) {
        let id = music
            .glyph_index(character)
            .ok_or("Chord marking is missing from Leland")?;
        let bounds = music
            .glyph_bounding_box(id)
            .ok_or("Chord marking has no bounds")?;
        14.0 * f32::from(bounds.x_max - bounds.x_min) / f32::from(bounds.y_max - bounds.y_min)
    } else {
        0.0
    };
    let rhythm = if let Some(note) = rhythm_note(event.duration, time_signature, music)? {
        note.width()
    } else if show_rhythm {
        if let Some(label) = rhythm_label(event.duration, time_signature) {
            label.chars().count() as f32 * 8.0
        } else {
            let (count, _) = rhythm_count(event.duration, time_signature);
            (count.saturating_sub(1) as f32) * 4.0 + 1.5
        }
    } else {
        0.0
    };
    let triplet_number = if is_triplet(event.duration) { 7.8 } else { 0.0 };
    let callout_width = event.callout.as_ref().map_or(0.0, |callout| {
        callout_size(callout).0 + if callout.boxed { 1.0 } else { 0.0 }
    });
    Ok(chord
        .max(marking_width)
        .max(rhythm)
        .max(triplet_number)
        .max(callout_width))
}

fn measure_width(
    measure: &Measure,
    time_signature: TimeSignature,
    options: &ChartOptions,
    key: &MusicalKey,
    font: &ttf_parser::Face<'_>,
    music: &ttf_parser::Face<'_>,
) -> Result<f32, String> {
    let show_rhythm = needs_rhythm(measure, time_signature);
    let mut chords_width = 0.0_f32;
    for event in &measure.chords {
        let outline = chord_outline(font, music, &event.chord, options, key)?;
        chords_width += chord_footprint(event, &outline, time_signature, show_rhythm, music)?;
    }
    let width = (chords_width
        + f32::from(options.chord_gutter) * measure.chords.len().saturating_sub(1) as f32
        + 12.0
        + if measure.open_repeat { 16.0 } else { 0.0 }
        + if measure.close_repeat { 16.0 } else { 0.0 }
        + if measure.coda { 20.0 } else { 0.0 })
    .max(if measure.chords.is_empty() {
        22.0
    } else {
        12.0
    });
    let ending_label_width = measure
        .ending_start
        .iter()
        .map(|number| number.to_string().len() + 2)
        .sum::<usize>() as f32
        * 8.0
        + 10.0;
    let callout_width = measure
        .callout
        .as_ref()
        .map_or(0.0, |callout| callout_size(callout).0);
    Ok(width.max(ending_label_width).max(callout_width))
}

fn measure_padding(measure: &Measure) -> (f32, f32) {
    (
        if measure.open_repeat { 16.0 } else { 0.0 } + if measure.coda { 20.0 } else { 0.0 },
        if measure.close_repeat {
            16.0 + if measure.repeat_count > 1 {
                measure.repeat_count.to_string().len() as f32 * 8.0 + 14.0
            } else {
                0.0
            }
        } else {
            0.0
        },
    )
}

fn row_ranges(section: &Section, columns: usize) -> Vec<(usize, usize)> {
    let mut rows = Vec::new();
    let mut start = 0;
    while start < section.measures.len() {
        let mut end = start + 1;
        while end < section.measures.len()
            && end - start < columns
            && !section.measures[end].line_break_before
        {
            end += 1;
        }
        rows.push((start, end - start));
        start = end;
    }
    rows
}

fn section_columns(
    section: &Section,
    time_signature: TimeSignature,
    options: &ChartOptions,
    key: &MusicalKey,
    font: &ttf_parser::Face<'_>,
    music: &ttf_parser::Face<'_>,
    available_width: f32,
) -> Result<Vec<Column>, String> {
    for count in [8, 4] {
        let mut columns = vec![
            Column {
                content_width: 0.0,
                left_pad: 0.0,
                right_pad: 0.0
            };
            count
        ];
        let rows = row_ranges(section, count);
        for (start, length) in &rows {
            for (offset, measure) in section.measures[*start..*start + *length]
                .iter()
                .enumerate()
            {
                let column = &mut columns[offset];
                let (left, right) = measure_padding(measure);
                column.content_width = column.content_width.max(
                    measure_width(measure, time_signature, options, key, font, music)?
                        - left
                        - if measure.close_repeat { 16.0 } else { 0.0 },
                );
                column.left_pad = column.left_pad.max(left);
                column.right_pad = column.right_pad.max(right);
            }
        }
        let max_count = rows.iter().map(|(_, length)| *length).max().unwrap_or(0);
        let gap = if count == 8 && max_count > 4 {
            f32::from(options.group_gutter)
        } else {
            0.0
        };
        if columns
            .iter()
            .take(max_count)
            .map(|column| column.width())
            .sum::<f32>()
            + gap
            + f32::from(options.measure_gutter) * max_count.saturating_sub(1) as f32
            <= available_width
        {
            return Ok(columns);
        }
    }
    Err(format!(
        "Section {:?} has too many or too-wide chords to fit aligned measures on one line.",
        section.name
    ))
}

fn draw_measure(
    svg: &mut String,
    measure: &Measure,
    settings: &RenderSettings<'_>,
    position: MeasurePosition,
    ending_open: &mut bool,
    lanes: &RowCallouts,
) -> Result<(), String> {
    let MeasurePosition {
        index,
        x,
        baseline,
        column,
    } = position;
    let width = column.width();
    let RenderSettings {
        time_signature,
        options,
        key,
        font,
        music,
    } = *settings;
    writeln!(svg, "<g class=\"measure\" data-measure=\"{index}\">").unwrap();
    if measure.chords.is_empty() {
        text(
            svg,
            x + width / 2.0,
            baseline,
            24,
            width - 8.0,
            "—",
            "text-anchor=\"middle\"",
        );
    } else {
        let show_rhythm = needs_rhythm(measure, time_signature);
        let outlines = measure
            .chords
            .iter()
            .map(|event| chord_outline(font, music, &event.chord, options, key))
            .collect::<Result<Vec<_>, _>>()?;
        let marking_top =
            measure
                .chords
                .iter()
                .zip(&outlines)
                .fold(0.0_f32, |top, (event, outline)| match event.marking {
                    ChordMarking::Choke | ChordMarking::Push => top.min(-42.0),
                    ChordMarking::Hold => {
                        let (_, _, half_height, center_y) = outline.diamond();
                        top.min(center_y - half_height)
                    }
                    ChordMarking::None => top,
                });
        let (rhythm_bottom, rhythm_top) = rhythm_lane(measure, time_signature, music, marking_top)?;
        let groups = triplet_groups(&measure.chords);
        let content_x = x + column.left_pad;
        let content_width = column.content_width;
        let gutter = f32::from(options.chord_gutter);
        let widths = measure
            .chords
            .iter()
            .zip(&outlines)
            .map(|(event, outline)| {
                chord_footprint(event, outline, time_signature, show_rhythm, music)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let used_width =
            widths.iter().sum::<f32>() + gutter * measure.chords.len().saturating_sub(1) as f32;
        let mut next_x = content_x + (content_width - used_width) / 2.0;
        let centers: Vec<f32> = if widths.len() == 1 {
            vec![content_x + content_width / 2.0]
        } else {
            widths
                .iter()
                .map(|width| {
                    let center = next_x + width / 2.0;
                    next_x += width + gutter;
                    center
                })
                .collect()
        };
        let mut first_left = 0.0;
        let mut last_right = 0.0;
        for (index, (event, outline)) in measure.chords.iter().zip(&outlines).enumerate() {
            let cx = centers[index];
            if let Some(callout) = &event.callout {
                let top = if callout.placement == CalloutPlacement::Above {
                    baseline - 86.0 - lanes.top_extra - lanes.chord_above
                } else {
                    baseline + 30.0 + lanes.bottom_extra
                };
                draw_callout(svg, callout, cx, top, "chord")?;
            }
            if let Some(note) = rhythm_note(event.duration, time_signature, music)? {
                note.draw(svg, music, cx, baseline + rhythm_bottom)?;
            } else if show_rhythm {
                if let Some(label) = rhythm_label(event.duration, time_signature) {
                    text(
                        svg,
                        cx,
                        baseline + rhythm_bottom + 1.0,
                        12,
                        widths[index],
                        &label,
                        "class=\"rhythm-count\" text-anchor=\"middle\"",
                    );
                } else {
                    let (count, _) = rhythm_count(event.duration, time_signature);
                    for beat in 0..count {
                        let mark_x = cx + (beat as f32 - (count - 1) as f32 / 2.0) * 4.0;
                        writeln!(
                            svg,
                            "<line class=\"rhythm-tick\" x1=\"{mark_x}\" y1=\"{}\" x2=\"{mark_x}\" y2=\"{}\" stroke=\"#222\" stroke-width=\"1.5\"/>",
                            baseline + rhythm_bottom - 11.0, baseline + rhythm_bottom
                        )
                        .unwrap();
                    }
                }
            }
            if is_triplet(event.duration) && !groups.iter().any(|group| group.contains(&index)) {
                text(
                    svg,
                    cx,
                    baseline + rhythm_top - 16.0,
                    12,
                    widths[index],
                    "3",
                    "class=\"triplet-number\" text-anchor=\"middle\"",
                );
            }
            let value = event.chord.to_display_text(options, key);
            let origin = cx - (outline.left + outline.right) / 2.0;
            if index == 0 {
                first_left = origin + outline.left;
            }
            last_right = origin + outline.right;
            if event.marking == ChordMarking::Hold {
                let (_, half_width, half_height, center_y) = outline.diamond();
                let cy = baseline + center_y;
                writeln!(svg, "<path class=\"chord-hold\" d=\"M{cx} {} L{} {cy} L{cx} {} L{} {cy} Z\" fill=\"none\" stroke=\"#222\" stroke-width=\"1.5\"/>",
                    cy - half_height, cx + half_width, cy + half_height, cx - half_width).unwrap();
            }
            draw_marking(svg, music, event.marking, cx, baseline - 35.0)?;
            writeln!(svg, "<g class=\"chord\" aria-label=\"{}\" transform=\"translate({origin} {baseline})\">{}</g>", escape(&value), outline.paths).unwrap();
        }
        for group in groups {
            let first = centers[group.start];
            let last = centers[group.end - 1];
            let arc_y = baseline + rhythm_top - 6.0;
            writeln!(
                svg,
                "<path class=\"triplet-slur\" d=\"M{first} {arc_y} Q{} {} {last} {arc_y}\" fill=\"none\" stroke=\"#222\" stroke-width=\"1.2\"/>",
                (first + last) / 2.0,
                arc_y - 12.0,
            ).unwrap();
            text(
                svg,
                (first + last) / 2.0,
                baseline + rhythm_top - 16.0,
                12,
                last - first,
                "3",
                "class=\"triplet-number\" text-anchor=\"middle\"",
            );
        }
        if measure.chords.len() > 1 {
            writeln!(
                svg,
                "<line class=\"measure-underline\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#222\" stroke-width=\"1.5\"/>",
                first_left,
                baseline + 7.0 + lanes.bottom_extra,
                last_right,
                baseline + 7.0 + lanes.bottom_extra
            )
            .unwrap();
        }
    }
    if measure.open_repeat {
        writeln!(svg, "<g class=\"open-repeat\" stroke=\"#222\" fill=\"#222\"><path d=\"M{} {}v28 M{} {}v28\" fill=\"none\" stroke-width=\"2\"/><circle cx=\"{}\" cy=\"{}\" r=\"1.7\"/><circle cx=\"{}\" cy=\"{}\" r=\"1.7\"/></g>", x+2.0, baseline-23.0, x+6.0, baseline-23.0, x+11.0, baseline-14.0, x+11.0, baseline-5.0).unwrap();
    }
    if measure.close_repeat {
        let repeat_x = x + column.left_pad + column.content_width;
        writeln!(svg, "<g class=\"close-repeat\" stroke=\"#222\" fill=\"#222\"><path d=\"M{} {}v28 M{} {}v28\" fill=\"none\" stroke-width=\"2\"/><circle cx=\"{}\" cy=\"{}\" r=\"1.7\"/><circle cx=\"{}\" cy=\"{}\" r=\"1.7\"/></g>", repeat_x+14.0, baseline-23.0, repeat_x+10.0, baseline-23.0, repeat_x+5.0, baseline-14.0, repeat_x+5.0, baseline-5.0).unwrap();
        if measure.repeat_count > 1 {
            text(
                svg,
                repeat_x + 19.0,
                baseline,
                12,
                column.right_pad - 19.0,
                &format!("×{}", measure.repeat_count),
                "class=\"repeat-count\"",
            );
        }
    }
    if measure.coda {
        let cx = x + if measure.open_repeat { 26.0 } else { 10.0 };
        let cy = baseline - 10.0;
        writeln!(svg, "<g class=\"coda\" stroke=\"#222\" fill=\"none\" stroke-width=\"1.5\"><circle cx=\"{cx}\" cy=\"{cy}\" r=\"5\"/><path d=\"M{} {cy}h16 M{cx} {}v16\"/></g>", cx-8.0, cy-8.0).unwrap();
    }
    if !measure.ending_start.is_empty() {
        *ending_open = true;
        writeln!(svg, "<line class=\"ending-start\" x1=\"{x}\" y1=\"{}\" x2=\"{x}\" y2=\"{}\" stroke=\"#222\"/>", baseline-76.0-lanes.top_extra, baseline-59.0-lanes.top_extra).unwrap();
        let numbers = measure
            .ending_start
            .iter()
            .map(u16::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        text(
            svg,
            x + 5.0,
            baseline - 61.0 - lanes.top_extra,
            12,
            width - 10.0,
            &format!("{numbers}."),
            "class=\"ending-number\"",
        );
    }
    if *ending_open {
        writeln!(svg, "<line class=\"ending-bracket\" x1=\"{x}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#222\"/>", baseline-76.0-lanes.top_extra, x+width, baseline-76.0-lanes.top_extra).unwrap();
        if measure.ending_end {
            writeln!(svg, "<line class=\"ending-end\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#222\"/>", x+width, baseline-76.0-lanes.top_extra, x+width, baseline-59.0-lanes.top_extra).unwrap();
            *ending_open = false;
        }
    }
    if measure.duration_status(time_signature) != Some(std::cmp::Ordering::Equal) {
        text(
            svg,
            x + width / 2.0,
            baseline + 23.0 + lanes.bottom_extra,
            10,
            width - 8.0,
            "incomplete",
            "class=\"measure-warning\" text-anchor=\"middle\" fill=\"#a33\"",
        );
    }
    if let Some(callout) = &measure.callout {
        let top = if callout.placement == CalloutPlacement::Above {
            baseline - 86.0 - lanes.top_extra - lanes.chord_above - lanes.measure_above
        } else {
            baseline + 30.0 + lanes.bottom_extra + lanes.chord_below
        };
        draw_callout(svg, callout, x + width / 2.0, top, "measure")?;
    }
    svg.push_str("</g>\n");
    Ok(())
}

fn render_layout(chart: &ChartDocument, scale: f32) -> Result<Vec<String>, String> {
    let mut body = String::new();
    let mut pages = Vec::new();
    let (page_width, page_height) = chart.options.page_size.inches();
    let page_height_units = PAGE_WIDTH * page_height / page_width;
    let bottom = LEFT + (page_height_units - 2.0 * LEFT) / scale;
    let content_width = CONTENT_WIDTH / scale;
    let fonts = eframe::egui::FontDefinitions::default();
    let font_data = fonts
        .font_data
        .get("Ubuntu-Light")
        .ok_or("Built-in score font is unavailable")?;
    let font = ttf_parser::Face::parse(&font_data.font, 0)
        .map_err(|error| format!("Could not read score font: {error:?}"))?;
    let music = ttf_parser::Face::parse(include_bytes!(env!("LELAND_FONT_PATH")), 0)
        .map_err(|error| format!("Could not read Leland font: {error:?}"))?;
    {
        let key = &chart.metadata.preferred_key;
        let accidental = accidental_glyph(key.tonic.accidental);
        writeln!(body, "<circle class=\"key-circle\" cx=\"72\" cy=\"66\" r=\"21\" fill=\"none\" stroke=\"#222\" stroke-width=\"1.5\"/>").unwrap();
        text(
            &mut body,
            if accidental.is_some() { 67.0 } else { 72.0 },
            72.0,
            19,
            38.0,
            &format!("{:?}", key.tonic.letter),
            "text-anchor=\"middle\"",
        );
        if let Some(ch) = accidental {
            let id = music
                .glyph_index(ch)
                .ok_or("Leland key accidental is missing")?;
            let bounds = music
                .glyph_bounding_box(id)
                .ok_or("Leland key accidental has no bounds")?;
            let scale = 18.0 / f32::from(bounds.y_max - bounds.y_min);
            let mut path = SvgPath(String::new());
            music
                .outline_glyph(id, &mut path)
                .ok_or("Could not outline key accidental")?;
            let x = 81.0 - (f32::from(bounds.x_min + bounds.x_max) * scale / 2.0);
            let y = 66.0 + (f32::from(bounds.y_min + bounds.y_max) * scale / 2.0);
            writeln!(body, "<path class=\"key-accidental\" d=\"{}\" transform=\"translate({x} {y}) scale({scale} -{scale})\"/>", path.0).unwrap();
        }
    }
    if let Some(tempo) = &chart.metadata.tempo {
        tempo_glyph(
            &mut body,
            tempo.beat_unit,
            LEFT + content_width - 115.0,
            66.0,
        )?;
        text(
            &mut body,
            LEFT + content_width - 97.0,
            73.0,
            20,
            97.0,
            &format!("= {}", tempo.beats_per_minute),
            "class=\"tempo\"",
        );
    }
    text(
        &mut body,
        110.0,
        75.0,
        30,
        (content_width - 200.0).max(10.0),
        &chart.metadata.title,
        "font-weight=\"bold\"",
    );
    let mut details = Vec::new();
    if let Some(composer) = &chart.metadata.composer {
        details.push(format!("Composer: {composer}"));
    }
    let time_signature = chart.metadata.time_signature;
    details.push(format!(
        "Time: {}/{}",
        time_signature.numerator, time_signature.denominator
    ));
    text(
        &mut body,
        LEFT,
        108.0,
        15,
        content_width,
        &details.join("   ·   "),
        "fill=\"#555\"",
    );

    let mut y = 154.0;
    for (section_index, section) in chart.sections.iter().enumerate() {
        let label = match section.occurrence {
            Some(number) => format!("{} {number}", section.name),
            None => section.name.clone(),
        };
        let left_heading = chart.options.heading_placement == HeadingPlacement::Left;
        let heading_width = if left_heading {
            (label.chars().count() as f32 * 13.0).clamp(50.0, 240.0)
        } else {
            content_width
        };
        let score_left = LEFT
            + if left_heading {
                heading_width + f32::from(chart.options.heading_column_gap)
            } else {
                0.0
            };
        let score_width = content_width - (score_left - LEFT);
        if section
            .callout
            .as_ref()
            .is_some_and(|callout| callout_size(callout).0 > score_width)
        {
            return Err(format!(
                "Section {:?} callout is too wide to fit on the page at this scale.",
                section.name
            ));
        }
        let columns = section_columns(
            section,
            time_signature,
            &chart.options,
            &chart.metadata.preferred_key,
            &font,
            &music,
            score_width,
        )?;
        let mut rows = row_ranges(section, columns.len());
        if rows.is_empty() && section.callout.is_some() {
            rows.push((0, 0));
        }
        let first = rows
            .first()
            .map(|(start, count)| {
                row_callouts(
                    section,
                    *start,
                    *count,
                    time_signature,
                    &font,
                    &music,
                    &chart.options,
                    &chart.metadata.preferred_key,
                )
            })
            .transpose()?;
        let heading_space = if left_heading && first.is_some() {
            0.0
        } else {
            28.0
        };
        let first_height = heading_space
            + first
                .as_ref()
                .map_or(6.0, |lanes| lanes.top() + lanes.above() + lanes.bottom());
        let section_gap = if section_index == 0 {
            0.0
        } else {
            24.0 + f32::from(chart.options.section_margin)
        };
        let required = y
            + section_gap
            + f32::from(chart.options.heading_margin_before)
            + f32::from(chart.options.heading_margin_after)
            + first_height;
        let mut page_break = false;
        if required > bottom {
            pages.push(std::mem::take(&mut body));
            y = 154.0;
            page_break = true;
        }
        if y + f32::from(chart.options.heading_margin_before)
            + f32::from(chart.options.heading_margin_after)
            + first_height
            > bottom
        {
            return Err(format!(
                "Section {:?} cannot fit on a page at this scale.",
                section.name
            ));
        }
        if section_index > 0 && !page_break {
            if chart.options.section_dividers {
                let divider_y = y + section_gap / 2.0;
                writeln!(body, "<line class=\"section-divider\" x1=\"{LEFT}\" y1=\"{divider_y}\" x2=\"{}\" y2=\"{divider_y}\" stroke=\"#888\"/>", LEFT+content_width).unwrap();
            }
            y += section_gap;
        }
        y += f32::from(chart.options.heading_margin_before);
        let heading_y = if left_heading {
            y + heading_space
                + f32::from(chart.options.heading_margin_after)
                + first
                    .as_ref()
                    .map_or(0.0, |lanes| lanes.top() + lanes.above())
        } else {
            y + 16.0
        };
        text(
            &mut body,
            LEFT,
            heading_y,
            20,
            heading_width,
            &label,
            "class=\"section-heading\" font-weight=\"bold\" stroke=\"#222\" stroke-width=\"0.5\" paint-order=\"stroke fill\"",
        );
        y += heading_space
            + f32::from(chart.options.heading_margin_after)
            + first.as_ref().map_or(0.0, RowCallouts::top);
        let settings = RenderSettings {
            time_signature,
            options: &chart.options,
            key: &chart.metadata.preferred_key,
            font: &font,
            music: &music,
        };
        let mut ending_open = false;
        for (start, count) in rows {
            let lanes = row_callouts(
                section,
                start,
                count,
                time_signature,
                &font,
                &music,
                &chart.options,
                &chart.metadata.preferred_key,
            )?;
            if start > 0 {
                y += f32::from(chart.options.row_gap)
                    + lanes.top().max(if ending_open { 76.0 } else { 0.0 });
            }
            y += lanes.above();
            if y + lanes.bottom() > bottom {
                if start == 0 {
                    return Err(format!(
                        "Section {:?} cannot fit on a page at this scale.",
                        section.name
                    ));
                }
                pages.push(std::mem::take(&mut body));
                y = LEFT + lanes.top().max(if ending_open { 76.0 } else { 0.0 }) + lanes.above();
                if y + lanes.bottom() > bottom {
                    return Err("A measure row cannot fit on a page at this scale.".to_owned());
                }
            }
            let remaining = &section.measures[start..];
            let mut x = score_left;
            if let Some(callout) = &section.callout
                && ((callout.placement == CalloutPlacement::Above && start == 0)
                    || (callout.placement == CalloutPlacement::Below
                        && start + count == section.measures.len()))
            {
                let top = if callout.placement == CalloutPlacement::Above {
                    y - 86.0 - lanes.above()
                } else {
                    y + 30.0 + lanes.bottom_extra + lanes.chord_below + lanes.measure_below
                };
                draw_callout(
                    &mut body,
                    callout,
                    score_left + callout_size(callout).0 / 2.0,
                    top,
                    "section",
                )?;
            }
            for (offset, column) in columns.iter().take(count).enumerate() {
                if columns.len() == 8 && offset == 4 {
                    if ending_open && chart.options.group_gutter > 0 {
                        writeln!(body, "<line class=\"ending-bracket\" x1=\"{x}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#222\"/>", y-76.0-lanes.top_extra, x+f32::from(chart.options.group_gutter), y-76.0-lanes.top_extra).unwrap();
                    }
                    x += f32::from(chart.options.group_gutter);
                }
                draw_measure(
                    &mut body,
                    &remaining[offset],
                    &settings,
                    MeasurePosition {
                        index: start + offset + 1,
                        x,
                        baseline: y,
                        column: *column,
                    },
                    &mut ending_open,
                    &lanes,
                )?;
                x += column.width();
                if offset + 1 < count {
                    if chart.options.measure_barlines
                        && !remaining[offset].close_repeat
                        && !remaining[offset + 1].open_repeat
                    {
                        let group_gap = if columns.len() == 8 && offset == 3 {
                            f32::from(chart.options.group_gutter)
                        } else {
                            0.0
                        };
                        let bar_x = x + (f32::from(chart.options.measure_gutter) + group_gap) / 2.0;
                        writeln!(body, "<line class=\"measure-barline\" x1=\"{bar_x}\" y1=\"{}\" x2=\"{bar_x}\" y2=\"{}\" stroke=\"#222\" stroke-width=\"1.5\"/>", y - 23.0, y + 5.0).unwrap();
                    }
                    if ending_open && chart.options.measure_gutter > 0 {
                        writeln!(body, "<line class=\"ending-bracket\" x1=\"{x}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#222\"/>", y-76.0-lanes.top_extra, x+f32::from(chart.options.measure_gutter), y-76.0-lanes.top_extra).unwrap();
                    }
                    x += f32::from(chart.options.measure_gutter);
                }
            }
            y += lanes.bottom();
        }
        if first.is_none() {
            y += 6.0;
        }
    }
    pages.push(body);
    let chart_description = if chart.options.chord_display == crate::model::ChordDisplay::Degrees {
        "Nashville number chart"
    } else {
        "Chord-name chart"
    };
    Ok(pages.into_iter().map(|body| format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{page_width}in\" height=\"{page_height}in\" viewBox=\"0 0 {PAGE_WIDTH} {page_height_units}\">\n\
         <title>{}</title>\n\
         <desc>{chart_description}. Underlines group chords in a measure; rhythm notes mark triplets and fractional beats, and counts use the time-signature beat.</desc>\n\
         <rect width=\"100%\" height=\"100%\" fill=\"white\"/>\n\
         <g fill=\"#222\" font-family=\"Arial, sans-serif\" transform=\"translate({LEFT} {LEFT}) scale({scale}) translate(-{LEFT} -{LEFT})\">\n{body}</g>\n</svg>\n",
        escape(&chart.metadata.title)
    )).collect())
}

pub(crate) fn render_pages(chart: &ChartDocument) -> Result<Vec<String>, String> {
    let time_signature = chart.metadata.time_signature;
    if time_signature.measure_capacity().is_none() {
        return Err(
            "Invalid time signature; choose a valid time signature before rendering.".into(),
        );
    }
    for (section_index, section) in chart.sections.iter().enumerate() {
        for (measure_index, measure) in section.measures.iter().enumerate() {
            for (chord_index, chord) in measure.chords.iter().enumerate() {
                let duration = chord.duration;
                if duration.numerator == 0 || duration.denominator == 0 {
                    return Err(format!(
                        "Section {}, measure {}, chord {} has an invalid duration.",
                        section_index + 1,
                        measure_index + 1,
                        chord_index + 1
                    ));
                }
                if rhythm_count(duration, time_signature).1 != 1
                    && matching_preset(duration).is_none()
                {
                    return Err(format!(
                        "Section {}, measure {}, chord {} has unsupported fractional duration {}/{} quarter-note beats. Choose a standard note, dotted note, or triplet before previewing or exporting.",
                        section_index + 1,
                        measure_index + 1,
                        chord_index + 1,
                        duration.numerator,
                        duration.denominator
                    ));
                }
            }
        }
    }
    let mut pages = if chart.options.fit_to_page {
        let mut low = 0.1;
        let mut high = 1.0;
        let mut result = render_layout(chart, low)?;
        if result.len() != 1 {
            return Err("Chart does not fit on one page even at 10% scale.".to_owned());
        }
        for _ in 0..14 {
            let mid = (low + high) / 2.0;
            match render_layout(chart, mid) {
                Ok(pages) if pages.len() == 1 => {
                    low = mid;
                    result = pages;
                }
                _ => high = mid,
            }
        }
        result
    } else {
        let pages = render_layout(chart, f32::from(chart.options.scale_percent) / 100.0)?;
        if pages.len() > 1 && !chart.options.allow_multiple_pages {
            return Err(format!(
                "Chart needs {} pages. Enable additional pages or use a smaller scale / fit to page.",
                pages.len()
            ));
        }
        pages
    };
    let (page_width, page_height) = chart.options.page_size.inches();
    let height = PAGE_WIDTH * page_height / page_width;
    let page_count = pages.len();
    for (index, item) in chart.page_svgs.iter().enumerate() {
        let page_index = usize::from(item.page)
            .checked_sub(1)
            .filter(|&page| page < page_count)
            .ok_or_else(|| {
                format!(
                    "Page SVG {} refers to page {}, but the chart has {} page(s).",
                    index + 1,
                    item.page,
                    page_count
                )
            })?;
        let mut overlay = String::new();
        svg_image(
            &mut overlay,
            &item.source,
            PAGE_WIDTH * item.x_percent / 100.0,
            height * item.y_percent / 100.0,
            PAGE_WIDTH * item.width_percent / 100.0,
            height * item.height_percent / 100.0,
            "page-svg",
        )?;
        let end = pages[page_index]
            .rfind("</svg>")
            .ok_or("Rendered page has no closing SVG tag")?;
        pages[page_index].insert_str(end, &overlay);
    }
    Ok(pages)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        Accidental, ChordDisplay, ChordQuality, ChordSymbol, Degree, Letter, ScaleDegree,
        SymbolStyle, Tempo,
    };

    #[test]
    fn note_name_mode_renders_and_transposes_root_and_bass() {
        let mut chart = ChartDocument::default();
        chart.sections[0].measures.truncate(1);
        chart.sections[0].measures[0].chords[0].chord = ChordSymbol::Degree {
            root: ScaleDegree::new(Degree::Three, Accidental::Flat),
            quality: ChordQuality::Minor7,
            bass: Some(ScaleDegree::new(Degree::Five, Accidental::Natural)),
        };
        chart.sections[0].measures[0].chords[0].marking = ChordMarking::Hold;
        let original = chart.sections[0].measures[0].chords[0].chord.clone();
        assert!(render(&chart).unwrap().contains("aria-label=\"b3-7/5\""));
        chart.options.chord_display = ChordDisplay::NoteNames;
        chart.metadata.preferred_key.tonic.letter = Letter::B;
        chart.metadata.preferred_key.tonic.accidental = Accidental::Flat;
        let svg = render(&chart).unwrap();
        assert!(svg.contains("aria-label=\"Db-7/F\""));
        assert!(svg.contains("class=\"chord-hold\""));
        assert!(svg.contains("class=\"accidental\""));
        chart.metadata.preferred_key.tonic.letter = Letter::G;
        chart.metadata.preferred_key.tonic.accidental = Accidental::Natural;
        assert!(render(&chart).unwrap().contains("aria-label=\"Bb-7/D\""));
        assert_eq!(chart.sections[0].measures[0].chords[0].chord, original);
    }

    #[test]
    fn diminished_symbols_are_outlined_from_leland_in_the_score() {
        let music = ttf_parser::Face::parse(include_bytes!(env!("LELAND_FONT_PATH")), 0).unwrap();
        let mut chart = ChartDocument::default();
        chart.options.diminished = SymbolStyle::Symbols;
        for (index, (quality, glyph)) in [
            (ChordQuality::Diminished, crate::notation::DIMINISHED_GLYPH),
            (ChordQuality::Diminished7, crate::notation::DIMINISHED_GLYPH),
            (
                ChordQuality::HalfDiminished7,
                crate::notation::HALF_DIMINISHED_GLYPH,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if let ChordSymbol::Degree {
                quality: value,
                bass,
                ..
            } = &mut chart.sections[0].measures[index].chords[0].chord
            {
                *value = quality;
                *bass = Some(ScaleDegree::new(Degree::Five, Accidental::Flat));
            }
            let mut outline = SvgPath(String::new());
            let id = music.glyph_index(glyph).unwrap();
            music.outline_glyph(id, &mut outline).unwrap();
            let svg = render(&chart).unwrap();
            let path = svg
                .split("<path ")
                .find(|path| path.contains(&format!("d=\"{}\"", outline.0)))
                .expect("Leland diminished glyph");
            let scale: f32 = path
                .split("scale(")
                .nth(1)
                .unwrap()
                .split_whitespace()
                .next()
                .unwrap()
                .parse()
                .unwrap();
            let bounds = music.glyph_bounding_box(id).unwrap();
            let height = f32::from(bounds.y_max - bounds.y_min) * scale;
            assert!((7.5..=8.5).contains(&height), "{glyph:?}: {height}");
        }
    }

    fn render(chart: &ChartDocument) -> Result<String, String> {
        let pages = render_pages(chart)?;
        if pages.len() == 1 {
            Ok(pages.into_iter().next().unwrap())
        } else {
            Err("Expected one page".to_owned())
        }
    }

    #[test]
    fn svg_callouts_follow_targets_and_offsets() {
        use crate::model::CalloutSvg;
        let mut chart = ChartDocument::default();
        let callout = Callout {
            svg: Some(CalloutSvg {
                source: "<rect width=\"100\" height=\"100\" fill=\"red\"/>".into(),
                width: 40,
                height: 30,
            }),
            svg_enabled: true,
            ..Callout::default()
        };
        chart.sections[0].callout = Some(callout.clone());
        chart.sections[0].measures[0].callout = Some(callout.clone());
        chart.sections[0].measures[0].chords[0].callout = Some(callout);
        let before = render(&chart).unwrap();
        let positions = |svg: &str| -> Vec<(f32, f32)> {
            svg.lines()
                .filter(|line| line.contains("class=\"callout-svg\""))
                .map(|line| (attribute(line, "x"), attribute(line, "y")))
                .collect()
        };
        let first = positions(&before);
        assert_eq!(first.len(), 3);
        let shift = |callout: &mut Callout| {
            callout.x_offset = 13;
            callout.y_offset = -9;
        };
        shift(chart.sections[0].callout.as_mut().unwrap());
        shift(chart.sections[0].measures[0].callout.as_mut().unwrap());
        shift(
            chart.sections[0].measures[0].chords[0]
                .callout
                .as_mut()
                .unwrap(),
        );
        let after = render(&chart).unwrap();
        for (original, shifted) in first.iter().zip(positions(&after)) {
            assert!((shifted.0 - original.0 - 13.0).abs() < 0.01);
            assert!((shifted.1 - original.1 + 9.0).abs() < 0.01);
        }
        assert_eq!(after.matches("data-target=\"section\"").count(), 1);
        assert_eq!(after.matches("data-target=\"measure\"").count(), 1);
        assert_eq!(after.matches("data-target=\"chord\"").count(), 1);
        parse(&after).unwrap();
    }

    #[test]
    fn page_svgs_are_relative_to_page_and_export_as_vectors() {
        use crate::model::{PageSize, PageSvg};
        let mut chart = ChartDocument::default();
        chart.options.allow_multiple_pages = true;
        chart.sections[0].measures = vec![chart.sections[0].measures[0].clone(); 240];
        chart.page_svgs.push(PageSvg {
                source: "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\"><rect width=\"10\" height=\"10\" fill=\"red\"/></svg>".into(),
                page: 2,
                x_percent: 12.5,
                y_percent: 20.0,
                width_percent: 10.0,
                height_percent: 10.0,
            });
        let pages = render_pages(&chart).unwrap();
        assert!(pages.len() >= 2);
        assert!(!pages[0].contains("class=\"page-svg\""));
        let line = pages[1]
            .lines()
            .find(|line| line.contains("class=\"page-svg\""))
            .unwrap();
        assert_eq!(attribute(line, "x"), 125.0);
        let y = attribute(line, "y");
        let tree = parse(&pages[1]).unwrap();
        let mut pixmap = resvg::tiny_skia::Pixmap::new(1000, 1300).unwrap();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::from_scale(
                1000.0 / tree.size().width(),
                1000.0 / tree.size().width(),
            ),
            &mut pixmap.as_mut(),
        );
        assert!(
            pixmap
                .pixels()
                .iter()
                .any(|p| p.red() > 200 && p.green() < 30 && p.blue() < 30)
        );
        let pdf = crate::pdf::render_pages(&pages).unwrap();
        let pdf_text = String::from_utf8_lossy(&pdf);
        assert!(pdf.starts_with(b"%PDF-"));
        assert!(pdf_text.matches("/Subtype /Form").count() > pages.len());
        assert!(!pdf_text.contains("/Subtype /Image"));
        chart.options.page_size = PageSize::Legal;
        chart.options.scale_percent = 80;
        let pages = render_pages(&chart).unwrap();
        let line = pages[1]
            .lines()
            .find(|line| line.contains("class=\"page-svg\""))
            .unwrap();
        assert_eq!(attribute(line, "x"), 125.0);
        assert!(attribute(line, "y") > y);
        chart.page_svgs[0].page = u16::MAX;
        assert!(render_pages(&chart).unwrap_err().contains("refers to page"));
    }
    fn chord(
        degree: Degree,
        quality: ChordQuality,
        duration: BeatDuration,
    ) -> crate::model::ChordEvent {
        crate::model::ChordEvent {
            chord: ChordSymbol::Degree {
                root: ScaleDegree::new(degree, Accidental::Natural),
                quality,
                bass: None,
            },
            duration,
            callout: None,
            marking: ChordMarking::None,
        }
    }

    #[test]
    fn triplet_groups_and_remainders_render_even_without_rhythm_counts() {
        for count in [1, 2, 3, 4, 6] {
            let mut chart = ChartDocument::default();
            chart.sections[0].measures.truncate(1);
            chart.sections[0].measures[0].chords = vec![
                chord(
                    Degree::One,
                    ChordQuality::Major,
                    BeatDuration::new(1, 3).unwrap()
                );
                count
            ];
            let svg = render(&chart).unwrap();
            assert_eq!(svg.matches("class=\"triplet-slur\"").count(), count / 3);
            assert_eq!(
                svg.matches("class=\"triplet-number\"").count(),
                count / 3 + count % 3
            );
            assert_eq!(svg.matches("class=\"rhythm-note\"").count(), count);
            assert!(!svg.contains("class=\"rhythm-count\""));
            assert!(!svg.contains('\u{e1d7}'));
        }
        let mut chart = ChartDocument::default();
        chart.sections[0].measures.truncate(2);
        chart.sections[0].measures[0].chords = vec![
            chord(
                Degree::One,
                ChordQuality::Major,
                BeatDuration::new(4, 3).unwrap()
            );
            3
        ];
        chart.sections[0].measures[1].chords = vec![
            chord(
                Degree::Two,
                ChordQuality::Minor,
                BeatDuration::new(1, 3).unwrap()
            );
            2
        ];
        let svg = render(&chart).unwrap();
        assert_eq!(svg.matches("class=\"triplet-slur\"").count(), 1);
        assert_eq!(svg.matches("class=\"triplet-number\"").count(), 3);
        let first = svg
            .split("data-measure=\"1\"")
            .nth(1)
            .unwrap()
            .split("</g>\n<g class=\"measure\"")
            .next()
            .unwrap();
        assert_eq!(first.matches("class=\"rhythm-note\"").count(), 3);
        assert!(!first.contains("class=\"rhythm-count\""));
    }

    #[test]
    fn triplet_rhythm_notes_use_the_actual_base_note() {
        let music = ttf_parser::Face::parse(include_bytes!(env!("LELAND_FONT_PATH")), 0).unwrap();
        for preset in &crate::notation::DURATION_PRESETS {
            let mut chart = ChartDocument::default();
            chart.sections[0].measures.truncate(1);
            chart.sections[0].measures[0].chords[0].duration =
                crate::notation::preset_duration(preset, DurationModifier::Triplet);
            let svg = render(&chart).unwrap();
            let mut path = SvgPath(String::new());
            music
                .outline_glyph(music.glyph_index(preset.glyph).unwrap(), &mut path)
                .unwrap();
            assert!(
                svg.contains(&format!("class=\"rhythm-note\" d=\"{}\"", path.0)),
                "{}",
                preset.name
            );
            assert_eq!(svg.matches("class=\"triplet-number\"").count(), 1);
            assert!(!svg.contains("class=\"rhythm-count\""));
        }
    }

    #[test]
    fn fractional_dotted_notes_replace_counts_without_changing_other_rhythms() {
        let mut chart = ChartDocument::default();
        chart.sections[0].measures.truncate(1);
        chart.sections[0].measures[0].chords = [
            BeatDuration::new(3, 2).unwrap(),
            BeatDuration::new(1, 3).unwrap(),
            BeatDuration::new(1, 1).unwrap(),
            BeatDuration::new(1, 2).unwrap(),
        ]
        .into_iter()
        .map(|duration| chord(Degree::One, ChordQuality::Major, duration))
        .collect();
        let svg = render(&chart).unwrap();
        assert_eq!(svg.matches("class=\"rhythm-note\"").count(), 3);
        assert_eq!(svg.matches("class=\"rhythm-dot\"").count(), 1);
        assert_eq!(svg.matches("class=\"rhythm-tick\"").count(), 1);
        assert!(!svg.contains("class=\"rhythm-count\""));

        chart.metadata.time_signature = TimeSignature {
            numerator: 3,
            denominator: 4,
        };
        chart.sections[0].measures[0].chords = vec![
            chord(
                Degree::One,
                ChordQuality::Major,
                BeatDuration::new(3, 4).unwrap()
            );
            4
        ];
        let svg = render(&chart).unwrap();
        assert_eq!(svg.matches("class=\"rhythm-note\"").count(), 4);
        assert_eq!(svg.matches("class=\"rhythm-dot\"").count(), 4);

        chart.metadata.time_signature = TimeSignature {
            numerator: 6,
            denominator: 8,
        };
        chart.sections[0].measures[0].chords = [
            BeatDuration::new(3, 2).unwrap(),
            BeatDuration::new(1, 1).unwrap(),
            BeatDuration::new(1, 2).unwrap(),
        ]
        .into_iter()
        .map(|duration| chord(Degree::One, ChordQuality::Major, duration))
        .collect();
        let svg = render(&chart).unwrap();
        assert_eq!(svg.matches("class=\"rhythm-tick\"").count(), 6);
        assert!(!svg.contains("class=\"rhythm-note\""));
    }

    #[test]
    fn dotted_rhythm_note_clears_endings_and_chord_marks() {
        let mut chart = ChartDocument::default();
        chart.sections[0].measures.truncate(1);
        let measure = &mut chart.sections[0].measures[0];
        measure.chords[0].duration = BeatDuration::new(3, 2).unwrap();
        measure.chords[0].marking = ChordMarking::Hold;
        measure.ending_start = vec![1];
        measure.ending_end = true;
        let svg = render(&chart).unwrap();
        let note = svg
            .lines()
            .find(|line| line.contains("class=\"rhythm-note\""))
            .unwrap();
        let dot = svg
            .lines()
            .find(|line| line.contains("class=\"rhythm-dot\""))
            .unwrap();
        let origin = |line: &str| {
            let mut values = line
                .split("translate(")
                .nth(1)
                .unwrap()
                .split(')')
                .next()
                .unwrap()
                .split_whitespace();
            (
                values.next().unwrap().parse::<f32>().unwrap(),
                values.next().unwrap().parse::<f32>().unwrap(),
            )
        };
        let (note_x, note_y) = origin(note);
        let (dot_x, dot_y) = origin(dot);
        assert_eq!(note_y, dot_y);
        let music = ttf_parser::Face::parse(include_bytes!(env!("LELAND_FONT_PATH")), 0).unwrap();
        let quarter = music
            .glyph_bounding_box(music.glyph_index('\u{e1d5}').unwrap())
            .unwrap();
        let dot_bounds = music
            .glyph_bounding_box(music.glyph_index('\u{e1e7}').unwrap())
            .unwrap();
        let scale = RHYTHM_NOTE_SIZE / f32::from(music.units_per_em());
        assert!(
            dot_x + f32::from(dot_bounds.x_min) * scale
                - (note_x + f32::from(quarter.x_max) * scale)
                >= 4.1
        );
        for preset in &crate::notation::DURATION_PRESETS {
            let note = RhythmNote::new(&music, preset, true).unwrap();
            let mut svg = String::new();
            note.draw(&mut svg, &music, 50.0, 100.0).unwrap();
            let note_path = svg
                .lines()
                .find(|line| line.contains("class=\"rhythm-note\""))
                .unwrap();
            let dot_path = svg
                .lines()
                .find(|line| line.contains("class=\"rhythm-dot\""))
                .unwrap();
            let (note_x, _) = origin(note_path);
            let (dot_x, _) = origin(dot_path);
            let gap = dot_x + f32::from(dot_bounds.x_min) * scale
                - (note_x + f32::from(note.bounds.x_max) * scale);
            assert!(gap >= 4.1, "{}: {gap}", preset.name);
            let actual_left = note_x + f32::from(note.bounds.x_min) * scale;
            let actual_right = dot_x + f32::from(dot_bounds.x_max) * scale;
            assert!((actual_right - actual_left - note.width()).abs() < 0.001);
        }
        let ending = svg
            .lines()
            .find(|line| line.contains("class=\"ending-number\""))
            .unwrap();
        assert!(attribute(ending, "y") + 4.0 < note_y - 15.0);
    }

    #[test]
    fn triplets_clear_rhythm_endings_and_callouts_and_paginate() {
        let mut chart = ChartDocument::default();
        let mut measure = chart.sections[0].measures[0].clone();
        measure.chords = vec![
            chord(
                Degree::One,
                ChordQuality::Major,
                BeatDuration::new(2, 3).unwrap(),
            ),
            chord(
                Degree::Two,
                ChordQuality::Minor,
                BeatDuration::new(1, 3).unwrap(),
            ),
            chord(
                Degree::Four,
                ChordQuality::Major,
                BeatDuration::new(1, 6).unwrap(),
            ),
        ];
        measure.chords[0].marking = ChordMarking::Hold;
        measure.chords[1].callout = Some(Callout {
            text: "Cue".into(),
            placement: CalloutPlacement::Above,
            boxed: true,
            ..Callout::default()
        });
        chart.sections[0].measures = vec![measure; 80];
        chart.sections[0].measures[0].ending_start = vec![1];
        chart.sections[0].measures[79].ending_end = true;
        chart.options.allow_multiple_pages = true;
        let pages = render_pages(&chart).unwrap();
        assert!(pages.len() > 1);
        assert_eq!(
            pages
                .iter()
                .map(|page| page.matches("class=\"triplet-slur\"").count())
                .sum::<usize>(),
            80
        );
        for page in &pages {
            assert!(page.contains("class=\"ending-bracket\""));
            for line in page
                .lines()
                .filter(|line| line.contains("class=\"triplet-number\""))
            {
                assert!(attribute(line, "y") > 50.0);
            }
        }
        let first = &pages[0];
        let number = first
            .lines()
            .find(|line| line.contains("class=\"triplet-number\""))
            .unwrap();
        let rhythm = first
            .lines()
            .find(|line| line.contains("class=\"rhythm-note\""))
            .unwrap();
        let ending = first
            .lines()
            .find(|line| line.contains("class=\"ending-number\""))
            .unwrap();
        let bracket = first
            .lines()
            .find(|line| line.contains("class=\"ending-bracket\""))
            .unwrap();
        let callout = first
            .lines()
            .skip_while(|line| !line.contains("data-target=\"chord\""))
            .nth(1)
            .unwrap();
        let origin_y: f32 = rhythm
            .split("translate(")
            .nth(1)
            .unwrap()
            .split(')')
            .next()
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        assert!(attribute(number, "y") + 4.0 < origin_y - 15.0);
        assert!(attribute(ending, "y") + 4.0 < attribute(number, "y") - 12.0);
        assert!(attribute(callout, "y") + attribute(callout, "height") < attribute(bracket, "y1"));
    }

    #[test]
    fn eight_whole_measures_share_one_line_without_grid_or_rhythm() {
        let mut chart = ChartDocument::default();
        chart.metadata.title = "Rock & <Roll>".into();
        chart.sections[0].measures = [
            (Degree::One, ChordQuality::Major),
            (Degree::One, ChordQuality::Major),
            (Degree::One, ChordQuality::Major),
            (Degree::Three, ChordQuality::Minor),
            (Degree::Four, ChordQuality::Major),
            (Degree::Six, ChordQuality::Minor),
            (Degree::Five, ChordQuality::Major),
            (Degree::One, ChordQuality::Major),
        ]
        .into_iter()
        .map(|(degree, quality)| Measure {
            chords: vec![chord(degree, quality, BeatDuration::new(4, 1).unwrap())],
            ..Measure::default()
        })
        .collect();
        let svg = render(&chart).unwrap();
        assert!(svg.contains("Rock &amp; &lt;Roll&gt;"));
        assert_eq!(svg.matches("class=\"chord\"").count(), 8);
        let chords: Vec<_> = svg
            .lines()
            .filter(|line| line.contains("class=\"chord\""))
            .map(|line| {
                line.split("aria-label=\"")
                    .nth(1)
                    .unwrap()
                    .split('"')
                    .next()
                    .unwrap()
            })
            .collect();
        assert_eq!(chords, ["1", "1", "1", "3-", "4", "6-", "5", "1"]);
        let baselines: Vec<_> = svg
            .lines()
            .filter(|line| line.contains("class=\"chord\""))
            .map(|line| chord_origin(line).1)
            .collect();
        assert!(baselines.iter().all(|baseline| *baseline == baselines[0]));
        assert_eq!(svg.matches("<rect ").count(), 1);
        assert!(!svg.contains("class=\"rhythm-"));
        assert!(!svg.contains("class=\"measure-underline\""));
        assert!(!svg.contains("class=\"tempo-note\""));
    }

    #[test]
    fn split_bars_are_underlined_and_only_unequal_splits_show_rhythm() {
        let mut chart = ChartDocument::default();
        let first = chord(
            Degree::One,
            ChordQuality::Major,
            BeatDuration::new(2, 1).unwrap(),
        );
        let second = chord(
            Degree::Four,
            ChordQuality::Major,
            BeatDuration::new(2, 1).unwrap(),
        );
        chart.sections[0].measures = vec![
            Measure {
                chords: vec![first.clone(), second.clone()],
                ..Measure::default()
            },
            Measure {
                chords: vec![
                    chord(
                        Degree::One,
                        ChordQuality::Major,
                        BeatDuration::new(3, 1).unwrap(),
                    ),
                    chord(
                        Degree::Four,
                        ChordQuality::Major,
                        BeatDuration::new(1, 1).unwrap(),
                    ),
                ],
                ..Measure::default()
            },
        ];
        let svg = render(&chart).unwrap();
        assert_eq!(svg.matches("class=\"measure-underline\"").count(), 2);
        assert_eq!(svg.matches("class=\"rhythm-tick\"").count(), 4);
        assert!(!svg.contains("class=\"rhythm-count\""));
        assert!(!svg.contains("class=\"measure-warning\""));
    }

    #[test]
    fn fractional_rhythm_uses_time_signature_beats() {
        let mut chart = ChartDocument::default();
        chart.metadata.time_signature = TimeSignature {
            numerator: 6,
            denominator: 8,
        };
        chart.sections[0].measures = vec![Measure {
            chords: vec![
                chord(
                    Degree::One,
                    ChordQuality::Major,
                    BeatDuration::new(1, 4).unwrap(),
                ),
                chord(
                    Degree::Four,
                    ChordQuality::Major,
                    BeatDuration::new(3, 4).unwrap(),
                ),
                chord(
                    Degree::Five,
                    ChordQuality::Major,
                    BeatDuration::new(2, 1).unwrap(),
                ),
            ],
            ..Measure::default()
        }];
        let svg = render(&chart).unwrap();
        assert_eq!(svg.matches("class=\"rhythm-note\"").count(), 2);
        assert_eq!(svg.matches("class=\"rhythm-dot\"").count(), 1);
        assert_eq!(svg.matches("class=\"rhythm-tick\"").count(), 4);
        assert!(!svg.contains("class=\"rhythm-count\""));
        assert!(!svg.contains("class=\"tempo-note\""));
    }

    #[test]
    fn subbeat_presets_use_the_correct_note_glyphs() {
        let music = ttf_parser::Face::parse(include_bytes!(env!("LELAND_FONT_PATH")), 0).unwrap();
        let mut chart = ChartDocument::default();
        chart.sections[0].measures.truncate(1);
        chart.sections[0].measures[0].chords = [
            BeatDuration::new(1, 2).unwrap(),
            BeatDuration::new(1, 4).unwrap(),
            BeatDuration::new(1, 8).unwrap(),
            BeatDuration::new(1, 1).unwrap(),
        ]
        .into_iter()
        .map(|duration| chord(Degree::One, ChordQuality::Major, duration))
        .collect();
        let svg = render(&chart).unwrap();
        assert_eq!(svg.matches("class=\"rhythm-note\"").count(), 3);
        assert_eq!(svg.matches("class=\"rhythm-tick\"").count(), 1);
        for glyph in ['\u{e1d7}', '\u{e1d9}', '\u{e1db}'] {
            let mut path = SvgPath(String::new());
            music
                .outline_glyph(music.glyph_index(glyph).unwrap(), &mut path)
                .unwrap();
            assert!(svg.contains(&format!("class=\"rhythm-note\" d=\"{}\"", path.0)));
        }
        assert!(!svg.contains("class=\"rhythm-count\""));

        chart.metadata.time_signature = TimeSignature {
            numerator: 6,
            denominator: 8,
        };
        chart.sections[0].measures[0].chords.truncate(2);
        let svg = render(&chart).unwrap();
        assert_eq!(svg.matches("class=\"rhythm-note\"").count(), 1);
        assert_eq!(svg.matches("class=\"rhythm-tick\"").count(), 1);
    }

    #[test]
    fn unsupported_fractional_durations_report_location_before_rendering() {
        let mut chart = ChartDocument::default();
        chart.sections[0].measures.truncate(1);
        chart.metadata.time_signature = TimeSignature {
            numerator: 7,
            denominator: 8,
        };
        let duration = BeatDuration::new(7, 8).unwrap();
        chart.sections[0].measures[0].chords =
            vec![chord(Degree::One, ChordQuality::Major, duration); 4];
        let original = chart.to_json().unwrap();
        for fit_to_page in [false, true] {
            chart.options.fit_to_page = fit_to_page;
            let error = render_pages(&chart).unwrap_err();
            assert!(error.contains("Section 1, measure 1, chord 1"));
            assert!(error.contains("7/8") && error.contains("Choose a standard note"));
        }
        chart.options.fit_to_page = false;
        assert_eq!(chart.to_json().unwrap(), original);

        chart.metadata.time_signature = TimeSignature {
            numerator: 8,
            denominator: 4,
        };
        chart.sections[0].measures[0].chords = vec![chord(
            Degree::One,
            ChordQuality::Major,
            BeatDuration::new(7, 1).unwrap(),
        )];
        let svg = render(&chart).unwrap();
        assert!(svg.contains(">7 beats</text>"));
    }

    #[test]
    fn incomplete_measures_are_identified_and_do_not_look_full() {
        let mut chart = ChartDocument::default();
        chart.sections[0].measures = vec![
            Measure {
                chords: vec![chord(
                    Degree::One,
                    ChordQuality::Major,
                    BeatDuration::new(1, 1).unwrap(),
                )],
                ..Measure::default()
            },
            Measure::default(),
            Measure {
                chords: vec![
                    chord(
                        Degree::One,
                        ChordQuality::Major,
                        BeatDuration::new(1, 1).unwrap(),
                    ),
                    chord(
                        Degree::Four,
                        ChordQuality::Major,
                        BeatDuration::new(1, 1).unwrap(),
                    ),
                ],
                ..Measure::default()
            },
        ];
        let svg = render(&chart).unwrap();
        assert_eq!(svg.matches("class=\"measure-warning\"").count(), 3);
        assert_eq!(svg.matches("class=\"rhythm-tick\"").count(), 3);
        assert!(svg.contains(">—</text>"));
    }

    #[test]
    fn dense_measures_wrap_without_splitting_a_group() {
        let mut chart = ChartDocument::default();
        let event = chord(
            Degree::One,
            ChordQuality::Minor13th,
            BeatDuration::new(1, 8).unwrap(),
        );
        chart.sections[0].measures[0].chords = vec![event; 16];
        let more_measures = chart.sections[0].measures.clone();
        chart.sections[0].measures.extend(more_measures);
        let svg = render(&chart).unwrap();
        assert_eq!(svg.matches("class=\"measure\"").count(), 8);
        assert_eq!(svg.matches("class=\"measure-underline\"").count(), 2);
        let baselines: Vec<_> = svg
            .lines()
            .filter(|line| line.contains("class=\"chord\""))
            .map(|line| chord_origin(line).1)
            .collect();
        assert!(baselines.iter().any(|baseline| *baseline > baselines[0]));
    }

    #[test]
    fn oversized_measure_reports_an_error() {
        let mut chart = ChartDocument::default();
        let mut event = chord(
            Degree::One,
            ChordQuality::Minor13th,
            BeatDuration::new(1, 8).unwrap(),
        );
        event.chord = ChordSymbol::Degree {
            root: ScaleDegree::new(Degree::One, Accidental::Sharp),
            quality: ChordQuality::Minor13th,
            bass: Some(ScaleDegree::new(Degree::Seven, Accidental::Flat)),
        };
        chart.sections[0].measures[0].chords = vec![event; 30];
        let error = render(&chart).unwrap_err();
        assert!(error.contains("too-wide chords"));
    }

    #[test]
    fn columns_align_per_section_and_reset_with_a_group_gutter() {
        let mut chart = ChartDocument::default();
        let base = chart.sections[0].measures[0].clone();
        chart.sections[0].measures = vec![base.clone(); 16];
        chart.sections[0].measures[0].chords[0].chord = ChordSymbol::Degree {
            root: ScaleDegree::new(Degree::One, Accidental::Natural),
            quality: ChordQuality::Major7,
            bass: Some(ScaleDegree::new(Degree::Seven, Accidental::Flat)),
        };
        chart.sections[0].measures[8].open_repeat = true;
        chart.add_section();
        chart.sections[1].measures = vec![base; 8];
        let svg = render(&chart).unwrap();
        let fonts = eframe::egui::FontDefinitions::default();
        let font = ttf_parser::Face::parse(&fonts.font_data["Ubuntu-Light"].font, 0).unwrap();
        let music = ttf_parser::Face::parse(include_bytes!(env!("LELAND_FONT_PATH")), 0).unwrap();
        let events = chart
            .sections
            .iter()
            .flat_map(|section| section.measures.iter())
            .flat_map(|measure| measure.chords.iter());
        let x: Vec<f32> = svg
            .lines()
            .filter(|line| line.contains("class=\"chord\""))
            .zip(events)
            .map(|(line, event)| {
                let origin: f32 = line
                    .split("transform=\"translate(")
                    .nth(1)
                    .unwrap()
                    .split(' ')
                    .next()
                    .unwrap()
                    .parse()
                    .unwrap();
                let outline = chord_outline(
                    &font,
                    &music,
                    &event.chord,
                    &chart.options,
                    &chart.metadata.preferred_key,
                )
                .unwrap();
                origin + (outline.left + outline.right) / 2.0
            })
            .collect();
        assert_eq!(x[0], x[8]);
        assert_eq!(x[1], x[9]);
        assert!(x[4] - x[3] > x[3] - x[2] + 30.0);
        assert!(x[17] - x[16] < x[1] - x[0]);
    }

    #[test]
    fn tempo_key_options_and_measure_markers_are_rendered() {
        let mut chart = ChartDocument::default();
        chart.metadata.tempo = Some(Tempo {
            beats_per_minute: 120,
            beat_unit: NoteValue::Eighth,
        });
        chart.options.section_dividers = true;
        chart.options.major_seventh = SymbolStyle::Symbols;
        chart.sections[0].measures[0].chords[0].chord = ChordSymbol::Degree {
            root: ScaleDegree::new(Degree::One, Accidental::Natural),
            quality: ChordQuality::Major7,
            bass: None,
        };
        chart.sections[0].measures[0].open_repeat = true;
        chart.sections[0].measures[0].coda = true;
        chart.sections[0].measures[0].ending_start = vec![1, 2];
        chart.sections[0].measures[1].chords.clear();
        chart.sections[0].measures[1].ending_end = true;
        chart.sections[0].measures[1].close_repeat = true;
        chart.add_section();
        assert!(chart.validate().is_empty());
        let svg = render(&chart).unwrap();
        for marker in [
            "key-circle",
            "tempo-note",
            "tempo",
            "section-divider",
            "open-repeat",
            "close-repeat",
            "coda",
            "ending-start",
            "ending-end",
        ] {
            assert!(
                svg.contains(&format!("class=\"{marker}\"")),
                "missing {marker}"
            );
        }
        assert!(svg.contains("aria-label=\"1Δ7\""));
        assert!(svg.contains(">1, 2.</text>"));
        assert_eq!(svg.matches("class=\"ending-bracket\"").count(), 2);
    }

    #[test]
    fn ending_bracket_continues_across_rows_and_group_gutter() {
        let mut chart = ChartDocument::default();
        let measure = chart.sections[0].measures[0].clone();
        chart.sections[0].measures = vec![measure; 10];
        chart.sections[0].measures[0].ending_start = vec![1];
        chart.sections[0].measures[9].ending_end = true;
        assert!(chart.validate().is_empty());
        let svg = render(&chart).unwrap();
        assert_eq!(svg.matches("class=\"ending-start\"").count(), 1);
        assert_eq!(svg.matches("class=\"ending-end\"").count(), 1);
        assert_eq!(svg.matches("class=\"ending-bracket\"").count(), 11);
    }

    fn attribute(line: &str, name: &str) -> f32 {
        line.split(&format!("{name}=\""))
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
            .parse()
            .unwrap()
    }

    #[test]
    fn markings_fit_chords_rhythm_underlines_and_callouts() {
        let mut chart = ChartDocument::default();
        let measure = &mut chart.sections[0].measures[0];
        measure.chords = vec![
            chord(
                Degree::One,
                ChordQuality::Major7,
                BeatDuration::new(1, 1).unwrap(),
            ),
            chord(
                Degree::Four,
                ChordQuality::Minor,
                BeatDuration::new(3, 1).unwrap(),
            ),
        ];
        measure.chords[0].marking = ChordMarking::Hold;
        measure.chords[0].chord = ChordSymbol::Degree {
            root: ScaleDegree::new(Degree::One, Accidental::Sharp),
            quality: ChordQuality::Major7,
            bass: Some(ScaleDegree::new(Degree::Seven, Accidental::Flat)),
        };
        measure.chords[0].callout = Some(Callout {
            text: "After".into(),
            placement: CalloutPlacement::Below,
            boxed: true,
            ..Callout::default()
        });
        measure.chords[1].marking = ChordMarking::Push;
        chart.sections[0].measures[1].chords[0].marking = ChordMarking::Choke;
        let svg = render(&chart).unwrap();
        assert_eq!(svg.matches("class=\"chord-hold\"").count(), 1);
        assert_eq!(svg.matches("data-marking=\"choke\"").count(), 1);
        assert_eq!(svg.matches("data-marking=\"push\"").count(), 1);
        let fonts = eframe::egui::FontDefinitions::default();
        let font = ttf_parser::Face::parse(&fonts.font_data["Ubuntu-Light"].font, 0).unwrap();
        let music = ttf_parser::Face::parse(include_bytes!(env!("LELAND_FONT_PATH")), 0).unwrap();
        let outline = chord_outline(
            &font,
            &music,
            &chart.sections[0].measures[0].chords[0].chord,
            &chart.options,
            &chart.metadata.preferred_key,
        )
        .unwrap();
        let (_, half_width, half_height, center_y) = outline.diamond();
        assert!(
            (outline.right - outline.left) / 2.0 / half_width
                + (outline.bottom - outline.top) / 2.0 / half_height
                < 1.0
        );
        let chord_lines: Vec<_> = svg
            .lines()
            .filter(|line| line.contains("class=\"chord\""))
            .collect();
        let (origin, baseline) = chord_origin(chord_lines[0]);
        let cx = origin + (outline.left + outline.right) / 2.0;
        let next_origin = chord_origin(chord_lines[1]).0;
        assert!(cx + half_width < next_origin);
        let underline = svg
            .lines()
            .find(|line| line.contains("class=\"measure-underline\""))
            .unwrap();
        assert!(attribute(underline, "y1") >= baseline + center_y + half_height + 4.9);
        let rhythm = svg
            .lines()
            .find(|line| line.contains("class=\"rhythm-tick\""))
            .unwrap();
        assert!(attribute(rhythm, "y2") <= baseline + (center_y - half_height).min(-42.0) - 5.0);
        let callout_rect = svg
            .lines()
            .skip_while(|line| !line.contains("data-target=\"chord\""))
            .nth(1)
            .unwrap();
        assert!(attribute(callout_rect, "y") > attribute(underline, "y1"));
    }

    #[test]
    fn optional_barlines_respect_repeats_group_gutters_and_line_breaks() {
        let mut chart = ChartDocument::default();
        let base = chart.sections[0].measures[0].clone();
        chart.sections[0].measures = vec![base; 8];
        assert!(
            !render(&chart)
                .unwrap()
                .contains("class=\"measure-barline\"")
        );
        chart.options.measure_barlines = true;
        chart.options.measure_gutter = 10;
        chart.options.group_gutter = 40;
        let svg = render(&chart).unwrap();
        let bars: Vec<_> = svg
            .lines()
            .filter(|line| line.contains("class=\"measure-barline\""))
            .collect();
        assert_eq!(bars.len(), 7);
        let chords: Vec<_> = svg
            .lines()
            .filter(|line| line.contains("class=\"chord\""))
            .map(chord_origin)
            .collect();
        let x = attribute(bars[3], "x1");
        let fonts = eframe::egui::FontDefinitions::default();
        let font = ttf_parser::Face::parse(&fonts.font_data["Ubuntu-Light"].font, 0).unwrap();
        let music = ttf_parser::Face::parse(include_bytes!(env!("LELAND_FONT_PATH")), 0).unwrap();
        let outline = chord_outline(
            &font,
            &music,
            &chart.sections[0].measures[0].chords[0].chord,
            &chart.options,
            &chart.metadata.preferred_key,
        )
        .unwrap();
        assert!(
            (x - ((chords[3].0 + chords[4].0 + outline.left + outline.right) / 2.0)).abs() < 0.01
        );
        chart.sections[0].measures[1].close_repeat = true;
        chart.sections[0].measures[3].open_repeat = true;
        chart.sections[0].measures[5].line_break_before = true;
        let svg = render(&chart).unwrap();
        assert_eq!(svg.matches("class=\"measure-barline\"").count(), 4);
        assert!(svg.contains("class=\"open-repeat\""));
        assert!(svg.contains("class=\"close-repeat\""));
    }

    #[test]
    fn hold_rows_paginate_with_below_callouts() {
        let mut chart = ChartDocument::default();
        let mut measure = chart.sections[0].measures[0].clone();
        measure.chords[0].marking = ChordMarking::Hold;
        measure.chords[0].callout = Some(Callout {
            text: "Cue".into(),
            placement: CalloutPlacement::Below,
            boxed: true,
            ..Callout::default()
        });
        chart.sections[0].measures = vec![measure; 72];
        chart.options.allow_multiple_pages = true;
        let pages = render_pages(&chart).unwrap();
        assert!(pages.len() > 1);
        assert_eq!(
            pages
                .iter()
                .map(|page| page.matches("class=\"chord-hold\"").count())
                .sum::<usize>(),
            72
        );
        let bottom = LEFT + (PAGE_WIDTH * 11.0 / 8.5 - 2.0 * LEFT);
        for page in pages {
            for line in page.lines().filter(|line| line.starts_with("<rect x=")) {
                assert!(attribute(line, "y") + attribute(line, "height") <= bottom);
            }
        }
    }

    fn chord_origin(line: &str) -> (f32, f32) {
        let mut parts = line
            .split("transform=\"translate(")
            .nth(1)
            .unwrap()
            .split(')')
            .next()
            .unwrap()
            .split(' ');
        (
            parts.next().unwrap().parse().unwrap(),
            parts.next().unwrap().parse().unwrap(),
        )
    }

    #[test]
    fn underline_matches_visible_glyph_bounds() {
        let mut chart = ChartDocument::default();
        chart.sections[0].measures[0].chords = vec![
            chord(
                Degree::One,
                ChordQuality::Major7,
                BeatDuration::new(2, 1).unwrap(),
            ),
            chord(
                Degree::Four,
                ChordQuality::Minor,
                BeatDuration::new(2, 1).unwrap(),
            ),
        ];
        let svg = render(&chart).unwrap();
        let lines: Vec<_> = svg
            .lines()
            .filter(|line| line.contains("class=\"chord\""))
            .collect();
        let underline = svg
            .lines()
            .find(|line| line.contains("class=\"measure-underline\""))
            .unwrap();
        let fonts = eframe::egui::FontDefinitions::default();
        let face = ttf_parser::Face::parse(&fonts.font_data["Ubuntu-Light"].font, 0).unwrap();
        let music = ttf_parser::Face::parse(include_bytes!(env!("LELAND_FONT_PATH")), 0).unwrap();
        let left = chord_outline(
            &face,
            &music,
            &chart.sections[0].measures[0].chords[0].chord,
            &chart.options,
            &chart.metadata.preferred_key,
        )
        .unwrap()
        .left;
        let right = chord_outline(
            &face,
            &music,
            &chart.sections[0].measures[0].chords[1].chord,
            &chart.options,
            &chart.metadata.preferred_key,
        )
        .unwrap()
        .right;
        assert!((attribute(underline, "x1") - (chord_origin(lines[0]).0 + left)).abs() < 0.001);
        assert!((attribute(underline, "x2") - (chord_origin(lines[1]).0 + right)).abs() < 0.001);
    }

    #[test]
    fn spacing_heading_and_repeat_settings_affect_layout() {
        let mut chart = ChartDocument::default();
        let measure = chart.sections[0].measures[0].clone();
        chart.sections[0].measures = vec![measure; 8];
        chart.sections[0].measures[0].chords = vec![
            chord(
                Degree::One,
                ChordQuality::Major,
                BeatDuration::new(2, 1).unwrap(),
            ),
            chord(
                Degree::Four,
                ChordQuality::Major,
                BeatDuration::new(2, 1).unwrap(),
            ),
        ];
        chart.sections[0].measures[1].close_repeat = true;
        let original = render(&chart).unwrap();
        assert!(!original.contains("class=\"repeat-count\""));
        chart.sections[0].measures[1].repeat_count = 3;
        chart.options.chord_gutter = 40;
        chart.options.measure_gutter = 7;
        chart.options.group_gutter = 60;
        chart.options.heading_placement = HeadingPlacement::Left;
        chart.options.heading_margin_before = 10;
        chart.options.heading_margin_after = 20;
        let changed = render(&chart).unwrap();
        assert!(changed.contains("class=\"repeat-count\""));
        assert!(changed.contains(">×3</text>"));
        let heading = changed
            .lines()
            .find(|line| line.contains("class=\"section-heading\""))
            .unwrap();
        let first = changed
            .lines()
            .find(|line| line.contains("class=\"chord\""))
            .unwrap();
        assert_eq!(attribute(heading, "y"), chord_origin(first).1);
        chart.options.heading_margin_before = 0;
        chart.options.heading_margin_after = 0;
        let without_margins = render(&chart).unwrap();
        let first_without_margins = without_margins
            .lines()
            .find(|line| line.contains("class=\"chord\""))
            .unwrap();
        assert_eq!(
            chord_origin(first).1 - chord_origin(first_without_margins).1,
            30.0
        );
        assert!(chord_origin(first).0 > 100.0);
        assert_ne!(original, changed);
    }

    #[test]
    fn gutter_changes_move_only_the_expected_chords_and_groups() {
        fn origins(chart: &ChartDocument) -> Vec<f32> {
            render(chart)
                .unwrap()
                .lines()
                .filter(|line| line.contains("class=\"chord\""))
                .map(|line| chord_origin(line).0)
                .collect()
        }
        let mut chart = ChartDocument::default();
        let measure = chart.sections[0].measures[0].clone();
        chart.sections[0].measures = vec![measure; 8];
        let original = origins(&chart);
        chart.options.measure_gutter += 7;
        let measures = origins(&chart);
        assert!((measures[1] - original[1] - 7.0).abs() < 0.001);
        assert!((measures[4] - original[4] - 28.0).abs() < 0.001);
        chart.options.group_gutter += 15;
        let groups = origins(&chart);
        assert!((groups[3] - measures[3]).abs() < 0.001);
        assert!((groups[4] - measures[4] - 15.0).abs() < 0.001);

        chart.sections[0].measures[0].chords = vec![
            chord(
                Degree::One,
                ChordQuality::Major,
                BeatDuration::new(2, 1).unwrap(),
            ),
            chord(
                Degree::Four,
                ChordQuality::Major,
                BeatDuration::new(2, 1).unwrap(),
            ),
        ];
        let before = origins(&chart);
        chart.options.chord_gutter += 20;
        let after = origins(&chart);
        assert!(((after[1] - after[0]) - (before[1] - before[0]) - 20.0).abs() < 0.001);
    }

    #[test]
    fn chord_gutter_matches_visible_gap_when_no_extra_notation_needs_space() {
        let fonts = eframe::egui::FontDefinitions::default();
        let font = ttf_parser::Face::parse(&fonts.font_data["Ubuntu-Light"].font, 0).unwrap();
        let music = ttf_parser::Face::parse(include_bytes!(env!("LELAND_FONT_PATH")), 0).unwrap();
        let mut chart = ChartDocument::default();
        chart.sections[0].measures.truncate(1);
        chart.sections[0].measures[0].chords = vec![
            chord(
                Degree::One,
                ChordQuality::Major,
                BeatDuration::new(2, 1).unwrap(),
            ),
            chord(
                Degree::Four,
                ChordQuality::Minor13th,
                BeatDuration::new(2, 1).unwrap(),
            ),
        ];
        for gutter in [0, 5, 20] {
            chart.options.chord_gutter = gutter;
            let svg = render(&chart).unwrap();
            let lines: Vec<_> = svg
                .lines()
                .filter(|line| line.contains("class=\"chord\""))
                .collect();
            let origins: Vec<_> = lines.iter().map(|line| chord_origin(line).0).collect();
            let first = chord_outline(
                &font,
                &music,
                &chart.sections[0].measures[0].chords[0].chord,
                &chart.options,
                &chart.metadata.preferred_key,
            )
            .unwrap();
            let second = chord_outline(
                &font,
                &music,
                &chart.sections[0].measures[0].chords[1].chord,
                &chart.options,
                &chart.metadata.preferred_key,
            )
            .unwrap();
            let gap = origins[1] + second.left - origins[0] - first.right;
            assert!(
                (gap - f32::from(gutter)).abs() < 0.001,
                "gutter {gutter}: gap {gap}"
            );
        }
    }

    #[test]
    fn simple_measures_pack_tightly_without_overlapping() {
        let fonts = eframe::egui::FontDefinitions::default();
        let font = ttf_parser::Face::parse(&fonts.font_data["Ubuntu-Light"].font, 0).unwrap();
        let music = ttf_parser::Face::parse(include_bytes!(env!("LELAND_FONT_PATH")), 0).unwrap();
        let mut chart = ChartDocument::default();
        chart.sections[0].measures.truncate(2);
        chart.options.measure_gutter = 0;
        let svg = render(&chart).unwrap();
        let origins: Vec<_> = svg
            .lines()
            .filter(|line| line.contains("class=\"chord\""))
            .map(chord_origin)
            .collect();
        let outline = chord_outline(
            &font,
            &music,
            &chart.sections[0].measures[0].chords[0].chord,
            &chart.options,
            &chart.metadata.preferred_key,
        )
        .unwrap();
        let gap = origins[1].0 + outline.left - origins[0].0 - outline.right;
        assert!((11.99..=15.0).contains(&gap), "gap {gap}");

        chart.options.measure_gutter = 10;
        let svg = render(&chart).unwrap();
        let origins: Vec<_> = svg
            .lines()
            .filter(|line| line.contains("class=\"chord\""))
            .map(chord_origin)
            .collect();
        let larger_gap = origins[1].0 + outline.left - origins[0].0 - outline.right;
        assert!((larger_gap - gap - 10.0).abs() < 0.001);
    }

    #[test]
    fn row_gap_is_adjustable_and_preserves_callout_clearance() {
        let mut chart = ChartDocument::default();
        let measure = chart.sections[0].measures[0].clone();
        chart.sections[0].measures = vec![measure; 16];
        chart.options.row_gap = 0;
        let baselines = |svg: &str| {
            svg.lines()
                .filter(|line| line.contains("class=\"chord\""))
                .map(|line| chord_origin(line).1)
                .collect::<Vec<_>>()
        };
        let compact = baselines(&render(&chart).unwrap());
        assert_eq!(compact[8] - compact[0], 46.0);
        chart.options.row_gap = 30;
        let spaced = baselines(&render(&chart).unwrap());
        assert_eq!(spaced[8] - spaced[0], 76.0);

        chart.options.row_gap = 0;
        chart.sections[0].measures[0].callout = Some(Callout {
            text: "Below".into(),
            placement: CalloutPlacement::Below,
            boxed: true,
            ..Callout::default()
        });
        chart.sections[0].measures[8].callout = Some(Callout {
            text: "Above".into(),
            placement: CalloutPlacement::Above,
            boxed: true,
            ..Callout::default()
        });
        let svg = render(&chart).unwrap();
        let boxes: Vec<_> = svg
            .lines()
            .filter(|line| line.starts_with("<rect x="))
            .collect();
        assert_eq!(boxes.len(), 2);
        assert!(
            attribute(boxes[0], "y") + attribute(boxes[0], "height") < attribute(boxes[1], "y")
        );
    }

    #[test]
    fn zero_row_gap_clears_continuing_endings_and_triplets() {
        let mut chart = ChartDocument::default();
        let measure = chart.sections[0].measures[0].clone();
        chart.sections[0].measures = vec![measure; 2];
        chart.sections[0].measures[0].ending_start = vec![1];
        chart.sections[0].measures[1].ending_end = true;
        chart.sections[0].measures[1].line_break_before = true;
        chart.sections[0].measures[1].chords = vec![
            chord(
                Degree::One,
                ChordQuality::Major,
                BeatDuration::new(2, 3).unwrap()
            );
            3
        ];
        chart.options.row_gap = 0;
        let svg = render(&chart).unwrap();
        let first_baseline = svg
            .lines()
            .find(|line| line.contains("class=\"chord\""))
            .map(chord_origin)
            .unwrap()
            .1;
        let second_bracket = svg
            .lines()
            .filter(|line| line.contains("class=\"ending-bracket\""))
            .nth(1)
            .unwrap();
        assert!(attribute(second_bracket, "y1") >= first_baseline + 23.0);
    }

    #[test]
    fn zero_chord_gutter_reserves_space_for_holds_and_callouts() {
        let fonts = eframe::egui::FontDefinitions::default();
        let font = ttf_parser::Face::parse(&fonts.font_data["Ubuntu-Light"].font, 0).unwrap();
        let music = ttf_parser::Face::parse(include_bytes!(env!("LELAND_FONT_PATH")), 0).unwrap();
        let mut chart = ChartDocument::default();
        chart.options.chord_gutter = 0;
        chart.sections[0].measures.truncate(1);
        let measure = &mut chart.sections[0].measures[0];
        measure.chords = vec![
            chord(
                Degree::One,
                ChordQuality::Major,
                BeatDuration::new(2, 1).unwrap(),
            ),
            chord(
                Degree::Four,
                ChordQuality::Minor7,
                BeatDuration::new(1, 1).unwrap(),
            ),
            chord(
                Degree::Five,
                ChordQuality::Major,
                BeatDuration::new(3, 4).unwrap(),
            ),
        ];
        measure.chords[0].marking = ChordMarking::Hold;
        measure.chords[1].callout = Some(Callout {
            text: "Cue here".into(),
            placement: CalloutPlacement::Above,
            boxed: true,
            ..Callout::default()
        });
        let svg = render(&chart).unwrap();
        let centers: Vec<_> = svg
            .lines()
            .filter(|line| line.contains("class=\"chord\""))
            .zip(&chart.sections[0].measures[0].chords)
            .map(|(line, event)| {
                let outline = chord_outline(
                    &font,
                    &music,
                    &event.chord,
                    &chart.options,
                    &chart.metadata.preferred_key,
                )
                .unwrap();
                chord_origin(line).0 + (outline.left + outline.right) / 2.0
            })
            .collect();
        let first = chord_outline(
            &font,
            &music,
            &chart.sections[0].measures[0].chords[0].chord,
            &chart.options,
            &chart.metadata.preferred_key,
        )
        .unwrap();
        let third = chord_outline(
            &font,
            &music,
            &chart.sections[0].measures[0].chords[2].chord,
            &chart.options,
            &chart.metadata.preferred_key,
        )
        .unwrap();
        let callout_width = callout_size(
            chart.sections[0].measures[0].chords[1]
                .callout
                .as_ref()
                .unwrap(),
        )
        .0;
        assert!(centers[0] + first.diamond().1 + 0.75 <= centers[1] - callout_width / 2.0 + 0.001);
        assert!(
            centers[1] + callout_width / 2.0
                <= centers[2] - (third.right - third.left) / 2.0 + 0.001
        );
    }

    #[test]
    fn forced_break_restarts_columns_and_grouping() {
        let mut chart = ChartDocument::default();
        let base = chart.sections[0].measures[0].clone();
        chart.sections[0].measures = vec![base; 9];
        chart.sections[0].measures[2].line_break_before = true;
        let svg = render(&chart).unwrap();
        let positions: Vec<_> = svg
            .lines()
            .filter(|line| line.contains("class=\"chord\""))
            .map(chord_origin)
            .collect();
        assert_eq!(positions[0].0, positions[2].0);
        assert_eq!(
            positions[2].1 - positions[0].1,
            46.0 + f32::from(chart.options.row_gap)
        );
        assert!(positions[6].0 - positions[5].0 > positions[5].0 - positions[4].0 + 30.0);
    }

    #[test]
    fn page_overflow_pagination_and_fit_preserve_all_measures() {
        let mut chart = ChartDocument::default();
        let base = chart.sections[0].measures[0].clone();
        chart.sections[0].measures = vec![base; 100];
        chart.sections[0].measures[0].ending_start = vec![1];
        chart.sections[0].measures[99].ending_end = true;
        assert!(
            render_pages(&chart)
                .unwrap_err()
                .contains("Enable additional pages")
        );
        chart.options.allow_multiple_pages = true;
        let pages = render_pages(&chart).unwrap();
        assert!(pages.len() > 1);
        assert_eq!(
            pages
                .iter()
                .map(|page| page.matches("class=\"measure\"").count())
                .sum::<usize>(),
            100
        );
        assert_eq!(
            pages
                .iter()
                .map(|page| page.matches("class=\"ending-end\"").count())
                .sum::<usize>(),
            1
        );
        assert!(
            pages
                .iter()
                .all(|page| page.contains("class=\"ending-bracket\""))
        );
        assert!(pages[0].contains("width=\"8.5in\" height=\"11in\""));
        chart.options.page_size = crate::model::PageSize::Legal;
        let legal = render_pages(&chart).unwrap();
        assert!(legal[0].contains("height=\"14in\""));
        assert!(legal.len() <= pages.len());
        chart.options.fit_to_page = true;
        let fitted = render_pages(&chart).unwrap();
        assert_eq!(fitted.len(), 1);
        assert_eq!(fitted[0].matches("class=\"measure\"").count(), 100);
    }

    #[test]
    fn manual_scale_changes_page_transform_and_wrapping() {
        let mut chart = ChartDocument::default();
        chart.options.measure_gutter = 50;
        let measure = chart.sections[0].measures[0].clone();
        chart.sections[0].measures = vec![measure; 8];
        let normal = render(&chart).unwrap();
        assert!(normal.contains("scale(1) translate(-50 -50)"));
        let baselines = |svg: &str| {
            svg.lines()
                .filter(|line| line.contains("class=\"chord\""))
                .map(|line| chord_origin(line).1)
                .collect::<Vec<_>>()
        };
        let normal_baselines = baselines(&normal);
        assert!(
            normal_baselines
                .iter()
                .all(|baseline| *baseline == normal_baselines[0])
        );
        chart.options.scale_percent = 200;
        let enlarged = render(&chart).unwrap();
        assert!(enlarged.contains("scale(2) translate(-50 -50)"));
        let enlarged_baselines = baselines(&enlarged);
        assert_eq!(
            enlarged_baselines
                .iter()
                .filter(|baseline| **baseline == enlarged_baselines[0])
                .count(),
            4
        );
        assert_eq!(
            enlarged_baselines[4] - enlarged_baselines[0],
            46.0 + f32::from(chart.options.row_gap)
        );
    }

    #[test]
    fn callouts_render_in_separate_lanes_and_preserve_multiline_text() {
        let mut chart = ChartDocument::default();
        let make = |text: &str, placement| Callout {
            text: text.to_owned(),
            placement,
            boxed: true,
            ..Callout::default()
        };
        chart.sections[0].callout =
            Some(make("Section & cue\nsecond line", CalloutPlacement::Above));
        chart.sections[0].measures[0].callout = Some(make("Measure", CalloutPlacement::Above));
        chart.sections[0].measures[0].chords[0].callout =
            Some(make("Chord", CalloutPlacement::Above));
        chart.sections[0].measures[1].callout =
            Some(make("Below measure", CalloutPlacement::Below));
        chart.sections[0].measures[1].chords[0].callout =
            Some(make("Below chord", CalloutPlacement::Below));
        let svg = render(&chart).unwrap();
        assert!(svg.contains(">Section &amp; cue</text>"));
        assert!(svg.contains(">second line</text>"));
        assert_eq!(svg.matches("class=\"callout\"").count(), 5);
        let mut boxes = Vec::new();
        let mut target = None;
        for line in svg.lines() {
            if line.contains("class=\"callout\"") {
                target = Some(line.to_owned());
            } else if line.starts_with("<rect ")
                && let Some(target) = target.take()
            {
                boxes.push((target, attribute(line, "y"), attribute(line, "height")));
            }
        }
        let find = |name: &str, placement: &str| {
            boxes
                .iter()
                .find(|(target, _, _)| {
                    target.contains(&format!("data-target=\"{name}\""))
                        && target.contains(&format!("data-placement=\"{placement}\""))
                })
                .unwrap()
        };
        let section = find("section", "above");
        let measure = find("measure", "above");
        let chord = find("chord", "above");
        assert!(section.1 + section.2 <= measure.1);
        assert!(measure.1 + measure.2 <= chord.1);
        let below_chord = find("chord", "below");
        let below_measure = find("measure", "below");
        assert!(below_chord.1 + below_chord.2 <= below_measure.1);
    }

    #[test]
    fn callouts_wrap_and_paginate_without_splitting_rows() {
        let mut chart = ChartDocument::default();
        let measure = chart.sections[0].measures[0].clone();
        chart.sections[0].measures = vec![measure; 160];
        chart.options.allow_multiple_pages = true;
        chart.sections[0].measures[0].chords[0].callout = Some(Callout {
            text: "1234567890123456789012345".to_owned(),
            placement: CalloutPlacement::Above,
            boxed: false,
            ..Callout::default()
        });
        chart.sections[0].measures[24].callout = Some(Callout {
            text: "First line\nSecond line\nThird line".to_owned(),
            placement: CalloutPlacement::Below,
            boxed: true,
            ..Callout::default()
        });
        let pages = render_pages(&chart).unwrap();
        assert!(pages.len() > 1);
        assert_eq!(
            pages
                .iter()
                .map(|page| page.matches("class=\"measure\"").count())
                .sum::<usize>(),
            160
        );
        let all = pages.join("");
        for line in [
            "123456789012345678901234",
            "5",
            "First line",
            "Second line",
            "Third line",
        ] {
            assert!(all.contains(&format!(">{line}</text>")));
        }
        let group = all
            .split("data-target=\"chord\"")
            .nth(1)
            .unwrap()
            .split("</g>")
            .next()
            .unwrap();
        assert!(!group.contains("<rect "));
    }

    #[test]
    fn below_section_callout_follows_last_row() {
        let mut chart = ChartDocument::default();
        let measure = chart.sections[0].measures[0].clone();
        chart.sections[0].measures = vec![measure; 12];
        chart.sections[0].callout = Some(Callout {
            text: "After section".to_owned(),
            placement: CalloutPlacement::Below,
            boxed: true,
            ..Callout::default()
        });
        let svg = render(&chart).unwrap();
        let last_baseline = svg
            .lines()
            .filter(|line| line.contains("class=\"chord\""))
            .map(chord_origin)
            .next_back()
            .unwrap()
            .1;
        let mut lines = svg.lines();
        let callout_rect = lines
            .find(|line| line.contains("data-target=\"section\""))
            .and_then(|_| lines.next())
            .unwrap();
        assert!(attribute(callout_rect, "y") > last_baseline);
    }

    #[test]
    fn section_margin_and_notation_have_expected_geometry() {
        let mut chart = ChartDocument::default();
        chart.add_section();
        chart.add_measure(1);
        let original = render(&chart).unwrap();
        chart.options.section_margin = 40;
        chart.sections[0].measures[0].chords[0].chord = ChordSymbol::Degree {
            root: ScaleDegree::new(Degree::One, Accidental::Sharp),
            quality: ChordQuality::Minor7,
            bass: Some(ScaleDegree::new(Degree::Three, Accidental::Flat)),
        };
        chart.metadata.preferred_key.tonic.accidental = Accidental::Flat;
        let changed = render(&chart).unwrap();
        let headings = |svg: &str| {
            svg.lines()
                .filter(|line| line.contains("class=\"section-heading\""))
                .map(|line| attribute(line, "y"))
                .collect::<Vec<_>>()
        };
        assert_eq!(headings(&changed)[1] - headings(&original)[1], 40.0);
        assert!(changed.contains("class=\"section-heading\" font-weight=\"bold\""));
        assert!(changed.contains("class=\"key-accidental\""));
        let chord = changed
            .lines()
            .find(|line| line.contains("class=\"chord\""))
            .unwrap();
        assert_eq!(chord.matches("class=\"accidental\"").count(), 2);
        assert_eq!(chord.matches("class=\"quality\"").count(), 2);
        let fonts = eframe::egui::FontDefinitions::default();
        let font = ttf_parser::Face::parse(&fonts.font_data["Ubuntu-Light"].font, 0).unwrap();
        let expected = 11.0 / f32::from(font.units_per_em());
        assert_eq!(
            chord
                .matches(&format!("scale({expected} -{expected})"))
                .count(),
            1
        );
        assert!(chord.contains("data-minor-sign=\"true\""));
    }

    #[test]
    fn minor_sign_is_bold_and_centered_with_quality_in_score() {
        let fonts = eframe::egui::FontDefinitions::default();
        let font = ttf_parser::Face::parse(&fonts.font_data["Ubuntu-Light"].font, 0).unwrap();
        let music = ttf_parser::Face::parse(include_bytes!(env!("LELAND_FONT_PATH")), 0).unwrap();
        let options = ChartOptions {
            minor: SymbolStyle::Symbols,
            ..ChartOptions::default()
        };
        let root = font
            .glyph_bounding_box(font.glyph_index('1').unwrap())
            .unwrap();
        let root_top = f32::from(root.y_max) * 22.0 / f32::from(font.units_per_em());
        for (quality, digits) in [
            (ChordQuality::Minor, "7"),
            (ChordQuality::Minor7, "7"),
            (ChordQuality::Minor6, "6"),
            (ChordQuality::Minor9, "9"),
            (ChordQuality::Minor11th, "11"),
            (ChordQuality::Minor13th, "13"),
        ] {
            let symbol = ChordSymbol::Degree {
                root: ScaleDegree::new(Degree::One, Accidental::Sharp),
                quality,
                bass: Some(ScaleDegree::new(Degree::Five, Accidental::Flat)),
            };
            let outline =
                chord_outline(&font, &music, &symbol, &options, &MusicalKey::default()).unwrap();
            let sign = outline
                .paths
                .split("<path ")
                .find(|path| path.contains("data-minor-sign=\"true\""))
                .unwrap();
            let data = sign
                .split("d=\"M")
                .nth(1)
                .unwrap()
                .split('"')
                .next()
                .unwrap();
            let (origin, rest) = data.split_once('h').unwrap();
            let sign_top: f32 = origin.split_whitespace().nth(1).unwrap().parse().unwrap();
            let thickness: f32 = rest
                .split_once('v')
                .unwrap()
                .1
                .split('h')
                .next()
                .unwrap()
                .parse()
                .unwrap();
            let quality_height = digits
                .chars()
                .map(|digit| {
                    let bounds = font
                        .glyph_bounding_box(font.glyph_index(digit).unwrap())
                        .unwrap();
                    f32::from(bounds.y_max - bounds.y_min) * 11.0 / f32::from(font.units_per_em())
                })
                .fold(0.0, f32::max);
            assert!(thickness >= 1.9);
            assert!(
                (sign_top + thickness / 2.0 - (-root_top + quality_height / 2.0)).abs() < 0.001,
                "{quality:?}"
            );
            assert!(sign_top >= outline.top && sign_top + thickness <= outline.bottom);
        }
    }

    #[test]
    fn section_divider_is_compact_and_clears_callouts_and_headings() {
        for placement in [HeadingPlacement::Above, HeadingPlacement::Left] {
            let mut chart = ChartDocument::default();
            chart.add_section();
            chart.add_measure(1);
            chart.options.section_dividers = true;
            chart.options.heading_placement = placement;
            let plain = render(&chart).unwrap();
            let baselines: Vec<_> = plain
                .lines()
                .filter(|line| line.contains("class=\"chord\""))
                .map(|line| chord_origin(line).1)
                .collect();
            let divider = plain
                .lines()
                .find(|line| line.contains("class=\"section-divider\""))
                .unwrap();
            let y = attribute(divider, "y1");
            assert!(y - baselines[0] <= 40.0);
            assert!(
                baselines[4] - y
                    <= if placement == HeadingPlacement::Left {
                        40.0
                    } else {
                        65.0
                    }
            );

            chart.sections[0].callout = Some(Callout {
                text: "After".into(),
                placement: CalloutPlacement::Below,
                boxed: true,
                ..Callout::default()
            });
            chart.sections[1].callout = Some(Callout {
                text: "Before".into(),
                placement: CalloutPlacement::Above,
                boxed: true,
                ..Callout::default()
            });
            let svg = render(&chart).unwrap();
            let divider = svg
                .lines()
                .find(|line| line.contains("class=\"section-divider\""))
                .unwrap();
            let y = attribute(divider, "y1");
            let callout_rect = |placement: &str| {
                svg.lines()
                    .skip_while(|line| !line.contains(&format!("data-placement=\"{placement}\"")))
                    .nth(1)
                    .unwrap()
            };
            let below = callout_rect("below");
            let above = callout_rect("above");
            assert!(attribute(below, "y") + attribute(below, "height") + 5.0 <= y);
            assert!(y + 5.0 <= attribute(above, "y"));
        }
    }

    #[test]
    fn section_dividers_are_not_orphaned_when_next_section_moves_to_a_new_page() {
        let mut chart = ChartDocument::default();
        let base = chart.sections[0].measures[0].clone();
        chart.sections[0].measures = vec![base; 120];
        chart.add_section();
        chart.options.section_dividers = true;
        chart.options.allow_multiple_pages = true;
        chart.sections[1].callout = Some(Callout {
            text: (0..35).map(|_| "line").collect::<Vec<_>>().join("\n"),
            placement: CalloutPlacement::Above,
            boxed: true,
            ..Callout::default()
        });
        let pages = render_pages(&chart).unwrap();
        assert!(pages.len() > 1);
        assert!(pages.last().unwrap().contains(">Verse 2</text>"));
        assert!(!pages.last().unwrap().contains("class=\"section-divider\""));
        for page in &pages {
            if page.contains("class=\"section-divider\"") {
                assert!(page.contains(">Verse 2</text>"));
            }
        }
    }
}
