use crate::model::{
    BeatDuration, ChartDocument, ChordQuality, ChordSymbol, Letter, Measure, NoteValue,
    ScaleDegree, Section,
};

const TICKS_LIMIT: u64 = 0x0fff_ffff;

#[derive(Clone, Copy)]
struct NoteEvent {
    tick: u64,
    pitch: u8,
    on: bool,
}

#[derive(Clone, Copy)]
struct RepeatFrame {
    start: usize,
    pass: u16,
}

fn repeat_destination(repeats: &mut Vec<RepeatFrame>, total_plays: u16) -> Option<usize> {
    if repeats.is_empty() {
        repeats.push(RepeatFrame { start: 0, pass: 1 });
    }
    let repeat = repeats.last_mut().expect("repeat frame was created");
    if repeat.pass < total_plays {
        repeat.pass += 1;
        Some(repeat.start)
    } else {
        repeats.pop();
        None
    }
}

fn gcd(mut left: u64, mut right: u64) -> u64 {
    while right != 0 {
        (left, right) = (right, left % right);
    }
    left
}

fn divisions(durations: impl Iterator<Item = BeatDuration>) -> Result<u16, String> {
    let mut ticks_per_quarter = 1_u64;
    for duration in durations {
        if duration.numerator == 0 || duration.denominator == 0 {
            return Err("A duration is not a positive fraction.".into());
        }
        let divisor = gcd(duration.numerator, duration.denominator);
        let denominator = duration.denominator / divisor;
        ticks_per_quarter = (ticks_per_quarter / gcd(ticks_per_quarter, denominator))
            .checked_mul(denominator)
            .filter(|value| *value <= i16::MAX as u64)
            .ok_or("Durations require too many MIDI ticks per quarter note.")?;
    }
    Ok(ticks_per_quarter as u16)
}

fn ticks(duration: BeatDuration, ticks_per_quarter: u16) -> Result<u64, String> {
    let divisor = gcd(duration.numerator, duration.denominator);
    (duration.numerator / divisor)
        .checked_mul(u64::from(ticks_per_quarter) / (duration.denominator / divisor))
        .ok_or_else(|| "A duration is too large for MIDI export.".into())
}

fn pitch_class(degree: ScaleDegree, chart: &ChartDocument) -> i16 {
    let (letter, alteration) = degree.note_components(&chart.metadata.preferred_key);
    let natural = match letter {
        Letter::C => 0,
        Letter::D => 2,
        Letter::E => 4,
        Letter::F => 5,
        Letter::G => 7,
        Letter::A => 9,
        Letter::B => 11,
    };
    (natural + i16::from(alteration)).rem_euclid(12)
}

fn chord_intervals(quality: ChordQuality) -> &'static [i16] {
    use ChordQuality::*;
    match quality {
        Major => &[0, 4, 7],
        Minor => &[0, 3, 7],
        Diminished => &[0, 3, 6],
        Diminished7 => &[0, 3, 6, 9],
        HalfDiminished7 => &[0, 3, 6, 10],
        Augmented => &[0, 4, 8],
        Dominant7 => &[0, 4, 7, 10],
        Dominant7Sus4 => &[0, 5, 7, 10],
        Major7 => &[0, 4, 7, 11],
        Minor7 => &[0, 3, 7, 10],
        Sus2 => &[0, 2, 7],
        Sus4 => &[0, 5, 7],
        Add2 => &[0, 2, 4, 7],
        Add4 => &[0, 4, 5, 7],
        Add6 => &[0, 4, 7, 9],
        Add9 => &[0, 4, 7, 14],
        Six => &[0, 4, 7, 9],
        Minor6 => &[0, 3, 7, 9],
        SixeAddNine => &[0, 4, 7, 9, 14],
        Nine => &[0, 4, 7, 10, 14],
        Minor9 => &[0, 3, 7, 10, 14],
        Major9 => &[0, 4, 7, 11, 14],
        SevenSharp9 => &[0, 4, 7, 10, 15],
        SevenFlat9 => &[0, 4, 7, 10, 13],
        Eleventh => &[0, 4, 7, 10, 14, 17],
        Minor11th => &[0, 3, 7, 10, 14, 17],
        Thirteenth => &[0, 4, 7, 10, 14, 17, 21],
        Minor13th => &[0, 3, 7, 10, 14, 17, 21],
        Power => &[0, 7],
    }
}

