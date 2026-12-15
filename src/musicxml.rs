use std::fmt::Write;

use crate::{
    model::{
        Accidental, BeatDuration, Callout, CalloutPlacement, ChartDocument, ChordDisplay,
        ChordMarking, ChordQuality, ChordSymbol, Degree, Letter, MusicalKey, NoteValue,
        ScaleDegree,
    },
    notation::{DurationModifier, matching_preset, triplet_groups},
};

fn escape(value: &str) -> Result<String, String> {
    let mut escaped = String::new();
    for ch in value.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            '\t'
            | '\n'
            | '\r'
            | '\u{20}'..='\u{d7ff}'
            | '\u{e000}'..='\u{fffd}'
            | '\u{10000}'..='\u{10ffff}' => escaped.push(ch),
            _ => return Err("Text contains a character that cannot be represented in XML.".into()),
        }
    }
    Ok(escaped)
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

fn divisions(durations: impl Iterator<Item = BeatDuration>) -> Result<u64, String> {
    let mut divisions = 1_u64;
    for duration in durations {
        if duration.denominator == 0 || duration.numerator == 0 {
            return Err("A duration is not a positive fraction.".into());
        }
        let denominator = duration.denominator / gcd(duration.numerator, duration.denominator);
        divisions = (divisions / gcd(divisions, denominator))
            .checked_mul(denominator)
            .filter(|value| *value <= i32::MAX as u64)
            .ok_or("Durations require too many MusicXML divisions to represent exactly.")?;
    }
    Ok(divisions)
}

fn ticks(duration: BeatDuration, divisions: u64) -> Result<u64, String> {
    let divisor = gcd(duration.numerator, duration.denominator);
    (duration.numerator / divisor)
        .checked_mul(divisions / (duration.denominator / divisor))
        .filter(|value| *value <= i32::MAX as u64)
        .ok_or_else(|| "A duration is too large for MusicXML export.".into())
}

fn accidental(value: Accidental) -> i8 {
    match value {
        Accidental::Flat => -1,
        Accidental::Natural => 0,
        Accidental::Sharp => 1,
    }
}

fn fifths(key: &MusicalKey) -> i8 {
    let base = match key.tonic.letter {
        Letter::C => 0,
        Letter::D => 2,
        Letter::E => 4,
        Letter::F => -1,
        Letter::G => 1,
        Letter::A => 3,
        Letter::B => 5,
    };
    base + 7 * accidental(key.tonic.accidental)
}

fn number(degree: Degree) -> u8 {
    match degree {
        Degree::One => 1,
        Degree::Two => 2,
        Degree::Three => 3,
        Degree::Four => 4,
        Degree::Five => 5,
        Degree::Six => 6,
        Degree::Seven => 7,
    }
}

fn note_type(value: NoteValue) -> &'static str {
    match value {
        NoteValue::Whole => "whole",
        NoteValue::Half => "half",
        NoteValue::Quarter => "quarter",
        NoteValue::Eighth => "eighth",
        NoteValue::Sixteenth => "16th",
        NoteValue::ThirtySecond => "32nd",
    }
}

fn quality(value: ChordQuality) -> (&'static str, Option<(u8, i8)>) {
    use ChordQuality::*;
    match value {
        Major => ("major", None),
        Minor => ("minor", None),
        Diminished => ("diminished", None),
        Diminished7 => ("diminished-seventh", None),
        HalfDiminished7 => ("half-diminished", None),
        Augmented => ("augmented", None),
        Dominant7 => ("dominant", None),
        Dominant7Sus4 => ("suspended-fourth", Some((7, -1))),
        Major7 => ("major-seventh", None),
        Minor7 => ("minor-seventh", None),
        Sus2 => ("suspended-second", None),
        Sus4 => ("suspended-fourth", None),
        Add2 => ("major", Some((2, 0))),
        Add4 => ("major", Some((4, 0))),
        Add6 => ("major", Some((6, 0))),
        Add9 => ("major", Some((9, 0))),
        Six => ("major-sixth", None),
        Minor6 => ("minor-sixth", None),
        SixeAddNine => ("major-sixth", Some((9, 0))),
        Nine => ("dominant-ninth", None),
        Minor9 => ("minor-ninth", None),
        Major9 => ("major-ninth", None),
        SevenSharp9 => ("dominant", Some((9, 1))),
        SevenFlat9 => ("dominant", Some((9, -1))),
        Eleventh => ("dominant-11th", None),
        Minor11th => ("minor-11th", None),
        Thirteenth => ("dominant-13th", None),
        Minor13th => ("minor-13th", None),
        Power => ("power", None),
    }
}

