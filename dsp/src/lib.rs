//! Orbit sound engine. Original implementation; runs at 48 kHz, f32.
pub mod biquad;
pub mod fir;
pub mod hrtf;
pub mod upmix;
pub mod tone;
pub mod speaker;
pub mod headphones;
pub mod params;
pub mod engine;
pub mod stream;
pub const FS: f32 = 48000.0;
#[inline] pub fn db(x: f32) -> f32 { 10f32.powf(x / 20.0) }
#[inline] pub fn to_db(x: f32) -> f32 { 20.0 * x.max(1e-9).log10() }