fn pitches(chord: &ChordSymbol, chart: &ChartDocument) -> Vec<u8> {
    let ChordSymbol::Degree {
        root,
        quality,
        bass,
    } = chord
    else {
        return Vec::new();
    };

    let bass = bass.unwrap_or(*root);
    let bass_pitch_class = pitch_class(bass, chart) as u8;
    let root_pitch_class = pitch_class(*root, chart);
    let mut pitches = vec![36 + bass_pitch_class, 48 + bass_pitch_class];
    pitches.extend(
        chord_intervals(*quality)
            .iter()
            .map(|interval| (60 + root_pitch_class + interval) as u8),
    );
    pitches
}

fn measure_order(section: &Section) -> Result<Vec<usize>, String> {
    if section.measures.is_empty() {
        return Err("MIDI requires each section to contain at least one measure.".into());
    }

    let mut order = Vec::new();
    let mut repeats: Vec<RepeatFrame> = Vec::new();
    let mut completed_pass = None;
    let mut active_ending_numbers: Option<Vec<u16>> = None;
    let mut measure_index = 0;
    while measure_index < section.measures.len() {
        let measure = &section.measures[measure_index];
        if measure.open_repeat
            && repeats
                .last()
                .is_none_or(|repeat| repeat.start != measure_index)
        {
            repeats.push(RepeatFrame {
                start: measure_index,
                pass: 1,
            });
            completed_pass = None;
        }

        if !measure.ending_start.is_empty() {
            active_ending_numbers = Some(measure.ending_start.clone());
        }
        if !measure.ending_start.is_empty() {
            let pass = repeats
                .last()
                .map(|repeat| repeat.pass)
                .or(completed_pass)
                .unwrap_or(1);
            if !measure.ending_start.contains(&pass) {
                let ending_end = section.measures[measure_index..]
                    .iter()
                    .position(|ending_measure| ending_measure.ending_end)
                    .ok_or("An ending has no matching end.")?;
                let ending_end_index = measure_index + ending_end;
                if let Some(repeat) = section.measures[measure_index..=ending_end_index]
                    .iter()
                    .find(|ending_measure| ending_measure.close_repeat)
                {
                    if repeat.repeat_count == 0 {
                        return Err("A repeat must be played at least once.".into());
                    }
                    let final_pass = repeats.last().map_or(1, |frame| frame.pass);
                    if let Some(start) = repeat_destination(&mut repeats, repeat.repeat_count) {
                        measure_index = start;
                        active_ending_numbers = None;
                        continue;
                    } else {
                        completed_pass = Some(final_pass);
                    }
                }
                measure_index = ending_end_index + 1;
                active_ending_numbers = None;
                if section
                    .measures
                    .get(measure_index)
                    .is_none_or(|next| next.ending_start.is_empty())
                {
                    completed_pass = None;
                }
                continue;
            }
        }

        order.push(measure_index);
        let completed_pass_at_entry = completed_pass;
        if measure.close_repeat {
            if measure.repeat_count == 0 {
                return Err("A repeat must be played at least once.".into());
            }
            let final_pass = repeats.last().map_or(1, |repeat| repeat.pass);
            if let Some(start) = repeat_destination(&mut repeats, measure.repeat_count) {
                measure_index = start;
                continue;
            }
            if active_ending_numbers.is_some() {
                completed_pass = Some(final_pass);
            }
        }
        if measure.ending_end {
            if completed_pass_at_entry.is_some_and(|pass| {
                active_ending_numbers
                    .as_ref()
                    .is_some_and(|numbers| numbers.contains(&pass))
            }) || section
                .measures
                .get(measure_index + 1)
                .is_none_or(|next| next.ending_start.is_empty())
            {
                completed_pass = None;
            }
            active_ending_numbers = None;
        }
        measure_index += 1;
    }
    if !repeats.is_empty() {
        return Err("An open repeat has no matching close repeat.".into());
    }
    Ok(order)
}

fn tempo_microseconds(chart: &ChartDocument) -> Result<u32, String> {
    let Some(tempo) = &chart.metadata.tempo else {
        return Ok(500_000);
    };
    if tempo.beats_per_minute == 0 {
        return Err("Tempo must be greater than zero.".into());
    }
    let (unit_numerator, unit_denominator) = match tempo.beat_unit {
        NoteValue::Whole => (4_u64, 1_u64),
        NoteValue::Half => (2, 1),
        NoteValue::Quarter => (1, 1),
        NoteValue::Eighth => (1, 2),
        NoteValue::Sixteenth => (1, 4),
        NoteValue::ThirtySecond => (1, 8),
    };
    let numerator = 60_000_000_u64 * unit_denominator;
    let denominator = u64::from(tempo.beats_per_minute) * unit_numerator;
    let microseconds = (numerator + denominator / 2) / denominator;
    u32::try_from(microseconds)
        .ok()
        .filter(|value| *value <= 0x00ff_ffff)
        .ok_or_else(|| "Tempo cannot be represented in MIDI.".into())
}