fn pitch_element(xml: &mut String, prefix: &str, degree: ScaleDegree, chart: &ChartDocument) {
    let (letter, alter) = degree.note_components(&chart.metadata.preferred_key);
    let numbers = chart.options.chord_display == ChordDisplay::Degrees;
    if numbers {
        write!(
            xml,
            "<{prefix}-step text=\"{degree}\">{letter:?}</{prefix}-step>"
        )
        .unwrap();
    } else {
        write!(xml, "<{prefix}-step>{letter:?}</{prefix}-step>").unwrap();
    }
    if alter != 0 {
        let hidden = if numbers { " print-object=\"no\"" } else { "" };
        write!(xml, "<{prefix}-alter{hidden}>{alter}</{prefix}-alter>").unwrap();
    }
}

fn harmony(xml: &mut String, chord: &ChordSymbol, chart: &ChartDocument) -> Result<(), String> {
    xml.push_str("<harmony>");
    match chord {
        ChordSymbol::NoChord => {
            xml.push_str(
                "<root><root-step text=\"\">C</root-step></root><kind text=\"N.C.\">none</kind>",
            );
        }
        ChordSymbol::Degree {
            root,
            quality: kind,
            bass,
        } => {
            if chart.options.chord_display == ChordDisplay::Degrees {
                write!(
                    xml,
                    "<numeral><numeral-root text=\"{}\">{}</numeral-root>",
                    number(root.degree),
                    number(root.degree)
                )
                .unwrap();
                let alter = accidental(root.accidental);
                if alter != 0 {
                    write!(xml, "<numeral-alter>{alter}</numeral-alter>").unwrap();
                }
                xml.push_str("</numeral>");
            } else {
                xml.push_str("<root>");
                pitch_element(xml, "root", *root, chart);
                xml.push_str("</root>");
            }
            let (kind_value, added) = quality(*kind);
            write!(
                xml,
                "<kind text=\"{}\">{kind_value}</kind>",
                escape(kind.suffix(&chart.options))?
            )
            .unwrap();
            if let Some(bass) = bass {
                xml.push_str("<bass>");
                pitch_element(xml, "bass", *bass, chart);
                xml.push_str("</bass>");
            }
            if let Some((degree, alter)) = added {
                write!(xml, "<degree print-object=\"no\"><degree-value>{degree}</degree-value><degree-alter>{alter}</degree-alter><degree-type>add</degree-type></degree>").unwrap();
            }
        }
    }
    xml.push_str("</harmony>\n");
    Ok(())
}

fn words(
    xml: &mut String,
    value: &str,
    placement: CalloutPlacement,
    boxed: bool,
) -> Result<(), String> {
    let place = if placement == CalloutPlacement::Above {
        "above"
    } else {
        "below"
    };
    let enclosure = if boxed {
        " enclosure=\"rectangle\""
    } else {
        ""
    };
    writeln!(xml, "<direction placement=\"{place}\"><direction-type><words{enclosure}>{}</words></direction-type></direction>", escape(value)?).unwrap();
    Ok(())
}

fn callout(xml: &mut String, callout: &Option<Callout>) -> Result<(), String> {
    if let Some(callout) = callout
        && !callout.svg_enabled
    {
        words(xml, &callout.text, callout.placement, callout.boxed)?;
    }
    Ok(())
}

