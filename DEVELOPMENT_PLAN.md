# GigCraft Development Plan

## Product goal

Build a polished Nashville Number System chart editor that works as a standalone desktop app and in a web browser. Charts should be quick to enter, easy to read at rehearsal, portable as editable text files, and exportable without loss of quality.

The supplied handwritten charts are visual and notation references, not a requirement to reproduce handwriting. They demonstrate section labels and numbered repeats, chord groupings and underlining, repeat bars, first/second endings, slash rhythms, holds, cues, and dense or sparse measures.

## Recommended technical direction

- **Application:** Rust with `egui`/`eframe`, sharing the chart model and editor logic between native and `wasm32` builds. Pull heavily from the ArtCraft project.
- **Chart files:** Versioned JSON, parsed and written with Serde. It is human-inspectable, easy to validate, and supports structured editing better than a custom text grammar. Keep a schema version and migration path from the first saved format.
- **Rendering:** Keep notation/layout independent of UI widgets. Define a shared chart-to-layout/rendering layer, then use it for the interactive view and vector export. Prototype SMuFL glyph rendering with the supplied Leland fonts early; do not assume normal text rendering will map SMuFL code points correctly.
- **Export:** Prioritize SVG as the vector foundation, then PDF and raster PNG. Keep JPG outside the first release. Verify exported fonts/glyphs are embedded or converted appropriately and render consistently on desktop and web.
- **Font licensing:** Confirm redistribution and web-font embedding terms for the supplied Leland files before bundling them in releases.

These are recommendations to validate with small technical spikes, not binding dependency choices.

## Milestones

### 0. Resolve notation and platform questions

Before implementing the editor, agree on:

- Inventory and define every notation mark visible in the supplied examples, including any marks whose meaning is unclear. Treat that inventory as MVP scope.
- Specify chord spelling (scale degree, sharp/flat, quality, slash/over chord, inversion, no-chord) and define measure capacity from the time signature. Store explicit beats/subdivisions per chord, with agreed sensible defaults during entry.
- Define context-sensitive shortcut precedence for conflicting keys (including `T` and `D`) and test modifier/browser/OS interactions.
- Specify how repeats, alternate endings, repeat counts, tempo changes, cues, slash rhythms, and other inventoried marks fit the chart model.
- Use explicit file download/upload plus browser autosave; decide autosave timing, recovery behavior, and whether the user can clear browser-stored charts.
- Define SVG/PDF/PNG page sizing, margins, and line-break behavior. JPG and print are not first-release requirements unless later requested.

**Exit criteria:** A notation catalog covering the supplied examples, a prioritized MVP, agreed shortcut map, and written decisions for the above. Do not silently drop an example mark; explicitly resolve or document any mark that cannot be interpreted.

### 1. Prove the cross-platform foundation

- Create minimal native and `wasm32` builds using the same Rust application/model code.
- Load the Leland font and render representative SMuFL symbols in both builds.
- Test browser file open/save, autosave/recovery, and font availability; identify platform-specific gaps.
- Compare SVG/PDF rendering options and test a sample with glyphs, lines, and text.
- Establish project structure, error reporting, formatting/linting, and a small automated test setup.

**Exit criteria:** A representative chart renders legibly on desktop and web, and the selected export path preserves symbols and text.

### 2. Define and validate the chart model

- Model chart metadata: title, composer, preferred key, time signature, and tempo marking.
- Model named sections, optional abbreviations, section occurrence numbers, and section order.
- Model measures, chord events, durations, qualities, accidentals, slash/over chords, and annotations as typed data rather than display strings.
- Model repeat/ending markers and other notation supported by the MVP.
- Add JSON schema-version handling, validation, and round-trip tests with fixtures based on the supplied examples.

**Exit criteria:** Valid charts can be loaded, saved, round-tripped without data loss, and report actionable errors for malformed or unsupported data.

### 3. Deliver the first usable editor