fn write_variable_length(output: &mut Vec<u8>, value: u64) -> Result<(), String> {
    if value > TICKS_LIMIT {
        return Err("A MIDI event is too far from the previous event.".into());
    }
    let mut bytes = [0_u8; 4];
    let mut index = 3;
    bytes[index] = (value & 0x7f) as u8;
    let mut value = value >> 7;
    while value != 0 {
        index -= 1;
        bytes[index] = ((value & 0x7f) as u8) | 0x80;
        value >>= 7;
    }
    output.extend_from_slice(&bytes[index..]);
    Ok(())
}

fn add_measure_events(
    measure: &Measure,
    chart: &ChartDocument,
    start_tick: u64,
    ticks_per_quarter: u16,
    capacity: BeatDuration,
    events: &mut Vec<NoteEvent>,
) -> Result<u64, String> {
    let mut tick = start_tick;
    let mut used = 0_u64;
    for chord in &measure.chords {
        let duration = ticks(chord.duration, ticks_per_quarter)?;
        let end = tick
            .checked_add(duration)
            .ok_or("The MIDI chart duration is too large.")?;
        for pitch in pitches(&chord.chord, chart) {
            events.push(NoteEvent {
                tick,
                pitch,
                on: true,
            });
            events.push(NoteEvent {
                tick: end,
                pitch,
                on: false,
            });
        }
        tick = end;
        used = used
            .checked_add(duration)
            .ok_or("The MIDI measure duration is too large.")?;
    }
    let measure_capacity = ticks(capacity, ticks_per_quarter)?;
    if used > measure_capacity {
        return Err("A measure exceeds its time signature.".into());
    }
    start_tick
        .checked_add(measure_capacity)
        .ok_or_else(|| "The MIDI chart duration is too large.".into())
}

fn push_meta_event(track: &mut Vec<u8>, kind: u8, data: &[u8]) -> Result<(), String> {
    write_variable_length(track, 0)?;
    track.extend_from_slice(&[0xff, kind]);
    write_variable_length(track, data.len() as u64)?;
    track.extend_from_slice(data);
    Ok(())
}

