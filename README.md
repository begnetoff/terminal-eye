# EYE — Terminal Eye

EYE is a procedural biological horror engine for Linux terminals, written in Rust. The central eye follows your cursor, smaller eyes grow around it, and rare events alter the scene's anatomy and behavior. EYE renders terminal characters in ANSI TrueColor. **Ultra** mode uses eight Braille dot positions per cell, all sharing a single color.

![Central eye and dark organic tissue in Ultra mode](examples/preview.png)

_A frame generated from EYE's ANSI output with a fixed seed._

## Quick Start

You'll need Linux and Rust **1.88 or newer**. Kitty is required to open a separate window or resize the font from within EYE.

```bash
git clone https://github.com/begnetoff/terminal-eye.git
cd terminal-eye
cargo build --locked --release
./target/release/eye
```

Open a separate Kitty window with the Abomination profile and Ultra detail.

```bash
./target/release/eye --window --profile abomination --detail ultra
```

The compatibility launcher, `./eye.py --window`, runs with Python 3. To run `eye` from any directory, create a symlink in `~/.local/bin` and make sure that directory is on your `PATH`. Run these commands from the repository root.

```bash
mkdir -p "$HOME/.local/bin"
ln -s "$PWD/eye.py" "$HOME/.local/bin/eye"
eye
```

The `eye` symlink starts with Abomination and Ultra. Running the binary or `./eye.py` directly uses the defaults in `eye.conf`. Command-line options override these settings.

## Controls

| Key | Action |
|---|---|
| `D` | Cycle through **Low → Balanced → High → Extreme → Ultra** |
| `P` | Switch visual profiles |
| `R` | Switch between regular characters and Braille Microdot |
| `+` / `-` | Change the font size by 1 pt in a compatible Kitty window |
| `H` / `h` | Increase or decrease horror intensity |
| Space / click the central eye | Make the central eye blink |
| Click a smaller eye | Close it |
| `F` / `S` | Pause or toggle statistics |
| `?` | Show keyboard shortcuts |
| `Q`, `Esc`, or `Ctrl+C` | Quit and restore terminal settings |

Shortcuts use a Latin keyboard layout. In a compatible Kitty window, `D` changes both the detail preset and the font size. Other terminals manage their own font size. Use `--keep-font` to preserve the current font size.

| Detail level | Kitty font size | Renderer |
|---|---:|---|
| Low | 10 pt | Regular characters |
| Balanced | 7 pt | Regular characters |
| High | 5 pt | Regular characters |
| Extreme | 4 pt | Regular characters |
| Ultra | 4 pt | Braille Microdot 2×4 |

## Profiles and Settings

The available profiles are `nightmare`, `abomination`, `organism`, `lurker`, `abyss`, `colony`, and `minimal`. Edit [eye.conf](eye.conf) to set the profile, detail level, palette, event frequency, and other options. To use another configuration file, pass `--config PATH` or set `EYE_CONFIG`.

```bash
./target/release/eye --profile minimal --detail low --ascii
./target/release/eye --event pupil-fracture --seed 8257
./target/release/eye --diagnostics
./target/release/eye --benchmark --detail ultra --size 173x95 --frames 600
./target/release/eye --help
```

On Hyprland, desktop-wide cursor tracking and synchronization between windows use a local Unix socket. In other environments, EYE tracks the mouse within the terminal. `--no-global-cursor` and `--no-sync` turn off the respective features. `--sync-events` lets participating instances share rare events.

<details>
<summary>Event list</summary>

Event frequency depends on the profile. Use `--event` to trigger any event on demand.

| Event | What happens |
|---|---|
| `stare` | A pause ends with a stare straight at the viewer |
| `awakening` | A wave of eyes wakes up |
| `intruder` | Part of an enormous eye socket appears behind the central eye |
| `infection` | An independent eye forms inside the iris |
| `fracture` | The pupil splits into moving pieces |
| `silence` | The eyes close, leaving glimpses of reflections and tissue |
| `wrong-blink` | A strange eye flashes into view during a blink |
| `impostor` | One eye copies the central eye's movements, pupil, and blinks |
| `witness` | A faint eye in the corner makes a single sudden shift in its gaze |
| `nest` | A cluster of eyes grows in one patch of tissue |
| `refusal` | The central eye turns away from the cursor while the peripheral eyes keep tracking it |
| `watcher-behind` | Another gaze emerges behind the iris |
| `pulse` | A wave of contractions travels across the eyelids |
| `hollow` | The iris clouds over and the pupil deepens and slowly dilates |
| `migration` | A creature vanishes from one window and appears in another when both use `--sync-events` |
| `impossible-blink` | A blinking eyelid briefly reveals unfamiliar anatomy |
| `internal-observer` | An independent observer appears inside the pupil |
| `horizon` | Part of an immense eye socket appears beyond the glass |
| `wrong-direction` | The eyes fixate together in a direction unrelated to the cursor |
| `retreat` | The eyes recede into darkness and close |
| `second-layer` | A folded membrane emerges from deeper layers |
| `replacement` | An eye closes and reopens with subtle changes to its internal features |
| `inward-gaze` | The iris shifts as a diagonal membrane appears inside the eye |
| `nesting` | A colony of small eyes grows by a fold in the central eyelid |
| `dead-reflection` | The eye stays fixed while a reflection moves across it |
| `unblinking` | A prolonged stare dries the eye and ends in an unnatural blink |
| `pupil-fracture` | The pupil tears into sections that move independently |
| `false-darkness` | The scene dims and distant eyes gradually open |
| `imitation` | The eyes copy one another's gaze with staggered timing |
| `slow-turn` | The eye slowly turns to look straight ahead |
| `absence` | An eye vanishes and the surrounding tissue reacts |
| `organism` | The eyes act together and the connections between them become visible |
| `anatomical-paradox` | An open eye appears inside a closing eyelid |
| `deep-pupil` | Nested structures give the pupil an unusual sense of depth |
| `peripheral-entity` | A creature appears partly at the edge of the scene and the other eyes react |

</details>

## Development

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release
```

[Architecture](ARCHITECTURE.md) · [Benchmarks and limitations](MEASUREMENTS.md)
