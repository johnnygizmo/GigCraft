# GigCraft

GigCraft is an early Rust/egui Nashville Number System chart editor. It supports a basic chart view, section names, chord editing, and versioned JSON file open/save.

## Run on desktop

```powershell
cargo run
```

## Run in a browser

Install the `wasm32-unknown-unknown` Rust target and Trunk, then run:

```powershell
trunk serve
```

## Chart model

Choose **Open...** to load a chart and **Save as...** to save one (download on the web). Edit the title, optional composer, major key, time signature, tempo, and section names directly. The key is required and defaults to C major. Changing the time signature does not alter existing chords; adjust their durations as needed. Select a chord to edit its degree, quality, slash bass, or duration, or add another chord to the measure. Select a measure and use **Remove measure** in its options to delete it. If this leaves an ending bracket incomplete, update its markers before saving. Durations are expressed as fractions of a quarter-note beat. If a measure exceeds its time signature, adjust its chord durations before saving.

The note beneath each chord shows its duration; select a note-value button or enter a fraction in the chord editor. Choose **Normal**, **Dotted**, or **Triplet** for a note value. Dotted notes last 3/2 of the selected value; triplets last 2/3. Within each measure, three consecutive triplets are automatically grouped with a slur and one 3 in both the editor and rendered chart, even when their note values differ. Remaining triplets each show a 3. Groups never cross measure boundaries; scroll horizontally within a narrow measure to reach all its grouped chords. The options are mutually exclusive. Changing note values retains the selected modifier. A custom fraction matching one of these values is recognized automatically; otherwise, choose a note value before applying a modifier. Other custom durations use a quarter note with a fractional multiplier. Measures with too few or too many beats are tinted pink and labeled. Incomplete measures can still be saved; overfull measures must be corrected before saving.

With a chord selected, press **1–7** to set its degree. Press its current number repeatedly to cycle natural, flat, and sharp; changing numbers resets the accidental to natural. Press **Delete** to remove the selected chord. A number pressed on a "No chord" event turns it into a major chord.

Press **Left** or **Right** to select the previous or next chord, including across measures and sections; navigation stops at the chart ends. Press **Shift+Left** or **Shift+Right** to insert and select a chord before or after the selected chord in the same measure. The new chord copies the symbol, duration, and marking, but not the callout. Inserting a chord may make the measure overfull.

The editor fits up to eight measures per row, with extra space between groups of four; narrower windows use fewer columns. Drag a chord onto either side of another chord to move it, including into another measure; drop it on **+ Chord** to fill an empty measure. Use the six-dot handles to drag measures before or after another measure, or sections above or below another section. Drop a measure on an empty section heading to move it there. Drag near a chart edge to scroll; press **Escape** to cancel. Moves retain markings and callouts. Moves that overfill a measure or leave ending brackets invalid are allowed and show validation warnings.

Press a quality shortcut repeatedly to cycle through its group (or enter the group at its first quality):

- **Shift+M**: major, maj7, maj9, 6, 6/9
- **M**: minor, m6, m7, m9, m11, m13
- **D**: 7, 9, 7b9, 7#9, 11, 13, 7sus4
- **A**: add2, add4, add6, add9
- **S**: sus2, sus4, 7sus4

Quality shortcuts preserve the chord's root, bass, duration, and markings; they do not change a "No chord" event. Typing in a text field, other modifiers, open menus, and dialogs take precedence over chord shortcuts.

Under **Options → Notation**, choose **Numbers** or **Note names** for chord roots and slash basses in the editor, preview, and visual exports. Note names follow the selected major key and preserve scale-degree spelling, including multiple accidentals when needed. MusicXML and MIDI always resolve chords in the selected key, regardless of this display setting. Changing the key transposes displayed names without changing stored degrees; number shortcuts and degree controls still use numbers.

The chart and its controls scroll independently. Drag the divider between them to resize the controls pane. The **Chart**, **Chord**, **Measure**, and **Options** tabs separate the settings; selecting a chord or measure opens its editor tab. Under **Options → Notation**, choose chord-quality naming styles; under **Options → Spacing**, choose section dividers, vertical barlines, and score spacing. Repeat signs replace the ordinary barline at their boundary; line breaks do not add a barline at the end of a row. Adjust gutters between chords, measures, and groups of four; the vertical space between rows and sections; space before and after section headings; and place headings above the music or in a left column with an adjustable gap. Spacing is in SVG units. Row spacing is added to the space needed for notation and callouts. A zero chord gutter packs chords within a measure as closely as their markings and callouts allow; measure columns remain aligned. Select a measure heading or chord to edit its repeat, coda, numbered-ending, and line-break markers, which also appear in the editor. A line break starts a new row before that measure and restarts the group of four. Mark the first and last measures of each ending within a section; multiple ending numbers are supported. A close repeat's count is the total number of times played: one means play once and shows no multiplier, while two means play twice and shows ×2. Older charts are upgraded to preserve their previous playback count.

The diminished naming option also applies to diminished sevenths (`dim7` or the diminished symbol with 7) and half-diminished sevenths (`m7b5` or the half-diminished symbol with 7). Symbol-style diminished marks use Leland in the editor and rendered score.