pub(crate) fn render(chart: &ChartDocument) -> Result<Vec<u8>, String> {
    if chart.sections.is_empty() {
        return Err("MIDI requires at least one section.".into());
    }
    let capacity = chart
        .metadata
        .time_signature
        .measure_capacity()
        .ok_or("Invalid time signature.")?;
    let ticks_per_quarter = divisions(
        chart
            .sections
            .iter()
            .flat_map(|section| section.measures.iter())
            .flat_map(|measure| measure.chords.iter().map(|chord| chord.duration))
            .chain(std::iter::once(capacity)),
    )?;
    let mut events = Vec::new();
    let mut tick = 0_u64;
    for section in &chart.sections {
        for measure_index in measure_order(section)? {
            let measure = &section.measures[measure_index];
            tick = add_measure_events(
                measure,
                chart,
                tick,
                ticks_per_quarter,
                capacity,
                &mut events,
            )
            .map_err(|error| {
                format!(
                    "Section {:?}, measure {}: {error}",
                    section.name,
                    measure_index + 1
                )
            })?;
        }
    }

    events.sort_by_key(|event| (event.tick, event.on));
    let mut track = Vec::new();
    let tempo = tempo_microseconds(chart)?;
    push_meta_event(
        &mut track,
        0x51,
        &[(tempo >> 16) as u8, (tempo >> 8) as u8, tempo as u8],
    )?;
    let signature = chart.metadata.time_signature;
    if signature.numerator > u8::MAX.into() {
        return Err("The time signature numerator cannot be represented in MIDI.".into());
    }
    let denominator_power = signature.denominator.trailing_zeros();
    push_meta_event(
        &mut track,
        0x58,
        &[signature.numerator as u8, denominator_power as u8, 24, 8],
    )?;
    let mut previous_tick = 0_u64;
    for event in events {
        write_variable_length(&mut track, event.tick - previous_tick)?;
        track.push(if event.on { 0x90 } else { 0x80 });
        track.push(event.pitch);
        track.push(if event.on { 80 } else { 0 });
        previous_tick = event.tick;
    }
    write_variable_length(&mut track, 0)?;
    track.extend_from_slice(&[0xff, 0x2f, 0x00]);

    let track_length = u32::try_from(track.len())
        .map_err(|_| "The MIDI track is too large to represent.".to_owned())?;
    let mut output = Vec::with_capacity(track.len() + 22);
    output.extend_from_slice(b"MThd");
    output.extend_from_slice(&6_u32.to_be_bytes());
    output.extend_from_slice(&0_u16.to_be_bytes());
    output.extend_from_slice(&1_u16.to_be_bytes());
    output.extend_from_slice(&ticks_per_quarter.to_be_bytes());
    output.extend_from_slice(b"MTrk");
    output.extend_from_slice(&track_length.to_be_bytes());
    output.extend_from_slice(&track);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Accidental, ChordEvent, ChordMarking, Degree, PitchClass};

    fn event(root: Degree, quality: ChordQuality, duration: BeatDuration) -> ChordEvent {
        ChordEvent {
            chord: ChordSymbol::Degree {
                root: ScaleDegree::new(root, crate::model::Accidental::Natural),
                quality,
                bass: None,
            },
            duration,
            callout: None,
            marking: ChordMarking::None,
        }
    }

    fn note_ons(midi: &[u8]) -> Vec<u8> {
        let mut cursor = 22;
        let mut pitches = Vec::new();
        while cursor < midi.len() {
            while midi[cursor] & 0x80 != 0 {
                cursor += 1;
            }
            cursor += 1;
            let status = midi[cursor];
            cursor += 1;
            if status == 0xff {
                cursor += 1;
                let length = usize::from(midi[cursor]);
                cursor += 1;
                if midi[cursor - 2] == 0x2f {
                    break;
                }
                cursor += length;
            } else {
                let pitch = midi[cursor];
                let velocity = midi[cursor + 1];
                if status == 0x90 && velocity > 0 {
                    pitches.push(pitch);
                }
                cursor += 2;
            }
        }
        pitches
    }

    #[test]
    fn uses_selected_key_and_exports_bass_octaves_then_root_position_chord() {
        let mut chart = ChartDocument::default();
        chart.metadata.preferred_key.tonic = PitchClass {
            letter: Letter::F,
            accidental: Accidental::Sharp,
        };
        chart.sections[0].measures.truncate(1);
        chart.sections[0].measures[0].chords = vec![ChordEvent {
            chord: ChordSymbol::Degree {
                root: ScaleDegree::new(Degree::One, Accidental::Natural),
                quality: ChordQuality::Major,
                bass: Some(ScaleDegree::new(Degree::Five, Accidental::Natural)),
            },
            duration: BeatDuration::new(1, 1).unwrap(),
            callout: None,
            marking: ChordMarking::None,
        }];
        let midi = render(&chart).unwrap();
        assert_eq!(midi.get(0..4), Some(&b"MThd"[..]));
        assert_eq!(note_ons(&midi), [37, 49, 66, 70, 73]);
    }

    #[test]
    fn repeats_play_the_total_number_of_times_and_skip_other_endings() {
        let mut chart = ChartDocument::default();
        let measures = &mut chart.sections[0].measures;
        measures.truncate(3);
        measures[0].open_repeat = true;
        measures[0].chords = vec![event(
            Degree::One,
            ChordQuality::Major,
            BeatDuration::new(4, 1).unwrap(),
        )];
        measures[1].ending_start = vec![1];
        measures[1].ending_end = true;
        measures[1].close_repeat = true;
        measures[1].repeat_count = 2;
        measures[1].chords = vec![event(
            Degree::Five,
            ChordQuality::Major,
            BeatDuration::new(4, 1).unwrap(),
        )];
        measures[2].ending_start = vec![2];
        measures[2].ending_end = true;
        measures[2].chords = vec![event(
            Degree::Four,
            ChordQuality::Major,
            BeatDuration::new(4, 1).unwrap(),
        )];

        let pitches = note_ons(&render(&chart).unwrap());
        assert_eq!(pitches.iter().filter(|pitch| **pitch == 60).count(), 2);
        assert_eq!(
            pitches.iter().filter(|pitch| **pitch == 71).count(),
            1,
            "{pitches:?}"
        );
        assert_eq!(pitches.iter().filter(|pitch| **pitch == 65).count(), 1);
    }

    #[test]
    fn midi_rejects_durations_that_exceed_the_supported_tick_resolution() {
        let mut chart = ChartDocument::default();
        chart.sections[0].measures[0].chords[0].duration =
            BeatDuration::new(1, i16::MAX as u64 + 1).unwrap();
        assert!(render(&chart).unwrap_err().contains("ticks per quarter"));
    }
}
