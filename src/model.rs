use serde::{Deserialize, Serialize};

pub const CURRENT_SCHEMA_VERSION: u16 = 11;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChartDocument {
    pub schema_version: u16,
    pub metadata: ChartMetadata,
    #[serde(default)]
    pub options: ChartOptions,
    #[serde(default)]
    pub page_svgs: Vec<PageSvg>,
    pub sections: Vec<Section>,
}

impl Default for ChartDocument {
    fn default() -> Self {
        let duration = BeatDuration::new(4, 1).expect("a four-beat duration is valid");

        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            metadata: ChartMetadata::default(),
            options: ChartOptions::default(),
            page_svgs: Vec::new(),
            sections: vec![Section {
                name: "Verse".to_owned(),
                abbreviation: Some("V".to_owned()),
                occurrence: Some(1),
                callout: None,
                measures: (0..4)
                    .map(|_| Measure {
                        chords: vec![ChordEvent {
                            chord: ChordSymbol::Degree {
                                root: ScaleDegree::new(Degree::One, Accidental::Natural),
                                quality: ChordQuality::Major,
                                bass: None,
                            },
                            duration,
                            callout: None,
                            marking: ChordMarking::None,
                        }],
                        ..Measure::default()
                    })
                    .collect(),
            }],
        }
    }
}