fn note(
    xml: &mut String,
    duration: BeatDuration,
    divisions: u64,
    rest: bool,
    tuplet_start: bool,
    tuplet_stop: bool,
) -> Result<(), String> {
    let duration_ticks = ticks(duration, divisions)?;
    let preset = matching_preset(duration);
    xml.push_str("<note>");
    if rest {
        xml.push_str("<rest/>");
    } else {
        xml.push_str("<unpitched><display-step>B</display-step><display-octave>4</display-octave></unpitched>");
    }
    write!(xml, "<duration>{duration_ticks}</duration>").unwrap();
    if let Some((preset, modifier)) = preset {
        let kind = match preset.name {
            "Whole" => "whole",
            "Half" => "half",
            "Quarter" => "quarter",
            "Eighth" => "eighth",
            "Sixteenth" => "16th",
            "Thirty-second" => "32nd",
            _ => return Err("Unknown note duration.".into()),
        };
        write!(xml, "<type>{kind}</type>").unwrap();
        if modifier == DurationModifier::Dotted {
            xml.push_str("<dot/>");
        }
        if modifier == DurationModifier::Triplet {
            xml.push_str("<time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification>");
        }
    } else {
        let divisor = gcd(duration.numerator, duration.denominator);
        let actual = duration.denominator / divisor;
        let normal = duration.numerator / divisor;
        write!(xml, "<type>quarter</type><time-modification><actual-notes>{actual}</actual-notes><normal-notes>{normal}</normal-notes></time-modification>").unwrap();
    }
    if !rest {
        xml.push_str("<notehead>slash</notehead>");
    }
    if tuplet_start || tuplet_stop {
        xml.push_str("<notations>");
        if tuplet_start {
            xml.push_str("<tuplet type=\"start\"/>");
        }
        if tuplet_stop {
            xml.push_str("<tuplet type=\"stop\"/>");
        }
        xml.push_str("</notations>");
    }
    xml.push_str("</note>\n");
    Ok(())
}