Select a chord and choose **None**, **Choke**, **Push**, or **Hold** under **Chord marking**. These options are mutually exclusive. Choke and push use Leland symbols above the chord; hold encloses it in a diamond sized to the complete chord. The editor, preview, and exports show the selected marking.

Add one callout to a section, measure, or chord using its callout checkbox. Choose **Text** or **SVG**, then choose above/below placement. Text supports multiple lines and optional boxing; SVG accepts pasted markup and has adjustable width and height in SVG units. Each callout also has X and Y offsets in SVG units (positive is right/down). Offsets are manual and can cause overlap or clipping. A section callout appears above its first row or below its last row. Chord callouts are marked by a dot in the editor and shown on hover. Long text lines wrap in the rendered score; an enabled callout must be filled in or disabled before saving.

Under **Options → Page**, add page SVGs and select a page for each. X and Y give the top-left corner as percentages of the page width and height; width and height are also page percentages. SVGs preserve their aspect ratio within that box, appear over the chart, and do not move or scale with the score. They may overlap or extend past the page edge. If the selected page no longer exists, preview and export report an error.

For either kind, use **Open SVG...** to import an SVG file, or paste a complete SVG with a `viewBox` or SVG elements such as `<path>` or `<g>` (fragments use a 0–100 coordinate system). Import replaces that item's markup; cancellation or an invalid file leaves it unchanged. SVGs are interpreted by the chart renderer: external resources and embedded images are not supported, and unsupported SVG features may be omitted. Invalid SVG is reported before saving or rendering. Preview, SVG export, and vector PDF export use the same graphics.

Choose Letter, Legal, Tabloid, or A4 paper under **Options → Page**. Charts default to one page; if the chart overflows, enable additional pages, reduce the scale percentage, or select **Fit chart to one page**. Fit ignores the percentage and additional-pages option, shrinking as needed, down to 10%. Additional pages flow automatically at measure-row boundaries.

Choose **Preview** to show the rendered pages below the chart editor. Drag the divider to resize the preview, scroll through pages, and use **Close** or **Preview** to hide it. The preview updates as you edit. Under **Export...**, choose **PDF...** for one vector PDF containing all pages, **SVG...** for scalable images, or **MIDI...** for a `.mid` file. Multi-page SVG exports create a separate file per page: the chosen filename for page one and `-2`, `-3`, etc. for subsequent pages. Existing numbered files are not overwritten; if a later page fails, the error reports how many pages were already saved. Browsers may restrict multiple downloads, so permit them and verify every file. Both preview and visual export use the same chart layout, with aligned columns within each section, a circled key, and the tempo marking. Chord glyphs, including Leland sharps and flats, are outlined for consistent rendering. Triplets and fractional time-signature beats show small notes above the chords; dotted values retain their dots. Whole-beat durations retain beat ticks when rhythm marks are needed. Custom fractional-beat durations without a supported note value can be saved but must be changed to a standard, dotted, or triplet note before preview or visual export. Incomplete measures are labeled and show their entered durations. Correct validation errors before previewing or exporting. Exporting does not save the editable chart. PNG export is not yet supported.

Choose **Export... → MusicXML...** to create a MusicXML 4.0 chord chart with rhythmic slashes rather than invented chord voicings. The file includes chord symbols, durations, section headings, key, meter, tempo, repeats, endings, coda signs, and text callouts. Chord roots and slash basses are always exported as pitches in the selected key, regardless of the number-display setting. Chord markings are exported as text directions. Incomplete measures have silent remaining time. Each section must contain a measure; unusually complex durations and repeat totals other than two inside an ending are reported when they cannot be represented. SVG graphics, callout offsets, and GigCraft page layout and spacing are not exported, and MusicXML rendering can vary between applications. Exporting does not save the editable chart.

MIDI export writes the chart's tempo, meter, chord durations, and pitches. Each chord plays its bass note (slash bass if present, otherwise the root) in C2 and C3, followed by the full chord in root position with its root in the C4 octave. Repeats and numbered endings are expanded into their playback order.

On Windows, drag **Drag MIDI** from the toolbar into a DAW or another application that accepts MIDI files. Each drag creates a temporary `.mid` file with the current chart; GigCraft keeps it until the app closes, so import it before closing GigCraft. The control is not available in the browser or on other desktop platforms. Dragging does not save the editable chart.

The editor warns before replacing unsaved edits and before closing a desktop window with unsaved edits. Browser downloads cannot be confirmed by the app, so verify the download completed; the editor will continue to show the chart as unsaved. Browser autosave and close-tab warnings are not implemented yet.

Chart documents are versioned JSON. Older charts are upgraded on open and marked unsaved. A missing key defaults to C major; a legacy minor key is converted to its relative major without changing the saved chord numbers. Save the chart to retain the upgrade. The library API validates time signatures, section labels, ending brackets, and chord durations before accepting JSON input.

## Design reference

The app structure and token-based egui theming take inspiration from [ArtCraft](https://github.com/storytold/artcraft), licensed under Apache-2.0. GigCraft's implementation and score layout are purpose-built for Nashville charts.

Music symbols use the supplied [Leland font](https://github.com/MuseScoreFonts/Leland), distributed under the SIL Open Font License 1.1. Include the upstream license and copyright notices when distributing bundled releases.
