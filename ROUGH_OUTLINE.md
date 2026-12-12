A rust/egui app for creating musical Nashville Number System charts

Examples of hand written real world charts provided in .\Hand_Written_Chart_Examples

Should be stand alone desktop and able to run as wasm on the web

Each file is a 'chart'. Files are saved in a text based format. Agent should help choose best way, JSON, XML, other?

---------------------------
A chart has a title, composer, preferred key, time signature, tempo marking

User can add callout notes on the score

Use the leland SMuFL compatible font for musical notations. provided in .\leland_font. 

Overall look should be smooth and look classy. Not messy hand drawn, but also not sterile and gross.

End result should be resolution independent. Saveable to PNG, JPG, SVG, PDF

The chart can be toggled to show the chord names rather than the numbers in a selected key

The user adds named sections (Intro, Verse, Chorus, Bridge, Instrumental, Outtro, Tag, Code, Turn etc) there will be a list of section names, with a toggle for abbreviations ) sections can also have superscript numbers like 1. 2 if that section is chorus 1 and 2.

Chords are entered 2 ways:
Mouse:   paletes with duration,  number: 1, (#1/b2), 2, #2/b3, 3, 4, etc,  chord
Keyboard:  Entry Mode Enabled. key 'chords'
- Alt + Number sets duration in beats, alt + shift sets fractional  1=8th, 2=16th,3=32,
- T triplet mode 
-- Number + modifiers add number on release
---Modifiers
-----Accidentals are mutually exclusive
------Shift = Sharp number 
------Ctrl  = Flat number 
---Quality
----No modifier is major
----M = minor
----S = seventh  (minor if M)
----D = dominant 7
----F = sus4
----T = sus2

Post Chord Entry
- Shift + Enter after note goes into a dedicated chord editor for that previous chord 
- Shift + Up arrow  "Hat", carrot,  strike and cut off symbol
- Shift +Right arrow  "Accent" or push
- Shift + D toggle "diamond" outline for chord
- Shift + Down Arrow, = inversion mode,   next number, shift+number, ctrl+number sets "over" chord 1/3 5/7 etc

Follow standard nashville number system layouts

8 meaures per line unless long, then 4
Underline chords in the same measure



References
https://www.sweetwater.com/insync/the-nashville-number-system-demystified/

https://musescore.org/sites/musescore.org/files/2024-07/Nashville.pdf