pub(crate) fn render(chart: &ChartDocument) -> Result<String, String> {
    if chart.sections.is_empty()
        || chart
            .sections
            .iter()
            .any(|section| section.measures.is_empty())
    {
        return Err("MusicXML requires each section to contain at least one measure.".into());
    }

    let capacity = chart
        .metadata
        .time_signature
        .measure_capacity()
        .ok_or("Invalid time signature.")?;
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<score-partwise version=\"4.0\">\n",
    );
    writeln!(
        xml,
        "<work><work-title>{}</work-title></work>",
        escape(&chart.metadata.title)?
    )
    .unwrap();
    if let Some(composer) = &chart.metadata.composer {
        writeln!(
            xml,
            "<identification><creator type=\"composer\">{}</creator></identification>",
            escape(composer)?
        )
        .unwrap();
    }
    xml.push_str("<part-list><score-part id=\"P1\"><part-name>Chord chart</part-name></score-part></part-list>\n<part id=\"P1\">\n");
    let mut measure_number = 0_usize;
    let mut previous_divisions = 0;
    for section in &chart.sections {
        let mut ending_numbers = String::new();
        for (index, measure) in section.measures.iter().enumerate() {
            measure_number += 1;
            let divisions = divisions(
                measure
                    .chords
                    .iter()
                    .map(|chord| chord.duration)
                    .chain(std::iter::once(capacity)),
            )
            .map_err(|error| format!("Measure {measure_number}: {error}"))?;
            writeln!(xml, "<measure number=\"{measure_number}\">").unwrap();
            if measure.line_break_before {
                xml.push_str("<print new-system=\"yes\"/>\n");
            }
            if measure_number == 1 || divisions != previous_divisions {
                write!(xml, "<attributes><divisions>{divisions}</divisions>").unwrap();
                if measure_number == 1 {
                    let signature = chart.metadata.time_signature;
                    write!(xml, "<key><fifths>{}</fifths><mode>major</mode></key><time><beats>{}</beats><beat-type>{}</beat-type></time><clef><sign>G</sign><line>2</line></clef>", fifths(&chart.metadata.preferred_key), signature.numerator, signature.denominator).unwrap();
                }
                xml.push_str("</attributes>\n");
            }
            previous_divisions = divisions;
            if !measure.ending_start.is_empty() {
                ending_numbers = measure
                    .ending_start
                    .iter()
                    .map(u16::to_string)
                    .collect::<Vec<_>>()
                    .join(",");
            }
            if measure.open_repeat || !measure.ending_start.is_empty() {
                xml.push_str("<barline location=\"left\">");
                if !measure.ending_start.is_empty() {
                    write!(xml, "<ending number=\"{ending_numbers}\" type=\"start\"/>").unwrap();
                }
                if measure.open_repeat {
                    xml.push_str("<repeat direction=\"forward\"/>");
                }
                xml.push_str("</barline>\n");
            }
            if index == 0 {
                let heading = match section.occurrence {
                    Some(number) => format!("{} {number}", section.name),
                    None => section.name.clone(),
                };
                writeln!(xml, "<direction><direction-type><rehearsal>{}</rehearsal></direction-type></direction>", escape(&heading)?).unwrap();
                if section
                    .callout
                    .as_ref()
                    .is_some_and(|item| item.placement == CalloutPlacement::Above)
                {
                    callout(&mut xml, &section.callout)?;
                }
            }
            if measure_number == 1
                && let Some(tempo) = &chart.metadata.tempo
            {
                let multiplier = match tempo.beat_unit {
                    NoteValue::Whole => 4.0,
                    NoteValue::Half => 2.0,
                    NoteValue::Quarter => 1.0,
                    NoteValue::Eighth => 0.5,
                    NoteValue::Sixteenth => 0.25,
                    NoteValue::ThirtySecond => 0.125,
                };
                writeln!(xml, "<direction><direction-type><metronome><beat-unit>{}</beat-unit><per-minute>{}</per-minute></metronome></direction-type><sound tempo=\"{}\"/></direction>", note_type(tempo.beat_unit), tempo.beats_per_minute, f64::from(tempo.beats_per_minute) * multiplier).unwrap();
            }
            if measure.coda {
                xml.push_str("<direction><direction-type><coda/></direction-type></direction>\n");
            }
            callout(&mut xml, &measure.callout)?;
            let groups = triplet_groups(&measure.chords);
            let mut used = 0_u64;
            for (chord_index, chord) in measure.chords.iter().enumerate() {
                harmony(&mut xml, &chord.chord, chart)?;
                callout(&mut xml, &chord.callout)?;
                if chord.marking != ChordMarking::None {
                    words(
                        &mut xml,
                        &format!("{:?}", chord.marking),
                        CalloutPlacement::Above,
                        false,
                    )?;
                }
                let triplet = matching_preset(chord.duration)
                    .is_some_and(|(_, modifier)| modifier == DurationModifier::Triplet);
                let group = groups.iter().find(|range| range.contains(&chord_index));
                let start = triplet && group.is_none_or(|range| range.start == chord_index);
                let stop = triplet && group.is_none_or(|range| range.end == chord_index + 1);
                note(
                    &mut xml,
                    chord.duration,
                    divisions,
                    matches!(chord.chord, ChordSymbol::NoChord),
                    start,
                    stop,
                )
                .map_err(|error| {
                    format!(
                        "Measure {measure_number}, chord {}: {error}",
                        chord_index + 1
                    )
                })?;
                used = used
                    .checked_add(ticks(chord.duration, divisions)?)
                    .ok_or("Measure duration is too large.")?;
            }
            let total = ticks(capacity, divisions)?;
            if used > total {
                return Err(format!(
                    "Measure {measure_number} exceeds its time signature."
                ));
            } else if used == 0 {
                writeln!(
                    xml,
                    "<note><rest measure=\"yes\"/><duration>{total}</duration></note>"
                )
                .unwrap();
            } else if used < total {
                writeln!(
                    xml,
                    "<forward><duration>{}</duration></forward>",
                    total - used
                )
                .unwrap();
            }
            if index + 1 == section.measures.len()
                && section
                    .callout
                    .as_ref()
                    .is_some_and(|item| item.placement == CalloutPlacement::Below)
            {
                callout(&mut xml, &section.callout)?;
            }
            if measure.close_repeat || measure.ending_end {
                if measure.close_repeat && !ending_numbers.is_empty() && measure.repeat_count > 1 {
                    return Err(format!(
                        "Measure {measure_number}: MusicXML cannot specify an additional repeat count inside an ending."
                    ));
                }
                xml.push_str("<barline location=\"right\">");
                if measure.ending_end {
                    if ending_numbers.is_empty() {
                        return Err(format!("Measure {measure_number} ends an unopened ending."));
                    }
                    write!(xml, "<ending number=\"{ending_numbers}\" type=\"stop\"/>").unwrap();
                }
                if measure.close_repeat {
                    if ending_numbers.is_empty() {
                        write!(
                            xml,
                            "<repeat direction=\"backward\" times=\"{}\"/>",
                            u32::from(measure.repeat_count) + 1
                        )
                        .unwrap();
                    } else {
                        xml.push_str("<repeat direction=\"backward\"/>");
                    }
                }
                xml.push_str("</barline>\n");
            }
            if measure.ending_end {
                ending_numbers.clear();
            }
            xml.push_str("</measure>\n");
        }
    }
    xml.push_str("</part>\n</score-partwise>\n");
    Ok(xml)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        Callout, ChordEvent, Measure, PageSvg, PitchClass, Section, Tempo, TimeSignature,
    };

    fn event(chord: ChordSymbol, numerator: u64, denominator: u64) -> ChordEvent {
        ChordEvent {
            chord,
            duration: BeatDuration::new(numerator, denominator).unwrap(),
            callout: None,
            marking: ChordMarking::None,
        }
    }

    fn chord(quality: ChordQuality) -> ChordSymbol {
        ChordSymbol::Degree {
            root: ScaleDegree::new(Degree::Three, Accidental::Flat),
            quality,
            bass: Some(ScaleDegree::new(Degree::Five, Accidental::Sharp)),
        }
    }

    #[test]
    fn exports_symbols_rhythm_metadata_and_navigation() {
        let mut chart = ChartDocument::default();
        chart.metadata.title = "Rock & <Roll>".into();
        chart.metadata.composer = Some("A \"B\"".into());
        chart.metadata.preferred_key.tonic = PitchClass {
            letter: Letter::F,
            accidental: Accidental::Sharp,
        };
        chart.metadata.time_signature = TimeSignature {
            numerator: 3,
            denominator: 4,
        };
        chart.metadata.tempo = Some(Tempo {
            beats_per_minute: 120,
            beat_unit: NoteValue::Eighth,
        });
        let mut measure = Measure {
            open_repeat: true,
            close_repeat: true,
            repeat_count: 1,
            coda: true,
            ending_start: vec![1, 2],
            ending_end: true,
            line_break_before: true,
            chords: vec![
                event(chord(ChordQuality::SevenFlat9), 1, 3),
                event(chord(ChordQuality::Major7), 1, 3),
                event(ChordSymbol::NoChord, 1, 3),
                event(chord(ChordQuality::SixeAddNine), 3, 2),
            ],
            ..Measure::default()
        };
        measure.chords[0].marking = ChordMarking::Push;
        measure.chords[0].callout = Some(Callout {
            text: "cue & go".into(),
            ..Callout::default()
        });
        chart.sections[0].name = "Verse & Chorus".into();
        chart.sections[0].measures = vec![
            measure,
            Measure {
                close_repeat: true,
                repeat_count: 2,
                ..Measure::default()
            },
        ];
        chart.page_svgs.push(PageSvg::default());
        let xml = render(&chart).unwrap();
        assert!(xml.contains("<work-title>Rock &amp; &lt;Roll&gt;</work-title>"));
        assert!(xml.contains("<creator type=\"composer\">A &quot;B&quot;</creator>"));
        assert!(xml.contains("<fifths>6</fifths>"));
        assert!(xml.contains("<beats>3</beats><beat-type>4</beat-type>"));
        assert!(xml.contains("<sound tempo=\"60\"/>"));
        assert!(xml.contains(
            "<numeral-root text=\"3\">3</numeral-root><numeral-alter>-1</numeral-alter>"
        ));
        assert!(xml.contains(
            "<bass-step text=\"#5\">C</bass-step><bass-alter print-object=\"no\">2</bass-alter>"
        ));
        assert!(xml.contains("<kind text=\"7b9\">dominant</kind>"));
        assert!(xml.contains("<degree-value>9</degree-value><degree-alter>-1</degree-alter>"));
        assert!(xml.contains("<kind text=\"N.C.\">none</kind>"));
        assert_eq!(xml.matches("<time-modification><actual-notes>3").count(), 3);
        assert_eq!(xml.matches("<tuplet type=\"start\"/>").count(), 1);
        assert_eq!(xml.matches("<tuplet type=\"stop\"/>").count(), 1);
        assert!(xml.contains("<dot/>"));
        assert!(xml.contains("<ending number=\"1,2\" type=\"start\"/>"));
        assert!(xml.contains("<ending number=\"1,2\" type=\"stop\"/>"));
        assert!(xml.contains("<repeat direction=\"backward\" times=\"3\"/>"));
        assert!(xml.contains("<coda/>"));
        assert!(xml.contains("<words enclosure=\"rectangle\">cue &amp; go</words>"));
        assert!(xml.contains("<words>Push</words>"));
        assert!(xml.contains("<forward><duration>3</duration></forward>"));
        assert!(xml.contains("<rest measure=\"yes\"/>"));
        assert!(xml.contains("<print new-system=\"yes\"/>"));
        assert!(!xml.contains("<image"));
    }

    #[test]
    fn note_names_and_arbitrary_durations_are_exact() {
        let mut chart = ChartDocument::default();
        chart.options.chord_display = ChordDisplay::NoteNames;
        chart.sections[0].measures[0].chords = vec![event(chord(ChordQuality::Add9), 5, 7)];
        let xml = render(&chart).unwrap();
        assert!(xml.contains("<root-step>E</root-step><root-alter>-1</root-alter>"));
        assert!(xml.contains("<bass-step>G</bass-step><bass-alter>1</bass-alter>"));
        assert!(xml.contains("<divisions>7</divisions>"));
        assert!(xml.contains("<duration>5</duration>"));
        assert!(xml.contains("<actual-notes>7</actual-notes><normal-notes>5</normal-notes>"));
        assert!(xml.contains("<forward><duration>23</duration></forward>"));
    }

    #[test]
    fn exports_extended_chords_with_exact_added_degrees() {
        let mut chart = ChartDocument::default();
        let measure = &mut chart.sections[0].measures[0];
        measure.chords = vec![
            event(chord(ChordQuality::Dominant7Sus4), 1, 1),
            event(chord(ChordQuality::SevenSharp9), 1, 1),
            event(chord(ChordQuality::SixeAddNine), 1, 1),
            event(chord(ChordQuality::Power), 1, 1),
        ];
        let xml = render(&chart).unwrap();
        assert!(xml.contains("<kind text=\"7sus4\">suspended-fourth</kind>"));
        assert!(xml.contains("<degree-value>7</degree-value><degree-alter>-1</degree-alter>"));
        assert!(xml.contains("<kind text=\"7#9\">dominant</kind>"));
        assert!(xml.contains("<degree-value>9</degree-value><degree-alter>1</degree-alter>"));
        assert!(xml.contains("<kind text=\"6/9\">major-sixth</kind>"));
        assert!(xml.contains("<degree-value>9</degree-value><degree-alter>0</degree-alter>"));
        assert!(xml.contains("<kind text=\"5\">power</kind>"));
    }

    #[test]
    fn invalid_or_unrepresentable_musicxml_fails_explicitly() {
        let mut chart = ChartDocument::default();
        chart.sections[0].measures[0].chords[0].duration =
            BeatDuration::new(1, i32::MAX as u64 + 1).unwrap();
        assert!(render(&chart).unwrap_err().contains("divisions"));
        chart.sections[0].measures.clear();
        assert!(render(&chart).unwrap_err().contains("section"));
        chart.sections[0].measures.push(Measure {
            ending_start: vec![1],
            ending_end: true,
            close_repeat: true,
            repeat_count: 2,
            ..Measure::default()
        });
        assert!(
            render(&chart)
                .unwrap_err()
                .contains("repeat count inside an ending")
        );
        chart.sections = vec![Section {
            name: "Bad\u{1}".into(),
            abbreviation: None,
            occurrence: None,
            callout: None,
            measures: vec![Measure::default()],
        }];
        assert!(render(&chart).unwrap_err().contains("XML"));
    }
}