impl ChartDocument {
    pub fn from_json(json: &str) -> Result<Self, ChartFileError> {
        let mut chart: Self = serde_json::from_str(json)?;
        if (1..=10).contains(&chart.schema_version) {
            for (section_index, section) in chart.sections.iter_mut().enumerate() {
                for (measure_index, measure) in section.measures.iter_mut().enumerate() {
                    if measure.close_repeat && measure.repeat_count > 0 {
                        let Some(total_plays) = measure.repeat_count.checked_add(1) else {
                            return Err(ChartFileError::Validation(vec![ValidationIssue::new(
                                format!(
                                    "sections[{section_index}].measures[{measure_index}].repeat_count"
                                ),
                                "cannot migrate the old additional-repeat count to total plays",
                            )]));
                        };
                        measure.repeat_count = total_plays;
                    }
                }
            }
        }
        if chart.schema_version == 1 && chart.metadata.preferred_key.mode == KeyMode::Minor {
            let key = &mut chart.metadata.preferred_key;
            key.tonic = key.tonic.relative_major();
            key.mode = KeyMode::Major;
        }
        if (1..=10).contains(&chart.schema_version) {
            chart.schema_version = CURRENT_SCHEMA_VERSION;
        }
        let issues = chart.validate();
        if issues.is_empty() {
            Ok(chart)
        } else {
            Err(ChartFileError::Validation(issues))
        }
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn validate(&self) -> Vec<ValidationIssue> {
        let mut issues = Vec::new();

        if self.schema_version != CURRENT_SCHEMA_VERSION {
            issues.push(ValidationIssue::new(
                "schema_version",
                format!(
                    "unsupported schema version {}; expected {}",
                    self.schema_version, CURRENT_SCHEMA_VERSION
                ),
            ));
        }

        if self.metadata.title.trim().is_empty() {
            issues.push(ValidationIssue::new(
                "metadata.title",
                "chart title cannot be empty",
            ));
        }
        if self.metadata.preferred_key.mode != KeyMode::Major {
            issues.push(ValidationIssue::new(
                "metadata.preferred_key",
                "only major keys are supported",
            ));
        }

        let capacity = self.metadata.time_signature.measure_capacity();
        if capacity.is_none() {
            issues.push(ValidationIssue::new(
                "metadata.time_signature",
                "time signature must have a positive numerator and a power-of-two denominator",
            ));
        }

        if self
            .metadata
            .tempo
            .as_ref()
            .is_some_and(|tempo| tempo.beats_per_minute == 0)
        {
            issues.push(ValidationIssue::new(
                "metadata.tempo.beats_per_minute",
                "tempo must be greater than zero",
            ));
        }

        for (name, value) in [
            ("chord_gutter", self.options.chord_gutter),
            ("measure_gutter", self.options.measure_gutter),
            ("group_gutter", self.options.group_gutter),
            ("row_gap", self.options.row_gap),
            ("heading_margin_before", self.options.heading_margin_before),
            ("heading_margin_after", self.options.heading_margin_after),
            ("heading_column_gap", self.options.heading_column_gap),
            ("section_margin", self.options.section_margin),
        ] {
            if value > 200 {
                issues.push(ValidationIssue::new(
                    format!("options.{name}"),
                    "spacing must be between 0 and 200",
                ));
            }
            if !(10..=200).contains(&self.options.scale_percent) {
                issues.push(ValidationIssue::new(
                    "options.scale_percent",
                    "scale must be between 10 and 200 percent",
                ));
            }
        }

        for (index, item) in self.page_svgs.iter().enumerate() {
            let path = format!("page_svgs[{index}]");
            validate_svg_source(&item.source, &path, &mut issues);
            if item.page == 0 {
                issues.push(ValidationIssue::new(&path, "page numbers start at one"));
            }
            if !(0.0..=100.0).contains(&item.x_percent)
                || !(0.0..=100.0).contains(&item.y_percent)
                || !(0.1..=100.0).contains(&item.width_percent)
                || !(0.1..=100.0).contains(&item.height_percent)
            {
                issues.push(ValidationIssue::new(
                    &path,
                    "page SVG positions must be 0–100% and sizes 0.1–100%",
                ));
            }
        }

        for (section_index, section) in self.sections.iter().enumerate() {
            let section_path = format!("sections[{section_index}]");
            if section.name.trim().is_empty() {
                issues.push(ValidationIssue::new(
                    format!("{section_path}.name"),
                    "section name cannot be empty",
                ));
            }
            if section.occurrence == Some(0) {
                issues.push(ValidationIssue::new(
                    format!("{section_path}.occurrence"),
                    "section occurrence numbers start at one",
                ));
            }
            validate_callout(
                &section.callout,
                format!("{section_path}.callout"),
                &mut issues,
            );

            let mut ending_open = false;
            for (measure_index, measure) in section.measures.iter().enumerate() {
                let measure_path = format!("{section_path}.measures[{measure_index}]");
                validate_callout(
                    &measure.callout,
                    format!("{measure_path}.callout"),
                    &mut issues,
                );
                if measure.repeat_count == 0 {
                    issues.push(ValidationIssue::new(
                        format!("{measure_path}.repeat_count"),
                        "repeat count must be at least one",
                    ));
                }
                let mut total = BeatDuration::ZERO;
                if !measure.ending_start.is_empty() {
                    if ending_open {
                        issues.push(ValidationIssue::new(
                            format!("{measure_path}.ending_start"),
                            "ending brackets cannot overlap",
                        ));
                    }
                    if measure.ending_start.contains(&0) {
                        issues.push(ValidationIssue::new(
                            format!("{measure_path}.ending_start"),
                            "ending numbers must be positive",
                        ));
                    }
                    ending_open = true;
                }
                if measure.ending_end {
                    if !ending_open {
                        issues.push(ValidationIssue::new(
                            format!("{measure_path}.ending_end"),
                            "ending has no matching start",
                        ));
                    }
                    ending_open = false;
                }

                for (chord_index, chord) in measure.chords.iter().enumerate() {
                    validate_callout(
                        &chord.callout,
                        format!("{measure_path}.chords[{chord_index}].callout"),
                        &mut issues,
                    );
                    if chord.duration.numerator == 0 || chord.duration.denominator == 0 {
                        issues.push(ValidationIssue::new(
                            format!("{measure_path}.chords[{chord_index}].duration"),
                            "chord duration must be a positive fraction",
                        ));
                        continue;
                    }
                    match total.checked_add(chord.duration) {
                        Some(sum) => total = sum,
                        None => {
                            issues.push(ValidationIssue::new(
                                format!("{measure_path}.chords[{chord_index}].duration"),
                                "total duration is too large to represent",
                            ));
                            break;
                        }
                    }
                }

                if let Some(capacity) = capacity {
                    match total.checked_cmp(capacity) {
                        Some(std::cmp::Ordering::Greater) => {
                            issues.push(ValidationIssue::new(
                                format!("{measure_path}.chords"),
                                "chord durations exceed the measure length",
                            ));
                        }
                        None => {
                            issues.push(ValidationIssue::new(
                                format!("{measure_path}.chords"),
                                "measure duration is too large to compare",
                            ));
                        }
                        _ => {}
                    }
                }
            }
            if ending_open {
                issues.push(ValidationIssue::new(
                    format!("{section_path}.measures"),
                    "ending bracket has no matching end",
                ));
            }
        }

        issues
    }

    pub fn add_section(&mut self) {
        let occurrence = self
            .sections
            .iter()
            .filter(|section| section.name == "Verse")
            .count()
            + 1;

        self.sections.push(Section {
            name: "Verse".to_owned(),
            abbreviation: Some("V".to_owned()),
            occurrence: Some(occurrence as u16),
            callout: None,
            measures: Vec::new(),
        });
    }

    pub fn add_measure(&mut self, section_index: usize) {
        let Some(section) = self.sections.get_mut(section_index) else {
            return;
        };
        let Some(duration) = self.metadata.time_signature.measure_capacity() else {
            return;
        };

        section.measures.push(Measure {
            chords: vec![ChordEvent {
                chord: ChordSymbol::Degree {
                    root: ScaleDegree::new(Degree::One, Accidental::Natural),
                    quality: ChordQuality::Major,
                    bass: None,
                },
                duration,
                callout: None,
                marking: ChordMarking::None,
            }],
            ..Measure::default()
        });
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ChartOptions {
    pub chord_display: ChordDisplay,
    pub section_dividers: bool,
    pub measure_barlines: bool,
    pub major_seventh: SymbolStyle,
    pub minor: SymbolStyle,
    pub augmented: SymbolStyle,
    pub diminished: SymbolStyle,
    pub chord_gutter: u16,
    pub measure_gutter: u16,
    pub group_gutter: u16,
    pub row_gap: u16,
    pub heading_margin_before: u16,
    pub heading_margin_after: u16,
    pub heading_column_gap: u16,
    pub heading_placement: HeadingPlacement,
    pub section_margin: u16,
    pub page_size: PageSize,
    pub allow_multiple_pages: bool,
    pub fit_to_page: bool,
    pub scale_percent: u16,
}

impl Default for ChartOptions {
    fn default() -> Self {
        Self {
            chord_display: ChordDisplay::Degrees,
            section_dividers: false,
            measure_barlines: false,
            major_seventh: SymbolStyle::Letters,
            minor: SymbolStyle::Symbols,
            augmented: SymbolStyle::Symbols,
            diminished: SymbolStyle::Letters,
            chord_gutter: 5,
            measure_gutter: 0,
            group_gutter: 36,
            row_gap: 20,
            heading_margin_before: 0,
            heading_margin_after: 0,
            heading_column_gap: 20,
            heading_placement: HeadingPlacement::Above,
            section_margin: 0,
            page_size: PageSize::Letter,
            allow_multiple_pages: false,
            fit_to_page: false,
            scale_percent: 100,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChordDisplay {
    #[default]
    Degrees,
    NoteNames,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PageSize {
    Letter,
    Legal,
    Tabloid,
    A4,
}

impl PageSize {
    pub fn inches(self) -> (f32, f32) {
        match self {
            Self::Letter => (8.5, 11.0),
            Self::Legal => (8.5, 14.0),
            Self::Tabloid => (11.0, 17.0),
            Self::A4 => (210.0 / 25.4, 297.0 / 25.4),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HeadingPlacement {
    Above,
    Left,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SymbolStyle {
    Letters,
    Symbols,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChartMetadata {
    pub title: String,
    pub composer: Option<String>,
    #[serde(default, deserialize_with = "deserialize_key")]
    pub preferred_key: MusicalKey,
    pub time_signature: TimeSignature,
    pub tempo: Option<Tempo>,
}

impl Default for ChartMetadata {
    fn default() -> Self {
        Self {
            title: "Untitled chart".to_owned(),
            composer: None,
            preferred_key: MusicalKey::default(),
            time_signature: TimeSignature {
                numerator: 4,
                denominator: 4,
            },
            tempo: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TimeSignature {
    pub numerator: u16,
    pub denominator: u16,
}

impl TimeSignature {
    pub fn measure_capacity(self) -> Option<BeatDuration> {
        if self.numerator == 0 || self.denominator == 0 || !self.denominator.is_power_of_two() {
            return None;
        }

        BeatDuration::new(u64::from(self.numerator) * 4, u64::from(self.denominator))
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Tempo {
    pub beats_per_minute: u16,
    pub beat_unit: NoteValue,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteValue {
    Whole,
    Half,
    Quarter,
    Eighth,
    Sixteenth,
    ThirtySecond,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MusicalKey {
    pub tonic: PitchClass,
    pub mode: KeyMode,
}

impl Default for MusicalKey {
    fn default() -> Self {
        Self {
            tonic: PitchClass {
                letter: Letter::C,
                accidental: Accidental::Natural,
            },
            mode: KeyMode::Major,
        }
    }
}

fn deserialize_key<'de, D>(deserializer: D) -> Result<MusicalKey, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<MusicalKey>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PitchClass {
    pub letter: Letter,
    pub accidental: Accidental,
}

impl PitchClass {
    fn relative_major(self) -> Self {
        let letters = [
            Letter::C,
            Letter::D,
            Letter::E,
            Letter::F,
            Letter::G,
            Letter::A,
            Letter::B,
        ];
        let pitches = [0_i8, 2, 4, 5, 7, 9, 11];
        let index = letters
            .iter()
            .position(|letter| *letter == self.letter)
            .expect("known letter");
        let accidental = match self.accidental {
            Accidental::Flat => -1,
            Accidental::Natural => 0,
            Accidental::Sharp => 1,
        };
        let target = (pitches[index] + accidental + 3).rem_euclid(12);
        let result_index = (index + 2) % letters.len();
        let difference = (target - pitches[result_index]).rem_euclid(12);
        let accidental = match difference {
            0 => Accidental::Natural,
            1 => Accidental::Sharp,
            11 => Accidental::Flat,
            _ => {
                let chromatic = match self.accidental {
                    Accidental::Flat => [
                        (Letter::C, Accidental::Natural),
                        (Letter::D, Accidental::Flat),
                        (Letter::D, Accidental::Natural),
                        (Letter::E, Accidental::Flat),
                        (Letter::E, Accidental::Natural),
                        (Letter::F, Accidental::Natural),
                        (Letter::G, Accidental::Flat),
                        (Letter::G, Accidental::Natural),
                        (Letter::A, Accidental::Flat),
                        (Letter::A, Accidental::Natural),
                        (Letter::B, Accidental::Flat),
                        (Letter::B, Accidental::Natural),
                    ],
                    _ => [
                        (Letter::C, Accidental::Natural),
                        (Letter::C, Accidental::Sharp),
                        (Letter::D, Accidental::Natural),
                        (Letter::D, Accidental::Sharp),
                        (Letter::E, Accidental::Natural),
                        (Letter::F, Accidental::Natural),
                        (Letter::F, Accidental::Sharp),
                        (Letter::G, Accidental::Natural),
                        (Letter::G, Accidental::Sharp),
                        (Letter::A, Accidental::Natural),
                        (Letter::A, Accidental::Sharp),
                        (Letter::B, Accidental::Natural),
                    ],
                };
                let (letter, accidental) = chromatic[target as usize];
                return Self { letter, accidental };
            }
        };
        Self {
            letter: letters[result_index],
            accidental,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Letter {
    A,
    B,
    C,
    D,
    E,
    F,
    G,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyMode {
    Major,
    Minor,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub name: String,
    pub abbreviation: Option<String>,
    pub occurrence: Option<u16>,
    #[serde(default)]
    pub callout: Option<Callout>,
    pub measures: Vec<Measure>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Measure {
    pub chords: Vec<ChordEvent>,
    #[serde(default)]
    pub open_repeat: bool,
    #[serde(default)]
    pub close_repeat: bool,
    #[serde(default = "one_repeat")]
    pub repeat_count: u16,
    #[serde(default)]
    pub coda: bool,
    #[serde(default)]
    pub ending_start: Vec<u16>,
    #[serde(default)]
    pub ending_end: bool,
    #[serde(default)]
    pub line_break_before: bool,
    #[serde(default)]
    pub callout: Option<Callout>,
}

fn one_repeat() -> u16 {
    1
}

impl Default for Measure {
    fn default() -> Self {
        Self {
            chords: Vec::new(),
            open_repeat: false,
            close_repeat: false,
            repeat_count: 1,
            coda: false,
            ending_start: Vec::new(),
            ending_end: false,
            line_break_before: false,
            callout: None,
        }
    }
}

impl Measure {
    pub fn duration_status(&self, time_signature: TimeSignature) -> Option<std::cmp::Ordering> {
        let capacity = time_signature.measure_capacity()?;
        let total = self
            .chords
            .iter()
            .try_fold(BeatDuration::ZERO, |total, chord| {
                if chord.duration.numerator == 0 || chord.duration.denominator == 0 {
                    return None;
                }
                total.checked_add(chord.duration)
            })?;
        total.checked_cmp(capacity)
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChordEvent {
    pub chord: ChordSymbol,
    pub duration: BeatDuration,
    #[serde(default)]
    pub callout: Option<Callout>,
    #[serde(default)]
    pub marking: ChordMarking,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChordMarking {
    #[default]
    None,
    Choke,
    Push,
    Hold,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Callout {
    pub text: String,
    pub placement: CalloutPlacement,
    pub boxed: bool,
    #[serde(default)]
    pub svg: Option<CalloutSvg>,
    #[serde(default)]
    pub svg_enabled: bool,
    #[serde(default)]
    pub x_offset: i16,
    #[serde(default)]
    pub y_offset: i16,
}

impl Default for Callout {
    fn default() -> Self {
        Self {
            text: String::new(),
            placement: CalloutPlacement::Above,
            boxed: true,
            svg: None,
            svg_enabled: false,
            x_offset: 0,
            y_offset: 0,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CalloutSvg {
    pub source: String,
    pub width: u16,
    pub height: u16,
}

impl Default for CalloutSvg {
    fn default() -> Self {
        Self {
            source: String::new(),
            width: 80,
            height: 40,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PageSvg {
    pub source: String,
    pub page: u16,
    pub x_percent: f32,
    pub y_percent: f32,
    pub width_percent: f32,
    pub height_percent: f32,
}

impl Default for PageSvg {
    fn default() -> Self {
        Self {
            source: String::new(),
            page: 1,
            x_percent: 10.0,
            y_percent: 10.0,
            width_percent: 10.0,
            height_percent: 10.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CalloutPlacement {
    Above,
    Below,
}

fn validate_callout(callout: &Option<Callout>, path: String, issues: &mut Vec<ValidationIssue>) {
    if let Some(callout) = callout {
        if callout.svg_enabled {
            let Some(svg) = &callout.svg else {
                issues.push(ValidationIssue::new(path, "SVG callout is missing its content"));
                return;
            };
            validate_svg_source(&svg.source, &path, issues);
            if !(1..=1000).contains(&svg.width) || !(1..=1000).contains(&svg.height) {
                issues.push(ValidationIssue::new(
                    &path,
                    "SVG size must be between 1 and 1000 units",
                ));
            }
        } else if callout.text.trim().is_empty() {
            issues.push(ValidationIssue::new(path, "callout text cannot be empty"));
        }
    }
}

fn validate_svg_source(source: &str, path: &str, issues: &mut Vec<ValidationIssue>) {
    if let Err(error) = crate::svg::snippet(source) {
        issues.push(ValidationIssue::new(path, error));
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ChordSymbol {
    Degree {
        root: ScaleDegree,
        quality: ChordQuality,
        bass: Option<ScaleDegree>,
    },
    NoChord,
}

impl ChordSymbol {
    pub fn to_nashville_text(&self) -> String {
        self.to_nashville_text_with_options(&ChartOptions::default())
    }

    pub fn to_nashville_text_with_options(&self, options: &ChartOptions) -> String {
        self.format_with(options, |degree| degree.to_string())
    }

    pub fn to_display_text(&self, options: &ChartOptions, key: &MusicalKey) -> String {
        self.format_with(options, |degree| match options.chord_display {
            ChordDisplay::Degrees => degree.to_string(),
            ChordDisplay::NoteNames => degree.note_name(key),
        })
    }

    fn format_with(
        &self,
        options: &ChartOptions,
        format_degree: impl Fn(&ScaleDegree) -> String,
    ) -> String {
        match self {
            Self::NoChord => "N.C.".to_owned(),
            Self::Degree {
                root,
                quality,
                bass,
            } => {
                let mut text = format_degree(root);
                text.push_str(quality.suffix(options));
                if let Some(bass) = bass {
                    text.push('/');
                    text.push_str(&format_degree(bass));
                }
                text
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChordQuality {
    Major,
    Minor,
    Diminished,
    Diminished7,
    HalfDiminished7,
    Augmented,
    Dominant7,
    Dominant7Sus4,
    Major7,
    Minor7,
    Sus2,
    Sus4,
    Add2,
    Add4,
    Add6,
    Add9,
    Six,
    Minor6,
    SixeAddNine,
    Nine,
    Minor9,
    Major9,
    SevenSharp9,
    SevenFlat9,
    Eleventh,
    Minor11th,
    Thirteenth,
    Minor13th,
    Power,
}

impl ChordQuality {
    pub(crate) fn suffix(self, options: &ChartOptions) -> &'static str {
        match self {
            Self::Major => "",
            Self::Minor => {
                if options.minor == SymbolStyle::Letters {
                    "m"
                } else {
                    "-"
                }
            }
            Self::Diminished => {
                if options.diminished == SymbolStyle::Letters {
                    "dim"
                } else {
                    "°"
                }
            }
            Self::Diminished7 => {
                if options.diminished == SymbolStyle::Letters {
                    "dim7"
                } else {
                    "°7"
                }
            }
            Self::HalfDiminished7 => {
                if options.diminished == SymbolStyle::Letters {
                    "m7b5"
                } else {
                    "ø7"
                }
            }
            Self::Augmented => {
                if options.augmented == SymbolStyle::Letters {
                    "aug"
                } else {
                    "+"
                }
            }
            Self::Dominant7 => "7",
            Self::Dominant7Sus4 => "7sus4",
            Self::Major7 => {
                if options.major_seventh == SymbolStyle::Letters {
                    "maj7"
                } else {
                    "Δ7"
                }
            }
            Self::Minor7 => {
                if options.minor == SymbolStyle::Letters {
                    "m7"
                } else {
                    "-7"
                }
            }
            Self::Sus2 => "sus2",
            Self::Sus4 => "sus4",
            Self::Add2 => "add2",
            Self::Add4 => "add4",
            Self::Add6 => "add6",
            Self::Add9 => "add9",
            Self::Six => "6",
            
            Self::Major9 => {
                if options.major_seventh == SymbolStyle::Letters {
                    "maj9"
                } else {
                    "Δ9"
                }
            }




            Self::Minor6 => {
                if options.minor == SymbolStyle::Letters {
                    "m6"
                } else {
                    "-6"
                }
            }
            Self::SixeAddNine => "6/9",
            Self::Nine => "9",
            Self::Minor9 => {
                if options.minor == SymbolStyle::Letters {
                    "m9"
                } else {
                    "-9"
                }
            }

            Self::SevenSharp9 => "7#9",
            Self::SevenFlat9 =>  "7b9",

            Self::Eleventh => "11",
            Self::Minor11th => {
                if options.minor == SymbolStyle::Letters {
                    "m11"
                } else {
                    "-11"
                }
            }
            Self::Thirteenth => "13",
            Self::Minor13th => {
                if options.minor == SymbolStyle::Letters {
                    "m13"
                } else {
                    "-13"
                }
            }
            Self::Power => "5",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScaleDegree {
    pub degree: Degree,
    pub accidental: Accidental,
}

impl ScaleDegree {
    pub const fn new(degree: Degree, accidental: Accidental) -> Self {
        Self { degree, accidental }
    }

    pub(crate) fn note_components(self, key: &MusicalKey) -> (Letter, i8) {
        let letters = [
            Letter::C,
            Letter::D,
            Letter::E,
            Letter::F,
            Letter::G,
            Letter::A,
            Letter::B,
        ];
        let pitches = [0_i8, 2, 4, 5, 7, 9, 11];
        let intervals = match key.mode {
            KeyMode::Major => [0_i8, 2, 4, 5, 7, 9, 11],
            KeyMode::Minor => [0_i8, 2, 3, 5, 7, 8, 10],
        };
        let tonic = letters
            .iter()
            .position(|letter| *letter == key.tonic.letter)
            .expect("known letter");
        let degree = match self.degree {
            Degree::One => 0,
            Degree::Two => 1,
            Degree::Three => 2,
            Degree::Four => 3,
            Degree::Five => 4,
            Degree::Six => 5,
            Degree::Seven => 6,
        };
        let offset = |accidental| match accidental {
            Accidental::Flat => -1,
            Accidental::Natural => 0,
            Accidental::Sharp => 1,
        };
        let index = (tonic + degree) % letters.len();
        let pitch = pitches[tonic]
            + offset(key.tonic.accidental)
            + intervals[degree]
            + offset(self.accidental);
        let alteration = (pitch - pitches[index] + 6).rem_euclid(12) - 6;
        (letters[index], alteration)
    }

    pub fn note_name(self, key: &MusicalKey) -> String {
        let (letter, alteration) = self.note_components(key);
        let accidental = if alteration < 0 { "b" } else { "#" };
        format!(
            "{letter:?}{}",
            accidental.repeat(usize::from(alteration.unsigned_abs()))
        )
    }
}

impl std::fmt::Display for ScaleDegree {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.accidental {
            Accidental::Flat => formatter.write_str("b")?,
            Accidental::Natural => {}
            Accidental::Sharp => formatter.write_str("#")?,
        }

        formatter.write_str(match self.degree {
            Degree::One => "1",
            Degree::Two => "2",
            Degree::Three => "3",
            Degree::Four => "4",
            Degree::Five => "5",
            Degree::Six => "6",
            Degree::Seven => "7",
        })
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Degree {
    One,
    Two,
    Three,
    Four,
    Five,
    Six,
    Seven,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Accidental {
    Natural,
    Sharp,
    Flat,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BeatDuration {
    pub numerator: u64,
    pub denominator: u64,
}

impl BeatDuration {
    const ZERO: Self = Self {
        numerator: 0,
        denominator: 1,
    };

    pub fn new(numerator: u64, denominator: u64) -> Option<Self> {
        if numerator == 0 || denominator == 0 {
            return None;
        }

        let divisor = gcd(numerator, denominator);
        Some(Self {
            numerator: numerator / divisor,
            denominator: denominator / divisor,
        })
    }

    fn checked_add(self, other: Self) -> Option<Self> {
        if self.denominator == 0 || other.denominator == 0 {
            return None;
        }

        let common_divisor = gcd(self.denominator, other.denominator);
        let left_multiplier = other.denominator / common_divisor;
        let right_multiplier = self.denominator / common_divisor;
        let numerator = self
            .numerator
            .checked_mul(left_multiplier)?
            .checked_add(other.numerator.checked_mul(right_multiplier)?)?;
        let denominator = self.denominator.checked_mul(left_multiplier)?;
        let divisor = gcd(numerator, denominator);

        Some(Self {
            numerator: numerator / divisor,
            denominator: denominator / divisor,
        })
    }

    fn checked_cmp(self, other: Self) -> Option<std::cmp::Ordering> {
        Some(
            self.numerator
                .checked_mul(other.denominator)?
                .cmp(&other.numerator.checked_mul(self.denominator)?),
        )
    }
}

fn gcd(mut left: u64, mut right: u64) -> u64 {
    while right != 0 {
        let remainder = left % right;
        left = right;
        right = remainder;
    }
    left.max(1)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationIssue {
    pub path: String,
    pub message: String,
}

impl ValidationIssue {
    fn new(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            message: message.into(),
        }
    }
}

#[derive(Debug)]
pub enum ChartFileError {
    Json(serde_json::Error),
    Validation(Vec<ValidationIssue>),
}

impl std::fmt::Display for ChartFileError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json(error) => write!(formatter, "invalid chart JSON: {error}"),
            Self::Validation(issues) => {
                write!(formatter, "chart validation failed")?;
                for issue in issues {
                    write!(formatter, "; {}: {}", issue.path, issue.message)?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for ChartFileError {}

impl From<serde_json::Error> for ChartFileError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_chart_round_trips_as_versioned_json() {
        let chart = ChartDocument::default();
        let json = chart.to_json().unwrap();
        let restored = ChartDocument::from_json(&json).unwrap();

        assert_eq!(restored, chart);
        assert!(json.contains(&format!(r#""schema_version": {CURRENT_SCHEMA_VERSION}"#)));
    }

    #[test]
    fn version_eight_defaults_row_gap_and_new_value_round_trips() {
        let mut old = serde_json::to_value(ChartDocument::default()).unwrap();
        old["schema_version"] = serde_json::json!(8);
        old["options"].as_object_mut().unwrap().remove("row_gap");
        let mut chart = ChartDocument::from_json(&old.to_string()).unwrap();
        assert_eq!(chart.options.row_gap, ChartOptions::default().row_gap);
        chart.options.row_gap = 0;
        assert_eq!(
            ChartDocument::from_json(&chart.to_json().unwrap()).unwrap(),
            chart
        );
        chart.options.row_gap = 201;
        assert!(
            chart
                .validate()
                .iter()
                .any(|issue| issue.path == "options.row_gap")
        );
    }

    #[test]
    fn new_seventh_qualities_round_trip_and_version_six_migrates() {
        let mut old = serde_json::to_value(ChartDocument::default()).unwrap();
        old["schema_version"] = serde_json::json!(6);
        assert_eq!(
            ChartDocument::from_json(&old.to_string()).unwrap(),
            ChartDocument::default()
        );
        for quality in [ChordQuality::Diminished7, ChordQuality::HalfDiminished7] {
            let mut chart = ChartDocument::default();
            if let ChordSymbol::Degree { quality: value, .. } =
                &mut chart.sections[0].measures[0].chords[0].chord
            {
                *value = quality;
            }
            assert_eq!(
                ChartDocument::from_json(&chart.to_json().unwrap()).unwrap(),
                chart
            );
        }
    }

    #[test]
    fn chord_markings_and_barlines_round_trip_and_version_five_defaults() {
        let mut old = serde_json::to_value(ChartDocument::default()).unwrap();
        old["schema_version"] = serde_json::json!(5);
        old["options"]
            .as_object_mut()
            .unwrap()
            .remove("measure_barlines");
        for measure in old["sections"][0]["measures"].as_array_mut().unwrap() {
            for chord in measure["chords"].as_array_mut().unwrap() {
                chord.as_object_mut().unwrap().remove("marking");
            }
        }
        let mut chart = ChartDocument::from_json(&old.to_string()).unwrap();
        assert_eq!(chart, ChartDocument::default());
        chart.options.measure_barlines = true;
        for marking in [
            ChordMarking::None,
            ChordMarking::Choke,
            ChordMarking::Push,
            ChordMarking::Hold,
        ] {
            chart.sections[0].measures[0].chords[0].marking = marking;
            assert_eq!(
                ChartDocument::from_json(&chart.to_json().unwrap()).unwrap(),
                chart
            );
        }
        let mut invalid = serde_json::to_value(&chart).unwrap();
        invalid["sections"][0]["measures"][0]["chords"][0]["marking"] =
            serde_json::json!("unknown");
        assert!(ChartDocument::from_json(&invalid.to_string()).is_err());
    }

    #[test]
    fn rejects_measure_that_exceeds_its_time_signature() {
        let mut chart = ChartDocument::default();
        let measure = &mut chart.sections[0].measures[0];
        measure.chords[0].duration = BeatDuration::new(3, 1).unwrap();
        measure.chords.push(ChordEvent {
            chord: ChordSymbol::NoChord,
            duration: BeatDuration::new(2, 1).unwrap(),
            callout: None,
            marking: ChordMarking::None,
        });

        assert!(
            chart
                .validate()
                .iter()
                .any(|issue| issue.message == "chord durations exceed the measure length")
        );
    }

    #[test]
    fn adds_triplet_durations_without_rounding() {
        let duration = BeatDuration::new(1, 3).unwrap();
        let total = duration
            .checked_add(duration)
            .unwrap()
            .checked_add(duration)
            .unwrap();

        assert_eq!(total, BeatDuration::new(1, 1).unwrap());
    }

    #[test]
    fn measure_status_compares_exact_durations_including_triplets() {
        let mut measure = ChartDocument::default()
            .sections
            .remove(0)
            .measures
            .remove(0);
        let signature = TimeSignature {
            numerator: 4,
            denominator: 4,
        };
        measure.chords[0].duration = BeatDuration::new(1, 3).unwrap();
        let third = measure.chords[0].clone();
        for _ in 0..10 {
            measure.chords.push(third.clone());
        }
        assert_eq!(
            measure.duration_status(signature),
            Some(std::cmp::Ordering::Less)
        );
        measure.chords.push(third.clone());
        assert_eq!(
            measure.duration_status(signature),
            Some(std::cmp::Ordering::Equal)
        );
        measure.chords.push(third);
        assert_eq!(
            measure.duration_status(signature),
            Some(std::cmp::Ordering::Greater)
        );
    }

    #[test]
    fn measure_status_handles_other_time_signatures_empty_and_invalid_data() {
        let mut measure = ChartDocument::default()
            .sections
            .remove(0)
            .measures
            .remove(0);
        let signature = TimeSignature {
            numerator: 6,
            denominator: 8,
        };
        measure.chords[0].duration = BeatDuration::new(3, 1).unwrap();
        assert_eq!(
            measure.duration_status(signature),
            Some(std::cmp::Ordering::Equal)
        );
        measure.chords.clear();
        assert_eq!(
            measure.duration_status(signature),
            Some(std::cmp::Ordering::Less)
        );
        measure.chords.push(ChordEvent {
            chord: ChordSymbol::NoChord,
            duration: BeatDuration {
                numerator: 1,
                denominator: 0,
            },
            callout: None,
            marking: ChordMarking::None,
        });
        assert_eq!(measure.duration_status(signature), None);
        assert_eq!(
            measure.duration_status(TimeSignature {
                numerator: 0,
                denominator: 4
            }),
            None
        );
    }

    #[test]
    fn from_json_returns_validation_errors_instead_of_accepting_invalid_data() {
        let mut value = serde_json::to_value(ChartDocument::default()).unwrap();
        value["metadata"]["time_signature"]["denominator"] = serde_json::json!(3);

        let error = ChartDocument::from_json(&value.to_string()).unwrap_err();
        assert!(matches!(error, ChartFileError::Validation(_)));
    }

    #[test]
    fn rejects_unknown_chord_data_instead_of_discarding_it() {
        let mut value = serde_json::to_value(ChartDocument::default()).unwrap();
        value["sections"][0]["measures"][0]["chords"][0]["chord"]["new_notation"] =
            serde_json::json!(true);

        assert!(matches!(
            ChartDocument::from_json(&value.to_string()),
            Err(ChartFileError::Json(_))
        ));
    }

    #[test]
    fn formats_number_chords_and_slash_bass() {
        let chord = ChordSymbol::Degree {
            root: ScaleDegree::new(Degree::Six, Accidental::Natural),
            quality: ChordQuality::Minor,
            bass: Some(ScaleDegree::new(Degree::Three, Accidental::Flat)),
        };

        assert_eq!(chord.to_nashville_text(), "6-/b3");
    }

    #[test]
    fn note_names_follow_key_spelling_and_degree_accidentals() {
        for (letter, key_accidental, degree, accidental, expected) in [
            (
                Letter::C,
                Accidental::Natural,
                Degree::Seven,
                Accidental::Natural,
                "B",
            ),
            (
                Letter::C,
                Accidental::Natural,
                Degree::Seven,
                Accidental::Flat,
                "Bb",
            ),
            (
                Letter::C,
                Accidental::Natural,
                Degree::Four,
                Accidental::Sharp,
                "F#",
            ),
            (
                Letter::G,
                Accidental::Natural,
                Degree::Seven,
                Accidental::Natural,
                "F#",
            ),
            (
                Letter::B,
                Accidental::Flat,
                Degree::Three,
                Accidental::Natural,
                "D",
            ),
            (
                Letter::B,
                Accidental::Flat,
                Degree::Three,
                Accidental::Flat,
                "Db",
            ),
            (
                Letter::B,
                Accidental::Flat,
                Degree::Four,
                Accidental::Sharp,
                "E",
            ),
            (
                Letter::F,
                Accidental::Sharp,
                Degree::Seven,
                Accidental::Sharp,
                "E##",
            ),
            (
                Letter::C,
                Accidental::Flat,
                Degree::Four,
                Accidental::Flat,
                "Fbb",
            ),
            (
                Letter::E,
                Accidental::Sharp,
                Degree::Three,
                Accidental::Sharp,
                "G###",
            ),
        ] {
            let key = MusicalKey {
                tonic: PitchClass {
                    letter,
                    accidental: key_accidental,
                },
                mode: KeyMode::Major,
            };
            assert_eq!(
                ScaleDegree::new(degree, accidental).note_name(&key),
                expected
            );
        }

        let chord = ChordSymbol::Degree {
            root: ScaleDegree::new(Degree::Four, Accidental::Sharp),
            quality: ChordQuality::Minor7,
            bass: Some(ScaleDegree::new(Degree::Seven, Accidental::Flat)),
        };
        let options = ChartOptions {
            chord_display: ChordDisplay::NoteNames,
            ..ChartOptions::default()
        };
        assert_eq!(
            chord.to_display_text(&options, &MusicalKey::default()),
            "F#-7/Bb"
        );
        assert_eq!(
            ChordSymbol::NoChord.to_display_text(&options, &MusicalKey::default()),
            "N.C."
        );
        assert_eq!(chord.to_nashville_text_with_options(&options), "#4-7/b7");
    }

    #[test]
    fn keyless_older_charts_default_to_c_and_number_display() {
        for omit_key in [false, true] {
            let mut json = serde_json::to_value(ChartDocument::default()).unwrap();
            json["schema_version"] = serde_json::json!(7);
            json["options"]
                .as_object_mut()
                .unwrap()
                .remove("chord_display");
            if omit_key {
                json["metadata"]
                    .as_object_mut()
                    .unwrap()
                    .remove("preferred_key");
            } else {
                json["metadata"]["preferred_key"] = serde_json::Value::Null;
            }
            let chart = ChartDocument::from_json(&json.to_string()).unwrap();
            assert_eq!(chart, ChartDocument::default());
        }
        let mut chart = ChartDocument::default();
        chart.options.chord_display = ChordDisplay::NoteNames;
        chart.metadata.preferred_key.tonic.accidental = Accidental::Sharp;
        assert_eq!(
            ChartDocument::from_json(&chart.to_json().unwrap()).unwrap(),
            chart
        );
    }

    #[test]
    fn legacy_minor_keys_convert_to_relative_major_without_changing_chords() {
        for (letter, accidental, expected_letter, expected_accidental) in [
            (
                Letter::A,
                Accidental::Natural,
                Letter::C,
                Accidental::Natural,
            ),
            (Letter::B, Accidental::Flat, Letter::D, Accidental::Flat),
            (Letter::G, Accidental::Sharp, Letter::B, Accidental::Natural),
            (Letter::C, Accidental::Flat, Letter::D, Accidental::Natural),
        ] {
            let mut original = ChartDocument {
                schema_version: 1,
                ..ChartDocument::default()
            };
            original.metadata.preferred_key = MusicalKey {
                tonic: PitchClass { letter, accidental },
                mode: KeyMode::Minor,
            };
            let mut json = serde_json::to_value(&original).unwrap();
            json.as_object_mut().unwrap().remove("options");
            let measure = json["sections"][0]["measures"][0].as_object_mut().unwrap();
            for name in [
                "open_repeat",
                "close_repeat",
                "coda",
                "ending_start",
                "ending_end",
            ] {
                measure.remove(name);
            }
            let upgraded = ChartDocument::from_json(&json.to_string()).unwrap();
            assert_eq!(upgraded.schema_version, CURRENT_SCHEMA_VERSION);
            assert_eq!(
                upgraded.metadata.preferred_key,
                MusicalKey {
                    tonic: PitchClass {
                        letter: expected_letter,
                        accidental: expected_accidental
                    },
                    mode: KeyMode::Major,
                }
            );
            assert_eq!(upgraded.sections, original.sections);
            assert_eq!(upgraded.options, ChartOptions::default());
        }
    }

    #[test]
    fn chart_options_and_multi_measure_endings_round_trip() {
        let mut chart = ChartDocument::default();
        chart.options.section_dividers = true;
        chart.options.minor = SymbolStyle::Letters;
        chart.sections[0].measures[0].open_repeat = true;
        chart.sections[0].measures[0].coda = true;
        chart.sections[0].measures[0].ending_start = vec![1, 3];
        chart.sections[0].measures[2].ending_end = true;
        chart.sections[0].measures[3].close_repeat = true;
        assert!(chart.validate().is_empty());
        assert_eq!(
            ChartDocument::from_json(&chart.to_json().unwrap()).unwrap(),
            chart
        );
        chart.sections[0].measures[2].ending_end = false;
        assert!(
            chart
                .validate()
                .iter()
                .any(|issue| issue.message.contains("no matching end"))
        );
    }

    #[test]
    fn version_two_defaults_new_options_and_repeat_count() {
        let mut value = serde_json::to_value(ChartDocument::default()).unwrap();
        value["schema_version"] = serde_json::json!(2);
        for field in [
            "chord_gutter",
            "measure_gutter",
            "group_gutter",
            "heading_margin_before",
            "heading_margin_after",
            "heading_column_gap",
            "heading_placement",
        ] {
            value["options"].as_object_mut().unwrap().remove(field);
        }

        value["sections"][0]["measures"][0]
            .as_object_mut()
            .unwrap()
            .remove("repeat_count");
        let restored = ChartDocument::from_json(&value.to_string()).unwrap();
        assert_eq!(restored, ChartDocument::default());
        assert_eq!(
            ChartDocument::from_json(&restored.to_json().unwrap()).unwrap(),
            restored
        );
    }

    #[test]
    fn version_ten_migrates_repeat_counts_from_additional_to_total_plays() {
        let mut value = serde_json::to_value(ChartDocument::default()).unwrap();
        value["schema_version"] = serde_json::json!(10);
        value["sections"][0]["measures"][0]["close_repeat"] = serde_json::json!(true);
        value["sections"][0]["measures"][0]["repeat_count"] = serde_json::json!(2);
        let restored = ChartDocument::from_json(&value.to_string()).unwrap();
        assert_eq!(restored.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(restored.sections[0].measures[0].repeat_count, 3);
    }

    #[test]
    fn version_ten_rejects_repeat_counts_that_cannot_be_migrated() {
        let mut value = serde_json::to_value(ChartDocument::default()).unwrap();
        value["schema_version"] = serde_json::json!(10);
        value["sections"][0]["measures"][0]["close_repeat"] = serde_json::json!(true);
        value["sections"][0]["measures"][0]["repeat_count"] = serde_json::json!(u16::MAX);
        let error = ChartDocument::from_json(&value.to_string()).unwrap_err();
        assert!(error.to_string().contains("cannot migrate"));
    }

    #[test]
    fn rejects_invalid_spacing_and_repeat_counts() {
        let mut chart = ChartDocument::default();
        chart.options.group_gutter = 201;
        chart.sections[0].measures[0].repeat_count = 0;
        let issues = chart.validate();
        assert!(
            issues
                .iter()
                .any(|issue| issue.path == "options.group_gutter")
        );
        assert!(
            issues
                .iter()
                .any(|issue| issue.path.ends_with("repeat_count"))
        );
    }

    #[test]
    fn version_three_migrates_with_page_defaults_and_line_breaks_round_trip() {
        let mut value = serde_json::to_value(ChartDocument::default()).unwrap();
        value["schema_version"] = serde_json::json!(3);
        for field in [
            "section_margin",
            "page_size",
            "allow_multiple_pages",
            "fit_to_page",
            "scale_percent",
        ] {
            value["options"].as_object_mut().unwrap().remove(field);
        }
        value["sections"][0]["measures"][0]
            .as_object_mut()
            .unwrap()
            .remove("line_break_before");
        let mut chart = ChartDocument::from_json(&value.to_string()).unwrap();
        assert_eq!(chart, ChartDocument::default());
        chart.options.page_size = PageSize::Legal;
        chart.options.section_margin = 30;
        chart.options.allow_multiple_pages = true;
        chart.options.scale_percent = 75;
        chart.sections[0].measures[1].line_break_before = true;
        assert_eq!(
            ChartDocument::from_json(&chart.to_json().unwrap()).unwrap(),
            chart
        );
        chart.options.scale_percent = 0;
        assert!(
            chart
                .validate()
                .iter()
                .any(|issue| issue.path == "options.scale_percent")
        );
    }

    #[test]
    fn callouts_round_trip_and_version_four_migrates() {
        let mut old = serde_json::to_value(ChartDocument::default()).unwrap();
        old["schema_version"] = serde_json::json!(4);
        old["sections"][0]
            .as_object_mut()
            .unwrap()
            .remove("callout");
        old["sections"][0]["measures"][0]
            .as_object_mut()
            .unwrap()
            .remove("callout");
        old["sections"][0]["measures"][0]["chords"][0]
            .as_object_mut()
            .unwrap()
            .remove("callout");
        let mut chart = ChartDocument::from_json(&old.to_string()).unwrap();
        assert_eq!(chart, ChartDocument::default());
        let callout = Callout {
            text: "Play softly\nthen build".to_owned(),
            placement: CalloutPlacement::Below,
            boxed: false,
            ..Callout::default()
        };
        chart.sections[0].callout = Some(callout.clone());
        chart.sections[0].measures[0].callout = Some(callout.clone());
        chart.sections[0].measures[0].chords[0].callout = Some(callout);
        assert_eq!(
            ChartDocument::from_json(&chart.to_json().unwrap()).unwrap(),
            chart
        );
        chart.sections[0].measures[0].chords[0]
            .callout
            .as_mut()
            .unwrap()
            .text = " \n ".to_owned();
        assert!(
            chart
                .validate()
                .iter()
                .any(|issue| issue.path.ends_with("chords[0].callout"))
        );
    }

    #[test]
    fn svg_items_round_trip_migrate_and_validate() {
        let mut old = serde_json::to_value(ChartDocument::default()).unwrap();
        old["schema_version"] = 9.into();
        old.as_object_mut().unwrap().remove("page_svgs");
        old["sections"][0]["callout"] = serde_json::json!({
            "text": "cue", "placement": "above", "boxed": true
        });
        let mut chart = ChartDocument::from_json(&old.to_string()).unwrap();
        assert_eq!(chart.sections[0].callout.as_ref().unwrap().x_offset, 0);
        chart.sections[0].callout = Some(Callout {
            svg: Some(CalloutSvg {
                source: "<path d=\"M0 0 L100 100\"/>".into(),
                ..CalloutSvg::default()
            }),
            svg_enabled: true,
            x_offset: -12,
            y_offset: 7,
            ..Callout::default()
        });
        chart.page_svgs.push(PageSvg {
            source: "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\"><circle cx=\"5\" cy=\"5\" r=\"5\"/></svg>".into(),
            x_percent: 12.5,
            ..PageSvg::default()
        });
        assert!(chart.validate().is_empty());
        assert_eq!(
            ChartDocument::from_json(&chart.to_json().unwrap()).unwrap(),
            chart
        );
        chart.page_svgs[0].source = "<path".into();
        chart.sections[0]
            .callout
            .as_mut()
            .unwrap()
            .svg
            .as_mut()
            .unwrap()
            .width = 0;
        let issues = chart.validate();
        assert!(issues.iter().any(|issue| issue.path == "page_svgs[0]"));
        assert!(
            issues
                .iter()
                .any(|issue| issue.path == "sections[0].callout")
        );
        chart.page_svgs[0].source =
            "<image href=\"file:///secret.png\" width=\"10\" height=\"10\"/>".into();
        assert!(
            chart
                .validate()
                .iter()
                .any(|issue| issue.message.contains("cannot reference images"))
        );
    }
    #[test]
    fn chord_qualities_follow_individual_naming_options() {
        let options = ChartOptions {
            major_seventh: SymbolStyle::Symbols,
            minor: SymbolStyle::Letters,
            augmented: SymbolStyle::Letters,
            diminished: SymbolStyle::Symbols,
            ..ChartOptions::default()
        };
        for (quality, expected) in [
            (ChordQuality::Major7, "1Δ7"),
            (ChordQuality::Minor, "1m"),
            (ChordQuality::Minor7, "1m7"),
            (ChordQuality::Augmented, "1aug"),
            (ChordQuality::Diminished, "1°"),
            (ChordQuality::Diminished7, "1°7"),
            (ChordQuality::HalfDiminished7, "1ø7"),
        ] {
            let chord = ChordSymbol::Degree {
                root: ScaleDegree::new(Degree::One, Accidental::Natural),
                quality,
                bass: None,
            };
            assert_eq!(chord.to_nashville_text_with_options(&options), expected);
        }
        let letters = ChartOptions {
            diminished: SymbolStyle::Letters,
            ..options
        };
        for (quality, expected) in [
            (ChordQuality::Diminished7, "1dim7"),
            (ChordQuality::HalfDiminished7, "1m7b5"),
        ] {
            let chord = ChordSymbol::Degree {
                root: ScaleDegree::new(Degree::One, Accidental::Natural),
                quality,
                bass: None,
            };
            assert_eq!(chord.to_nashville_text_with_options(&letters), expected);
        }
    }
}