- Add chart creation/open/save and editable chart metadata.
- Build the score view with measure boundaries, chord placement, section labels, and sensible responsive zoom.
- Support mouse entry through chord/duration palettes and keyboard entry mode.
- Add chord editing, annotations/callouts, undo/redo, and clear focus/selection feedback.
- Implement number-to-chord-name display for a selected key without changing the saved Nashville-number data.
- Make context-sensitive shortcuts discoverable, apply the agreed precedence, and ensure mouse entry remains available for every chord and notation mark.

**Exit criteria:** A user can create, edit, save, reopen, and perform a representative chart using mouse and keyboard.

### 4. Complete notation layout and score readability

- Implement measure packing and line breaking, targeting eight measures per line where practical and four when the notation is dense.
- Implement all marks in the notation catalog, including chord grouping/underlines, duration and triplet marks, chord articulations, inversion, repeat signs, alternate endings/counts, section abbreviations/numbers, cues, and slash rhythms where present.
- Tune typography, spacing, alignment, and contrast against the reference charts at screen and print sizes.
- Test long titles, many sections, dense measures, narrow windows, and charts spanning multiple pages.

**Exit criteria:** The agreed notation test set is consistently readable, with no clipped or overlapping elements at supported sizes.

### 5. Export, polish, and release

- Export SVG, PDF, and PNG.
- Keep export layout consistent with the on-screen score while offering page sizing and margins.
- Add import/export error messages, unsaved-change protection, and keyboard-accessibility checks.
- Build native release packages and a deployable WASM web build; document known platform differences.
- Run regression checks for file compatibility, rendering snapshots, and exported output.

**Exit criteria:** Release candidates open and save charts reliably on both targets and produce verified exports from the same chart.

## MVP scope

Include: chart metadata, sections, measures and chords, all notation marks cataloged from the supplied examples, number/chord-name display toggle, mouse and keyboard chord entry, explicit chord durations with entry defaults, callout notes, versioned JSON open/save, native and web builds, browser autosave alongside file download/upload, and SVG/PDF/PNG export.

Defer: notation not present in the supplied examples, configurable shortcut profiles, collaboration/cloud sync, MIDI playback, JPG export, and dedicated print workflows beyond PDF.

## Verification strategy

- **Model tests:** JSON round trips, schema upgrades, duration arithmetic, chord spelling/transposition, section numbering, and invalid input.
- **Editor tests:** chord-entry modifier combinations and agreed context-sensitive shortcuts, undo/redo, and selection/focus behavior.
- **Rendering tests:** golden examples covering every item in the notation catalog, including sparse and dense measures.
- **Platform checks:** compile and smoke-test both native and WASM builds; exercise browser file open/save, autosave/recovery, and font loading.
- **Export checks:** compare SVG/PDF/PNG output for glyph presence, clipping, page breaks, and visual consistency at multiple resolutions.
- **Manual acceptance:** reproduce a small set of supplied examples and check them at rehearsal-screen and print sizes.

## Primary risks and mitigations

| Risk | Mitigation |
|---|---|
| SMuFL glyphs or Leland font render differently across egui, browser, and export backends | Validate font/glyph support in Milestone 1; keep rendering behind a shared abstraction and add cross-target fixtures. |
| Shortcut assignments conflict or are ambiguous | Define context-sensitive precedence before implementation; test modifier combinations on desktop and web; ensure mouse entry remains available. |
| Free-form chord strings make editing, transposition, and validation brittle | Store typed chord components and derive display text from them. |
| Measure packing and page breaks become difficult as charts grow | Make layout a separate, testable stage; use dense reference examples as regression fixtures. |
| Browser persistence and font distribution differ from desktop | Decide file workflow and font licensing early; test browser save/download and font packaging in the initial spike. |

## Suggested first implementation slice

Start with Milestones 0–2, then build one vertical slice: create a chart with metadata, add two sections and several measures, enter chords with explicit durations, save/reopen JSON, and render the result in both native and WASM builds. Use a representative sample from the notation catalog to validate the highest-risk model, font, and platform assumptions before implementing the full catalog.
