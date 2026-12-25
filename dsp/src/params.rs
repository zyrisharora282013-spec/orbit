use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)] pub enum Output { Headphones, Speakers }
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)] pub enum Tone { Off, Balanced, Warm, Detailed }
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Params {
    pub output: Output,
    /// 3D sound on or off, and how much of it is mixed in (0..1)
    pub spatial: bool, pub depth: f32,
    /// skip the look-ahead upmixer: about 21 ms less delay
    pub low_latency: bool,
    pub surround: f32, pub height: f32, pub room: f32, pub room_size: f32, pub head: f32, pub width: f32,
    pub tone: Tone, pub tone_amount: f32,
    pub eq: [f32; 10], pub bass: f32, pub bass_punch: f32, pub clarity: f32, pub dialogue: f32,
    /// adapt by itself: more dialogue lift for speech, more space for music
    pub dynamic: bool,
    /// makes quiet parts denser so small speakers sound bigger (0..1)
    pub boost: f32,
    pub leveler: f32, pub night: bool, pub gain: f32,
    /// speakers: half the angle between them as you see them, degrees
    pub speaker_angle: f32, pub small_speakers: bool,
}
pub const EQ_FREQS: [f32; 10] = [32.0, 64.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)] pub enum Mode { Dynamic, Game, Movie, Music, Voice, Custom1, Custom2, Custom3 }
impl Mode {
    pub const ALL: [Mode; 8] = [Mode::Dynamic, Mode::Game, Mode::Movie, Mode::Music, Mode::Voice, Mode::Custom1, Mode::Custom2, Mode::Custom3];
    pub fn name(self) -> &'static str { ["Dynamic", "Game", "Movie", "Music", "Voice", "Custom 1", "Custom 2", "Custom 3"][self as usize] }
    pub fn custom(self) -> bool { self as usize >= 5 }
}
impl Default for Params { fn default() -> Self { Params { output: Output::Headphones, spatial: true, depth: 0.85, low_latency: false, surround: 0.7, height: 0.5, room: 0.35, room_size: 0.4, head: 1.0, width: 0.5,
    tone: Tone::Balanced, tone_amount: 0.5, eq: [0.0; 10], bass: 2.0, bass_punch: 0.2, clarity: 1.0, dialogue: 0.0, dynamic: false, boost: 0.0, leveler: 0.0, night: false, gain: 0.0, speaker_angle: 25.0, small_speakers: false } } }
impl Params {
    pub fn preset(m: Mode, output: Output) -> Self {
        let d = Params { output, ..Default::default() };
        let mut p = match m {
            Mode::Dynamic => Params { dynamic: true, depth: 0.6, room: 0.2, room_size: 0.3, surround: 0.55, height: 0.35, tone: Tone::Balanced, tone_amount: 0.35, bass: 2.5, clarity: 1.0, leveler: 0.35, ..d },
            // performance mode: least delay, driest and most exact placement, no adaptive tone
            Mode::Game => Params { low_latency: true, depth: 1.0, room: 0.12, room_size: 0.2, surround: 0.8, tone: Tone::Off, tone_amount: 0.4, bass: 2.0, clarity: 2.5, ..d },
            Mode::Movie => Params { depth: 1.0, room: 0.4, room_size: 0.6, surround: 0.9, height: 0.7, tone: Tone::Off, bass: 4.0, bass_punch: 0.35, dialogue: 3.5, leveler: 0.3, ..d },
            Mode::Music => Params { depth: 0.55, room: 0.2, room_size: 0.35, surround: 0.45, height: 0.3, tone: Tone::Balanced, tone_amount: 0.35, bass: 3.0, clarity: 1.5, gain: 1.5, ..d },
            Mode::Voice => Params { depth: 0.3, room: 0.0, surround: 0.2, height: 0.0, tone: Tone::Off, bass: -3.0, bass_punch: 0.0, clarity: 2.5, dialogue: 6.0, leveler: 0.8, ..d },
            _ => Params { tone: Tone::Off, ..d },
        };
        if output == Output::Speakers { p.room = 0.0; p.bass_punch = (p.bass_punch + 0.35).min(1.0); p.boost = if m == Mode::Music { 0.65 } else { 0.75 }; p.gain = 2.5; p.dialogue += 1.0; p.width = 0.7 }
        p
    }
}
