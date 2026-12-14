# GigCraft TODO

Continuation checklist distilled from [DEVELOPMENT_PLAN.md](./DEVELOPMENT_PLAN.md). Checked items are implemented in the current codebase; unchecked items remain to be decided, implemented, or verified. A checked implementation item does not imply its milestone exit criteria have been met.

## 0. Resolve notation and platform questions

- [ ] Inventory every notation mark in the supplied examples; resolve unclear marks and document the catalog.
- [ ] Prioritize the MVP and agree on chord spelling, measure capacity, chord-duration defaults, and entry behavior.
- [ ] Define and test context-sensitive shortcut precedence, including `T` and `D`, modifiers, browser, and OS interactions.
- [ ] Decide how repeats, alternate endings, repeat counts, tempo changes, cues, slash rhythms, and all cataloged marks fit the chart model.
- [ ] Decide browser file workflow, autosave timing, recovery, and whether users can clear stored charts.
- [ ] Define SVG/PDF/PNG page sizing, margins, and line-break behavior; confirm JPG and dedicated print workflows remain deferred.
- [ ] Record the notation catalog, prioritized MVP, shortcut map, and decisions above.

## 1. Prove the cross-platform foundation

- [ ] Verify native and `wasm32` builds use the same Rust application and model code.
- [ ] Load Leland and verify representative SMuFL symbols render in both builds.
- [ ] Test browser file open/save, autosave/recovery, and font availability; document platform gaps.
- [ ] Compare SVG/PDF rendering options and verify a sample containing glyphs, lines, and text.
- [x] Establish the Rust/egui project structure, error reporting, and focused automated unit tests.
- [ ] Set up and verify formatting and linting checks.
- [ ] Meet the milestone exit criteria: a representative chart renders legibly on desktop and web, and the selected export path preserves symbols and text.

## 2. Define and validate the chart model

- [x] Model chart metadata: title, composer, preferred key, time signature, and tempo marking.
- [x] Model named sections, optional abbreviations, occurrence numbers, and section order.
- [x] Model measures and typed chord events, including durations, qualities, accidentals, and slash bass.
- [x] Model supported repeat and ending markers.
- [x] Add versioned JSON loading/saving, migrations, validation, and round-trip tests.
- [ ] Add/complete fixtures based on the supplied examples and cover the full agreed notation catalog.
- [ ] Meet the milestone exit criteria: supported charts round-trip without data loss and malformed or unsupported data produces actionable errors.

## 3. Deliver the first usable editor

- [x] Create, open, and save charts; edit chart metadata.
- [x] Display measures, chord placement, and section labels with adjustable score spacing.
- [x] Support mouse-based chord and duration entry.
- [x] Add selected-chord number, accidental cycling, and delete shortcuts with text-entry precedence.
- [x] Provide dotted and triplet note-value modifiers with exact duration calculation.
- [x] Automatically group consecutive triplets in threes within a measure in the editor and score.
- [ ] Add keyboard entry mode with the agreed chord/duration shortcuts.
- [x] Add multiline callout notes to sections, measures, and chords, with placement and box options.
- [x] Add mutually exclusive choke, push, and hold chord markings.
- [x] Allow selected measures to be removed and warn when ending markers need repair.
- [x] Provide chord editing and selection feedback.
- [ ] Add undo/redo.
- [x] Implement number-to-chord-name display for a selected key without changing saved Nashville-number data.
- [ ] Make context-sensitive shortcuts discoverable and ensure mouse entry remains available for every chord and notation mark.
- [ ] Meet the milestone exit criteria: create, edit, save, reopen, and perform a representative chart with mouse and keyboard.

## 4. Complete notation layout and score readability

- [x] Pack measures into rows, targeting eight per line and wrapping dense measures; support explicit line breaks.
- [x] Underline chords grouped within a measure.
- [x] Support optional vertical barlines between measures.
- [ ] Complete the notation catalog: chord grouping/underlines, duration and triplet marks, articulations, inversion, repeat signs/counts, alternate endings, section abbreviations/numbers, cues, and slash rhythms where present.
- [ ] Tune typography, spacing, alignment, and contrast against the reference charts at screen and print sizes.
- [ ] Test long titles, many sections, dense measures, narrow windows, and multi-page charts.
- [ ] Meet the milestone exit criteria: the agreed notation test set is readable without clipping or overlap at supported sizes.

## 5. Export, polish, and release

- [x] Export SVG, including multi-page output.
- [x] Export PDF, including multi-page output.
- [ ] Export PNG.
- [x] Keep preview and SVG/PDF export on the shared chart layout, with page sizing and margins.
- [x] Show import/export errors and protect unsaved edits from replacement/desktop-window closure.
- [ ] Complete keyboard-accessibility checks.
- [ ] Build native release packages and a deployable WASM web build; document known platform differences.
- [ ] Run regression checks for file compatibility, rendering snapshots, and exported output.
- [ ] Meet the release criteria: both targets reliably open/save charts and produce verified exports from the same chart.

## MVP completion checklist

- [x] Chart metadata, sections, measures, and chords.
- [ ] All notation marks cataloged from the supplied examples.
- [ ] Number/chord-name display toggle.
- [x] Mouse chord entry.
- [ ] Keyboard chord entry.
- [x] Explicit chord durations with entry defaults.
- [x] Callout notes.
- [x] Versioned JSON open/save.
- [ ] Native and web builds verified.
- [ ] Browser autosave alongside file download/upload.
- [x] SVG export.
- [x] PDF export.
- [ ] PNG export.

## Suggested next slice

Resolve and write down the remaining Milestone 0 decisions, then prioritize keyboard entry and shortcut behavior and number/chord-name display. Verify the cross-platform build and browser persistence path before treating the first vertical slice as complete.
