<p align="center"><img src="docs/banner.png" alt="Orbit: 3D sound for the headphones and speakers you already own"></p>

Orbit is a free Windows app that turns everything you play into 3D sound. It works with songs, films, videos and games, on any headphones or speakers. There is no driver, no account and no subscription.

![Orbit in Dynamic mode](docs/dynamic.png)

## Modes

| Mode | What it does |
| --- | --- |
| **Dynamic** | Tells speech from music and adapts by itself |
| **Game** | Exact positions and the least delay, with Performance mode |
| **Movie** | A big room, deep bass and clear dialogue |
| **Music** | A wide stage that keeps the song as it was mixed |
| **Voice** | Speech up front, everything else held back |
| **Custom 1 to 3** | 10-band equalizer, surround virtualizer and volume leveler |

Orbit can pick the mode for you: Music for Spotify, Movie for Netflix, Game for Steam, Epic, Roblox and GTA V, and Dynamic for YouTube.

## More

- **Smart equalizer:** Detailed, Balanced or Warm.
- **Headphone correction:** 8,850 measured curves from AutoEq.
- **Hearing tune:** 14 quiet tones that adjust each ear to what you hear. It is not a medical test.
- **Laptop speakers:** crosstalk cancellation, bass harmonics and more loudness without clipping.
- **Compare:** hold it to hear the original at the same loudness.
- **Follows your devices:** headphones when connected, speakers when not. Picking another output in Windows moves Orbit there too.

| Music | Custom |
| --- | --- |
| ![Music mode](docs/music.png) | ![Custom mode](docs/custom.png) |

## Install

1. Download `Orbit.exe` from [Releases](../../releases). Windows may warn about an unknown publisher, because the file is not signed.
2. In Windows sound settings, turn off spatial sound for your device, or the 3D effect is applied twice.
3. Open Orbit and switch it on.

You need Windows 10 or 11 and a second sound output for Orbit to listen in on. A virtual one is best, such as Steam Streaming Speakers or a virtual cable.

## How it works

Orbit makes a silent output the Windows default, captures what programs play into it, processes that sound and plays it on your real device. Turning Orbit off puts your default back. If Orbit crashes, a small guard process does the same. `Orbit.exe --restore` does it by hand.

The engine splits stereo into a surround bed, places it around you with measured head responses (HRTF) and a room model, then applies tone, dialogue, loudness and a true-peak limiter.

| Measured | Result |
| --- | --- |
| Delay on the test PC | about 41 ms in Game, 63 ms in Dynamic |
| Distortion at 1 kHz | 0.0002% |
| Highest true peak when pushed hard | -0.96 dBFS |

## Limits

- Dolby Atmos tracks play as ordinary stereo or surround. Orbit does not decode Atmos objects or send Atmos over HDMI.
- Bluetooth adds its own delay, which no app can remove.

## Build

```
cargo build --release -p orbit
cargo test --release -p orbit-dsp
```

## Credits

- Head responses: MIT KEMAR measurements by Bill Gardner and Keith Martin, MIT Media Lab
- Headphone curves: [AutoEq](https://github.com/jaakkopasanen/AutoEq) by Jaakko Pasanen, MIT License
- Full licence texts: [THIRD-PARTY.txt](THIRD-PARTY.txt)
- Built with [egui](https://github.com/emilk/egui), [wasapi-rs](https://github.com/HEnquist/wasapi-rs) and [RealFFT](https://github.com/HEnquist/realfft)

Orbit is an independent project, written from scratch. It is not affiliated with or endorsed by Dolby Laboratories. Dolby and Dolby Atmos are trademarks of Dolby Laboratories.
