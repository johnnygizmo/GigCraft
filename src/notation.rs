use crate::model::{
    Accidental, BeatDuration, ChartOptions, ChordDisplay, ChordEvent, ChordMarking, ChordQuality,
    ChordSymbol, MusicalKey, ScaleDegree, SymbolStyle,
};

pub(crate) fn marking_glyph(marking: ChordMarking) -> Option<char> {
    match marking {
        ChordMarking::Choke => Some('\u{e4c4}'),
        ChordMarking::Push => Some('\u{e53e}'),
        ChordMarking::None | ChordMarking::Hold => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChordPartKind {
    Normal,
    Quality,
    LargeQuality,
    MusicQuality,
    Accidental,
}

pub(crate) const DIMINISHED_GLYPH: char = '\u{e870}';
pub(crate) const HALF_DIMINISHED_GLYPH: char = '\u{e871}';
pub(crate) const LARGE_QUALITY_SIZE: f32 = 17.0;
pub(crate) const MINOR_SIGN_THICKNESS: f32 = 2.0;
pub(crate) const MUSIC_QUALITY_HEIGHT: f32 = 8.0;
pub(crate) const AUGMENTATION_DOT_GAP_EM: f32 = 0.3;

pub(crate) fn accidental_glyph(accidental: Accidental) -> Option<char> {
    match accidental {
        Accidental::Flat => Some('\u{e260}'),
        Accidental::Sharp => Some('\u{e262}'),
        Accidental::Natural => None,
    }
}

pub(crate) fn chord_parts(
    chord: &ChordSymbol,
    options: &ChartOptions,
    key: &MusicalKey,
) -> Vec<(String, ChordPartKind)> {
    let mut parts = Vec::new();
    match chord {
        ChordSymbol::NoChord => parts.push(("N.C.".to_owned(), ChordPartKind::Normal)),
        ChordSymbol::Degree {
            root,
            quality,
            bass,
        } => {
            add_degree(&mut parts, *root, options.chord_display, key);
            let suffix = quality.suffix(options);
            if options.diminished == SymbolStyle::Symbols
                && matches!(
                    quality,
                    ChordQuality::Diminished
                        | ChordQuality::Diminished7
                        | ChordQuality::HalfDiminished7
                )
            {
                let glyph = if *quality == ChordQuality::HalfDiminished7 {
                    HALF_DIMINISHED_GLYPH
                } else {
                    DIMINISHED_GLYPH
                };
                parts.push((glyph.to_string(), ChordPartKind::MusicQuality));
                
                if *quality != ChordQuality::Diminished {
                    parts.push(("7".to_owned(), ChordPartKind::Quality));
                }
            } else if let Some(rest) = suffix.strip_prefix(['-', '+']) {
                parts.push((suffix[..1].to_owned(), ChordPartKind::LargeQuality));
                if !rest.is_empty() {
                    parts.push((rest.to_owned(), ChordPartKind::Quality));
                }
            } else if !suffix.is_empty() {
                parts.push((suffix.to_owned(), ChordPartKind::Quality));
            }
            if let Some(bass) = bass {
                parts.push(("/".to_owned(), ChordPartKind::Normal));
                add_degree(&mut parts, *bass, options.chord_display, key);
            }
        }
    }
    parts
}

fn add_degree(
    parts: &mut Vec<(String, ChordPartKind)>,
    degree: ScaleDegree,
    display: ChordDisplay,
    key: &MusicalKey,
) {
    if display == ChordDisplay::NoteNames {
        let (letter, alteration) = degree.note_components(key);
        parts.push((format!("{letter:?}"), ChordPartKind::Normal));
        let accidental = if alteration < 0 {
            Accidental::Flat
        } else {
            Accidental::Sharp
        };
        if let Some(glyph) = accidental_glyph(accidental) {
            for _ in 0..alteration.unsigned_abs() {
                parts.push((glyph.to_string(), ChordPartKind::Accidental));
            }
        }
    } else {
        if let Some(glyph) = accidental_glyph(degree.accidental) {
            parts.push((glyph.to_string(), ChordPartKind::Accidental));
        }
        parts.push((
            ScaleDegree::new(degree.degree, Accidental::Natural).to_string(),
            ChordPartKind::Normal,
        ));
    }
}

pub(crate) struct DurationPreset {
    pub(crate) name: &'static str,
    pub(crate) glyph: char,
    pub(crate) duration: BeatDuration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DurationModifier {
    Plain,
    Dotted,
    Triplet,
}

pub(crate) const DURATION_PRESETS: [DurationPreset; 6] = [
    DurationPreset {
        name: "Whole",
        glyph: '\u{e1d2}',
        duration: BeatDuration {
            numerator: 4,
            denominator: 1,
        },
    },
    DurationPreset {
        name: "Half",
        glyph: '\u{e1d3}',
        duration: BeatDuration {
            numerator: 2,
            denominator: 1,
        },
    },
    DurationPreset {
        name: "Quarter",
        glyph: '\u{e1d5}',
        duration: BeatDuration {
            numerator: 1,
            denominator: 1,
        },
    },
    DurationPreset {
        name: "Eighth",
        glyph: '\u{e1d7}',
        duration: BeatDuration {
            numerator: 1,
            denominator: 2,
        },
    },
    DurationPreset {
        name: "Sixteenth",
        glyph: '\u{e1d9}',
        duration: BeatDuration {
            numerator: 1,
            denominator: 4,
        },
    },
    DurationPreset {
        name: "Thirty-second",
        glyph: '\u{e1db}',
        duration: BeatDuration {
            numerator: 1,
            denominator: 8,
        },
    },
];

pub(crate) fn same_duration(left: BeatDuration, right: BeatDuration) -> bool {
    left.denominator != 0
        && right.denominator != 0
        && u128::from(left.numerator) * u128::from(right.denominator)
            == u128::from(right.numerator) * u128::from(left.denominator)
}

pub(crate) fn preset_duration(preset: &DurationPreset, modifier: DurationModifier) -> BeatDuration {
    let (numerator, denominator) = match modifier {
        DurationModifier::Plain => (1, 1),
        DurationModifier::Dotted => (3, 2),
        DurationModifier::Triplet => (2, 3),
    };
    BeatDuration::new(
        preset.duration.numerator * numerator,
        preset.duration.denominator * denominator,
    )
    .expect("note presets have valid durations")
}

pub(crate) fn matching_preset(
    duration: BeatDuration,
) -> Option<(&'static DurationPreset, DurationModifier)> {
    for preset in &DURATION_PRESETS {
        for modifier in [
            DurationModifier::Plain,
            DurationModifier::Dotted,
            DurationModifier::Triplet,
        ] {
            if same_duration(duration, preset_duration(preset, modifier)) {
                return Some((preset, modifier));
            }
        }
    }
    None
}

pub(crate) fn triplet_groups(chords: &[ChordEvent]) -> Vec<std::ops::Range<usize>> {
    let mut groups = Vec::new();
    let mut run_start = 0;
    for (index, chord) in chords.iter().enumerate() {
        if !matches!(
            matching_preset(chord.duration),
            Some((_, DurationModifier::Triplet))
        ) {
            run_start = index + 1;
        } else if index + 1 - run_start == 3 {
            groups.push(run_start..index + 1);
            run_start = index + 1;
        }
    }
    groups
}

pub(crate) fn duration_notation(duration: BeatDuration) -> (char, bool, Option<String>, bool) {
    if let Some((preset, modifier)) = matching_preset(duration) {
        return (
            preset.glyph,
            modifier == DurationModifier::Dotted,
            None,
            modifier == DurationModifier::Triplet,
        );
    }

    (
        '\u{e1d5}',
        false,
        Some(format!("× {}/{}", duration.numerator, duration.denominator)),
        false,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_names_put_accidentals_after_notes_for_root_and_bass() {
        use crate::model::{Degree, KeyMode, Letter, PitchClass};
        let chord = ChordSymbol::Degree {
            root: ScaleDegree::new(Degree::Three, Accidental::Flat),
            quality: ChordQuality::Minor,
            bass: Some(ScaleDegree::new(Degree::Seven, Accidental::Natural)),
        };
        let key = MusicalKey {
            tonic: PitchClass {
                letter: Letter::B,
                accidental: Accidental::Flat,
            },
            mode: KeyMode::Major,
        };
        let options = ChartOptions {
            chord_display: ChordDisplay::NoteNames,
            ..ChartOptions::default()
        };
        let parts = chord_parts(&chord, &options, &key);
        assert_eq!(
            parts
                .iter()
                .map(|(text, _)| text.as_str())
                .collect::<Vec<_>>(),
            vec!["D", "\u{e260}", "-", "/", "A"]
        );
        assert!(parts[1].1 == ChordPartKind::Accidental);
        let numbers = chord_parts(&chord, &ChartOptions::default(), &key);
        assert_eq!(
            numbers
                .iter()
                .map(|(text, _)| text.as_str())
                .collect::<Vec<_>>(),
            vec!["\u{e260}", "3", "-", "/", "7"]
        );
        let sharp_key = MusicalKey {
            tonic: PitchClass {
                letter: Letter::F,
                accidental: Accidental::Sharp,
            },
            mode: KeyMode::Major,
        };
        let double_sharp = ChordSymbol::Degree {
            root: ScaleDegree::new(Degree::Seven, Accidental::Sharp),
            quality: ChordQuality::Major,
            bass: None,
        };
        let parts = chord_parts(&double_sharp, &options, &sharp_key);
        assert_eq!(
            parts
                .iter()
                .map(|(text, _)| text.as_str())
                .collect::<Vec<_>>(),
            vec!["E", "\u{e262}", "\u{e262}"]
        );
    }

    #[test]
    fn diminished_symbols_use_leland_and_plus_minus_are_enlarged() {
        let mut options = ChartOptions {
            diminished: SymbolStyle::Symbols,
            minor: SymbolStyle::Symbols,
            augmented: SymbolStyle::Symbols,
            ..ChartOptions::default()
        };
        let chord = |quality| ChordSymbol::Degree {
            root: ScaleDegree::new(crate::model::Degree::One, Accidental::Natural),
            quality,
            bass: None,
        };
        for (quality, glyph, seven) in [
            (ChordQuality::Diminished, DIMINISHED_GLYPH, false),
            (ChordQuality::Diminished7, DIMINISHED_GLYPH, true),
            (ChordQuality::HalfDiminished7, HALF_DIMINISHED_GLYPH, true),
        ] {
            let parts = chord_parts(&chord(quality), &options, &MusicalKey::default());
            assert!(
                parts.iter().any(|(text, kind)| text == &glyph.to_string()
                    && *kind == ChordPartKind::MusicQuality)
            );
            assert_eq!(parts.iter().any(|(text, _)| text == "7"), seven);
        }
        for (quality, symbol) in [
            (ChordQuality::Minor, "-"),
            (ChordQuality::Minor7, "-"),
            (ChordQuality::Augmented, "+"),
        ] {
            let parts = chord_parts(&chord(quality), &options, &MusicalKey::default());
            assert!(
                parts
                    .iter()
                    .any(|(text, kind)| text == symbol && *kind == ChordPartKind::LargeQuality)
            );
        }
        options.diminished = SymbolStyle::Letters;
        assert!(
            chord_parts(
                &chord(ChordQuality::HalfDiminished7),
                &options,
                &MusicalKey::default()
            )
            .iter()
            .any(|(text, kind)| text == "m7b5" && *kind == ChordPartKind::Quality)
        );
    }

    #[test]
    fn note_modifiers_compute_exact_durations_and_round_trip() {
        for preset in &DURATION_PRESETS {
            for modifier in [
                DurationModifier::Plain,
                DurationModifier::Dotted,
                DurationModifier::Triplet,
            ] {
                let duration = preset_duration(preset, modifier);
                let (matched, matched_modifier) = matching_preset(duration).unwrap();
                assert_eq!(matched.glyph, preset.glyph);
                assert_eq!(matched_modifier, modifier);
                let (factor_num, factor_den) = match modifier {
                    DurationModifier::Plain => (1, 1),
                    DurationModifier::Dotted => (3, 2),
                    DurationModifier::Triplet => (2, 3),
                };
                assert_eq!(
                    duration.numerator * preset.duration.denominator * factor_den,
                    duration.denominator * preset.duration.numerator * factor_num
                );
            }
        }
        assert!(matching_preset(BeatDuration::new(5, 7).unwrap()).is_none());
    }

    #[test]
    fn groups_consecutive_triplets_in_threes_with_mixed_values_and_remainders() {
        let base = crate::model::ChartDocument::default().sections[0].measures[0].chords[0].clone();
        let mut chords = vec![base.clone(); 8];
        for (index, chord) in chords.iter_mut().enumerate() {
            chord.duration =
                preset_duration(&DURATION_PRESETS[index % 6], DurationModifier::Triplet);
        }
        for (len, expected) in [
            (1, vec![]),
            (2, vec![]),
            (3, std::iter::once(0..3).collect()),
            (4, std::iter::once(0..3).collect()),
            (6, vec![0..3, 3..6]),
            (8, vec![0..3, 3..6]),
        ] {
            assert_eq!(triplet_groups(&chords[..len]), expected);
        }
        chords[2] = base;
        assert_eq!(triplet_groups(&chords), vec![3..6]);
        assert!(triplet_groups(&chords[..2]).is_empty());
        assert_eq!(triplet_groups(&chords[3..6]), vec![0..3]);
    }
}
