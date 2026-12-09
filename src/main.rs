mod anatomy;
mod behavior;
mod config;
mod director;
mod events;
mod geom;
mod input;
mod ipc;
mod kitty;
mod microdot;
mod platform;
mod render;
mod scene;
mod tissue;

use config::{Detail, Options, Profile};
use geom::{Point, View, hash};
use input::{Command as Key, Input};
use ipc::Link;
use platform::Terminal;
use scene::{Pulse, Scene};
use std::{
    env, fs, io,
    os::unix::process::CommandExt,
    process::Command,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

fn main() {
    if let Err(error) = run() {
        eprintln!("EYE: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args == ["--broker"] {
        return ipc::broker().map_err(Into::into);
    }
    let opts = Options::parse(&args)?;
    if opts.help {
        print!("{}", config::HELP);
        return Ok(());
    }
    let settings = opts.settings()?;
    if opts.window {
        let executable = env::current_exe()?;
        let font = format!("font_size={}", settings.font);
        let mut kitty = Command::new("kitty");
        kitty.args(["--class", "ascii-eye", "-o", &font]);
        kitty::configure_launch(&mut kitty);
        // Monospace default remains the user's selection; Braille uses an installed
        // single-cell font explicitly, if it exists, without changing global settings.
        if std::process::Command::new("fc-match")
            .args(["-f", "%{family}", "JetBrainsMono Nerd Font"])
            .output()
            .is_ok_and(|o| {
                o.status.success()
                    && String::from_utf8_lossy(&o.stdout).contains("JetBrainsMono Nerd Font")
            })
        {
            kitty.args(["-o", "symbol_map=U+2800-U+28FF JetBrainsMono Nerd Font"]);
        }
        let error = kitty
            .arg(executable)
            .args(args.iter().filter(|arg| *arg != "--window"))
            .exec();
        return Err(format!("Kitty: {error}").into());
    }
    let view = opts
        .size
        .map_or_else(platform::terminal_size, |(x, y)| View::new(x, y, 0, 0));
    if opts.diagnostics {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "term": env::var("TERM").ok(),
                "cols": view.cols, "rows": view.rows, "cell_width_over_height": view.aspect,
                "wayland": env::var_os("WAYLAND_DISPLAY").is_some(),
                "hyprland_ipc": ipc::hypr_path().is_some(),
                "window_tag_supported": ipc::can_tag(),
                "local_mouse": "SGR 1006", "reference_color": "RGB foreground",
                "profile": settings.art.profile.name(), "detail": settings.art.detail.name(),
                "font_pt_in_own_kitty": settings.font, "fps_limit": settings.fps,
                "renderer": if settings.art.microdot() { "microdot" } else { "ascii" },
                "owned_kitty_control": kitty::Control::discover().is_some(),
                "cells": view.cols * view.rows, "dot_positions": if settings.art.microdot() { view.cols * view.rows * 8 } else { 0 },
                "strict_ascii": settings.art.ascii, "eco": settings.eco,
                "global_cursor": settings.global, "sync": settings.sync, "shared_events": settings.sync_events,
                "profiles": Profile::ALL.iter().map(|x| x.name()).collect::<Vec<_>>(),
                "details": Detail::ALL.iter().map(|x| x.name()).collect::<Vec<_>>(),
                "archetypes": config::Archetype::ALL.iter().map(|x| x.name()).collect::<Vec<_>>(),
                "events": config::EventKind::ALL.iter().map(|x| x.name()).collect::<Vec<_>>(),
            }))?
        );
        return Ok(());
    }
    let seed = opts.seed.unwrap_or_else(|| {
        if opts.benchmark || opts.capture.is_some() {
            return 8257;
        }
        let clock = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64;
        hash(clock ^ u64::from(std::process::id()))
    });
    if opts.benchmark || opts.capture.is_some() {
        let view = if opts.size.is_some() {
            view
        } else {
            View::new(160, 62, 0, 0)
        };
        return Ok(offline(&opts, settings.art, view, seed)?);
    }
    interactive(opts, settings, seed)?;
    Ok(())
}

fn synthetic(t: f32, view: View) -> Point {
    view.center()
        + Point::new(
            view.cols as f32 * 0.37 * (t * 0.61 + 0.38).sin(),
            view.rows as f32 * 0.27 * (t * 0.83 - 0.7).cos(),
        )
}

fn offline(opts: &Options, art: config::Art, view: View, seed: u64) -> io::Result<()> {
    let mut scene = Scene::new(view, art, seed, true, opts.archetype);
    let target = opts
        .at
        .unwrap_or(if opts.event.is_some() { 5.8 } else { 22.5 });
    let count = opts.frames.unwrap_or(1300);
    if let Some(event) = opts.event {
        scene.start_event(event, 0., true, false);
        if event == config::EventKind::Migration && opts.capture.is_some() && target >= 6.0 {
            // In a standalone capture, the late phase shows the receiving window.
            scene = Scene::new(view, scene.art.clone(), seed, true, opts.archetype);
            scene.start_event(event, 0., true, true);
        }
    }
    const STEP: f32 = 1. / 30.;
    if let Some(path) = &opts.capture {
        let samples = (target / STEP).ceil() as u32;
        for tick in 0..=samples {
            let t = (tick as f32 * STEP).min(target);
            scene.step(t, STEP, Some(synthetic(t, view)));
        }
        let _ = scene.draw(target, None);
        return fs::write(path, scene.capture());
    }
    scene.timings = Some([0.; 4]);
    let mut logic_us = 0.;
    let mut duration_us = Vec::with_capacity(count);
    let mut prepared = 0;
    let mut changed = 0;
    let mut bytes = 0;
    let mut updates = 0;
    let mut peak = 0;
    let start = Instant::now();
    for i in 0..count {
        let start = Instant::now();
        let t = i as f32 * STEP;
        scene.step(t, STEP, Some(synthetic(t, view)));
        logic_us += start.elapsed().as_secs_f64() * 1e6;
        let (_, stats) = scene.draw(t, None);
        duration_us.push(start.elapsed().as_secs_f64() * 1_000_000.);
        prepared += stats.prepared;
        changed += stats.changed;
        bytes += stats.bytes;
        updates += usize::from(stats.bytes > 0);
        peak = peak.max(scene.population());
    }
    let elapsed = start.elapsed().as_secs_f64();
    let average = duration_us.iter().sum::<f64>() / count as f64;
    duration_us.sort_unstable_by(f64::total_cmp);
    let percentile = |p: f64| duration_us[((count - 1) as f64 * p).round() as usize];
    let phase = scene.timings.unwrap();
    let (eye_cells, eye_dots) = scene.main_cells();
    println!(
        "{}",
        serde_json::json!({
            "seed": seed, "profile": scene.art.profile.name(), "detail": scene.art.detail.name(),
            "cols": view.cols, "rows": view.rows, "frames": count, "windows": 0,
            "simulation_seconds": count as f32 * STEP, "wall_seconds": elapsed,
            "mean_frame_us": average, "p95_frame_us": percentile(0.95), "p99_frame_us": percentile(0.99),
            "mean_logic_us":logic_us/count as f64,"mean_tissue_us":phase[0]/count as f64,
            "mean_anatomy_us":phase[1]/count as f64,"mean_composition_us":phase[2]/count as f64,"mean_diff_us":phase[3]/count as f64,
            "main_eye_cells":eye_cells,"main_eye_lit_dots":eye_dots,
            "frames_per_wall_second": count as f64 / elapsed, "nonempty_frames": updates,
            "mean_cells_prepared": prepared as f64 / count as f64, "mean_cells_updated": changed as f64 / count as f64,
            "terminal_bytes_theoretical": bytes, "peak_eyes": peak,
        })
    );
    Ok(())
}

fn cycle<T: Copy + PartialEq>(values: &[T], value: T) -> T {
    let i = values.iter().position(|v| *v == value).unwrap_or(0);
    values[(i + 1) % values.len()]
}

struct Rate {
    cursor: f32,
    logic: f32,
    draw: f32,
}
fn rate(
    cap: f32,
    eco: bool,
    visible: bool,
    focused: bool,
    moving: bool,
    still: f32,
    quiet: bool,
) -> Rate {
    if !visible && eco {
        return Rate {
            cursor: 4.,
            logic: 5.,
            draw: 0.,
        };
    }
    if !eco {
        return Rate {
            cursor: 38.,
            logic: 54.,
            draw: cap,
        };
    }
    if moving {
        return Rate {
            cursor: 50.,
            logic: 55.,
            draw: cap,
        };
    }
    if !quiet {
        return Rate {
            cursor: 21.,
            logic: 36.,
            draw: cap.min(if focused { 27. } else { 19. }),
        };
    }
    let (cursor, logic, draw) = if still < 3.2 {
        (25., 30., if focused { 23. } else { 14. })
    } else if still < 14. {
        (17., 19., if focused { 12. } else { 8. })
    } else if still < 45. {
        (11., 10., if focused { 5. } else { 4. })
    } else {
        (6., 7., 2.)
    };
    Rate {
        cursor,
        logic,
        draw: cap.min(draw),
    }
}

fn choose_pointer(view: View, t: f32, input: &Input, desktop: Option<Point>) -> Option<Point> {
    if let Some(local) = input.point {
        if t - input.moved < 0.17 {
            return Some(local);
        }
        if desktop.is_none_or(|p| {
            p.x >= 0. && p.x < view.cols as f32 && p.y >= 0. && p.y < view.rows as f32
        }) {
            return Some(local);
        }
    }
    desktop
}

fn interactive(opts: Options, mut settings: config::Settings, seed: u64) -> io::Result<()> {
    platform::install_signals();
    let mut link = Link::new(&settings);
    let mut term = Terminal::open(link.title())?;
    let mut control = if opts.keep_font {
        None
    } else {
        kitty::Control::discover().or_else(kitty::Control::discover_existing)
    };
    if let Some(c) = control.as_mut()
        && c.begin(&mut term, settings.font).is_err()
    {
        control = None;
    }
    let mut view = platform::terminal_size();
    let kitty = ipc::can_tag();
    let mut scene = Scene::new(view, settings.art.clone(), seed, kitty, opts.archetype);
    if let Some(kind) = opts.event {
        scene.start_event(kind, 0., true, false);
    }

    let start = Instant::now();
    let mut last_wall = start;
    let mut elapsed = 0f32;
    let mut last_logic = 0f32;
    let mut next_logic = start;
    let mut next_draw = start;
    let mut last_draw = None;
    let mut next_size = start + Duration::from_millis(500);
    let mut next_ipc = start;
    let mut hidden = false;
    let mut pause = false;
    let mut stats = false;
    let mut status: Option<(String, f32)> = if control.is_none() {
        Some((
            if opts.keep_font {
                "Current terminal font kept".into()
            } else {
                "External terminal: font control unavailable".into()
            },
            3.0,
        ))
    } else {
        None
    };
    let mut manual_font: Option<f32> = None;
    let mut manual_renderer: Option<config::RendererKind> = None;
    let mut manual_horror: Option<f32> = None;
    let mut need_frame = true;
    let mut input = Input::default();
    let mut ready = Vec::with_capacity(2);
    let mut bytes = [0; 2048];
    let mut overlay = String::with_capacity(144);
    let mut frames = 0u32;
    let mut sum_us = 0.0f64;
    let mut sum_bytes = 0;
    let mut summary = (0, 0.0, 0);
    let mut last_stat = start;
    let mut measured_frames = 0usize;
    let mut emitted_frames = 0usize;
    let mut measured_us = 0f64;
    let mut measured_bytes = 0usize;
    let mut measured_cells = 0usize;
    let mut measured_prepared = 0usize;
    let mut durations: Vec<f64> = Vec::new();
    if opts.metrics.is_some() {
        durations.reserve(4096);
    }
    let mut peak_eyes = scene.population();

    while !platform::stopping() {
        let before = Instant::now();
        let next = next_logic.min(next_draw).min(next_size).min(next_ipc);
        let timeout = next
            .saturating_duration_since(before)
            .min(Duration::from_millis(if input.waiting() {
                24
            } else {
                200
            }));
        let fds = [libc::STDIN_FILENO, link.fd().unwrap_or(-1)];
        platform::wait_readable(&fds, timeout, &mut ready)?;
        if platform::stopping() {
            break;
        }
        let wall = Instant::now();
        let wall_seconds = wall.duration_since(start).as_secs_f32();
        if !pause {
            elapsed += wall.duration_since(last_wall).as_secs_f32().min(0.27);
        }
        last_wall = wall;

        if platform::suspend_requested() {
            if let Some(c) = control.as_ref() {
                c.restore();
            }
            term.suspend()?;
            if let Some(c) = control.as_mut()
                && c.begin(&mut term, settings.font).is_err()
            {
                control = None;
            }
            view = platform::terminal_size();
            input.point = None;
            last_wall = Instant::now();
            scene.update_layout(view, settings.art.clone());
            need_frame = true;
        }
        if ready.contains(&libc::STDIN_FILENO) {
            match Terminal::read(&mut bytes) {
                Ok(0) => break,
                Ok(n) => input.feed(&bytes[..n], wall_seconds),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        } else if input.waiting() {
            input.feed(&[], wall_seconds);
        } else {
            input.commands.clear();
        }

        let mut stop = false;
        for &key in &input.commands {
            match key {
                Key::Quit => {
                    stop = true;
                    break;
                }
                Key::Blink => {
                    scene.blink(elapsed, false);
                    next_logic = wall;
                    need_frame = true;
                }
                Key::Click(p) => {
                    scene.click(p, elapsed);
                    need_frame = true;
                }
                Key::Pause => {
                    pause = !pause;
                    next_logic = wall;
                    need_frame = true;
                }
                Key::Stats => {
                    stats = !stats;
                    need_frame = true;
                }
                Key::Help => {
                    status = Some((
                        "q/Esc quit · d detail · r renderer · +/- font · h/H horror · p profile · f pause · s stats"
                            .into(),
                        wall_seconds + 5.,
                    ));
                    need_frame = true;
                }
                Key::Profile
                | Key::Detail
                | Key::Renderer
                | Key::FontUp
                | Key::FontDown
                | Key::HorrorUp
                | Key::HorrorDown => {
                    let profile = if key == Key::Profile {
                        cycle(Profile::ALL, settings.art.profile)
                    } else {
                        settings.art.profile
                    };
                    let detail = if key == Key::Detail {
                        cycle(Detail::ALL, settings.art.detail)
                    } else {
                        settings.art.detail
                    };
                    if key == Key::Detail {
                        manual_font = None;
                        manual_renderer = None;
                    }
                    if key == Key::Renderer {
                        manual_renderer = Some(if settings.art.microdot() {
                            config::RendererKind::Ascii
                        } else {
                            config::RendererKind::Microdot
                        });
                    }
                    if matches!(key, Key::FontUp | Key::FontDown) {
                        let change = if key == Key::FontUp { 1.0 } else { -1.0 };
                        manual_font = Some((settings.font + change).clamp(4., 24.));
                    }
                    if matches!(key, Key::HorrorUp | Key::HorrorDown) {
                        let change = if key == Key::HorrorUp { 0.1 } else { -0.1 };
                        manual_horror = Some((settings.art.horror + change).clamp(0., 1.));
                    }
                    if key == Key::Profile {
                        manual_horror = None;
                    }
                    let proposed = if matches!(key, Key::Detail | Key::Profile) {
                        opts.with_profile_detail(profile, detail)
                    } else {
                        Ok(settings.clone())
                    };
                    if let Ok(mut fresh) = proposed {
                        if key == Key::Detail {
                            fresh.font = detail.font();
                            fresh.art.renderer = if detail == Detail::Ultra {
                                config::RendererKind::Microdot
                            } else {
                                config::RendererKind::Ascii
                            };
                        } else if key == Key::Profile {
                            fresh.font = settings.font;
                            fresh.art.renderer = settings.art.renderer;
                            fresh.art.ascii = settings.art.ascii;
                        }
                        if let Some(font) = manual_font {
                            fresh.font = font;
                        }
                        if let Some(renderer) = manual_renderer {
                            fresh.art.renderer = renderer;
                            if renderer == config::RendererKind::Microdot {
                                fresh.art.ascii = false;
                            }
                        }
                        if let Some(horror) = manual_horror {
                            fresh.art.horror = horror;
                        }
                        let mut note = "";
                        // Only a launch owned by this EYE may change its font. No unrelated Kitty.
                        if (fresh.font - settings.font).abs() >= 0.01 {
                            if let Some(control) = &control {
                                match control.resize(fresh.font) {
                                    Ok((measured, changed)) => {
                                        if measured != view {
                                            input.point = None;
                                        }
                                        view = measured;
                                        if !changed {
                                            note = " (same cell metrics)";
                                        }
                                    }
                                    Err(_) => {
                                        note = " (font control failed)";
                                        fresh.font = settings.font;
                                        view = platform::terminal_size();
                                    }
                                }
                            } else {
                                note = " (font unavailable)";
                            }
                        } else if control.is_none()
                            && matches!(key, Key::Detail | Key::FontUp | Key::FontDown)
                        {
                            note = " (font unavailable)";
                        }
                        // Rebuild only after Kitty acknowledged and PTY was sampled. Scene state stays.
                        if key != Key::HorrorUp && key != Key::HorrorDown {
                            scene.update_layout(view, fresh.art.clone());
                        } else {
                            scene.set_horror(fresh.art.horror);
                        }
                        settings = fresh;
                        let mode = if settings.art.microdot() {
                            "microdot"
                        } else {
                            "ascii"
                        };
                        let text = if matches!(key, Key::HorrorUp | Key::HorrorDown) {
                            format!("Horror: {:.0}%", settings.art.horror * 100.)
                        } else if matches!(key, Key::FontUp | Key::FontDown) {
                            format!(
                                "Font: {:.1} pt | {}x{}{}",
                                settings.font, view.cols, view.rows, note
                            )
                        } else {
                            format!(
                                "{} / {} | {}x{} | {}{}",
                                profile.name(),
                                detail.name(),
                                view.cols,
                                view.rows,
                                mode,
                                note
                            )
                        };
                        status = Some((text, wall_seconds + 3.0));
                        need_frame = true;
                        next_draw = Instant::now();
                    }
                }
            }
        }
        if stop {
            break;
        }
        if platform::resized() || wall >= next_size {
            next_size = wall + Duration::from_millis(520);
            let measured = platform::terminal_size();
            if measured != view {
                view = measured;
                input.point = None;
                scene.update_layout(view, settings.art.clone());
                need_frame = true;
            }
        }

        let active_input = wall_seconds - input.moved <= 0.16;
        let wait = rate(
            settings.fps as f32,
            settings.eco,
            !hidden,
            input.focused,
            active_input || scene.mouse.still < 0.18,
            scene.mouse.still,
            scene.quiet(elapsed),
        );
        if wall >= next_ipc || link.fd().is_some_and(|fd| ready.contains(&fd)) {
            link.update(wall, input.focused, active_input);
            if let Some(item) = link.incoming.take() {
                match item {
                    Pulse::Blink => scene.blink(elapsed, true),
                    Pulse::Migration(entity) => {
                        scene.receive_migration(entity, elapsed + 0.055 * (seed % 11) as f32)
                    }
                    Pulse::Event(kind) => {
                        scene.start_event(kind, elapsed + 0.055 * (seed % 11) as f32, false, true)
                    }
                }
                next_logic = wall;
                need_frame = true;
            }
            let covered = link.latest.visible() == Some(false) && settings.eco;
            if hidden && !covered {
                need_frame = true;
                next_logic = wall;
            }
            hidden = covered;
            scene.remote = link.latest.neighbor(view);
            scene.peers = link.latest.count;
            next_ipc = wall + Duration::from_secs_f32(wait.cursor.recip());
        }
        if active_input && !pause {
            // Wake the scheduler without redisplaying on every mouse packet.
            next_logic = next_logic.min(wall + Duration::from_millis(12));
            next_draw = next_draw.min(wall);
        }
        if wall >= next_logic {
            if !pause {
                let dt = (elapsed - last_logic).clamp(0., 0.24);
                scene.step(
                    elapsed,
                    dt,
                    choose_pointer(view, wall_seconds, &input, link.latest.position(view)),
                );
                last_logic = elapsed;
            }
            if let Some(item) = scene.outgoing.take() {
                link.send(item);
            }
            next_logic = wall
                + Duration::from_secs_f32(if pause {
                    3.0f32.recip()
                } else {
                    wait.logic.recip()
                });
        }

        if wall.duration_since(last_stat) >= Duration::from_secs(1) {
            summary = (frames, sum_us / f64::from(frames.max(1)), sum_bytes);
            sum_us = 0.;
            frames = 0;
            sum_bytes = 0;
            last_stat = wall;
        }
        if need_frame {
            next_draw = next_draw.min(wall);
        }
        if let Some(last) = last_draw {
            next_draw =
                next_draw.max(last + Duration::from_secs_f32((settings.fps as f32).recip()));
        }
        if wall >= next_draw && !hidden {
            use std::fmt::Write as _;
            overlay.clear();
            if !view.usable {
                overlay.push_str("Resize terminal");
            } else if stats {
                let _ = write!(
                    overlay,
                    "{}x{} | {} fps | {:.0} us | {} B/s | {} eyes | {} peers | {} IPC",
                    view.cols,
                    view.rows,
                    summary.0,
                    summary.1,
                    summary.2,
                    scene.population(),
                    scene.peers,
                    link.latest.cursor_queries
                );
            } else if let Some((text, until)) = &status {
                if wall_seconds < *until {
                    overlay.push_str(text);
                } else {
                    status = None;
                }
            }
            let began = Instant::now();
            let (frame, statistics) =
                scene.draw(elapsed, (!overlay.is_empty()).then_some(overlay.as_str()));
            let micros = began.elapsed().as_secs_f64() * 1_000_000.;
            sum_us += micros;
            if opts.metrics.is_some() {
                let n = measured_frames;
                if durations.len() < 4096 {
                    durations.push(micros);
                } else {
                    durations[n % 4096] = micros;
                }
                measured_us += micros;
                measured_bytes += statistics.bytes;
                measured_cells += statistics.changed;
                measured_prepared += statistics.prepared;
                measured_frames += 1;
                emitted_frames += usize::from(statistics.bytes > 0);
            }
            sum_bytes += statistics.bytes;
            frames += 1;
            term.write(frame)?;
            peak_eyes = peak_eyes.max(scene.population());
            last_draw = Some(wall);
            need_frame = false;
            next_draw = wall
                + Duration::from_secs_f32(if pause {
                    0.28
                } else {
                    wait.draw.max(2.).recip()
                });
        } else if hidden {
            next_draw = wall + Duration::from_millis(260);
        }
    }
    if let Some(path) = opts.metrics {
        durations.sort_by(f64::total_cmp);
        let percentile = |p: f64| -> f64 {
            if durations.is_empty() {
                0.
            } else {
                durations[((durations.len() - 1) as f64 * p).round() as usize]
            }
        };
        let seconds = start.elapsed().as_secs_f64().max(0.001);
        let n = measured_frames.max(1) as f64;
        let (eye_cells, eye_dots) = scene.main_cells();
        let value = serde_json::json!({
            "profile":settings.art.profile.name(),"detail":settings.art.detail.name(),
            "renderer":if settings.art.microdot() {"microdot"}else{"ascii"},
            "requested_font_pt":settings.font,"kitty_owned":control.as_ref().is_some_and(kitty::Control::is_owned),"kitty_font_control":control.is_some(),"kitty_in_place":control.as_ref().is_some_and(|c|!c.is_owned()),
            "cols":view.cols,"rows":view.rows,"total_cells":view.cols*view.rows,
            "effective_dot_positions":if settings.art.microdot(){view.cols*view.rows*8}else{0},
            "main_eye_cells":eye_cells,"main_eye_lit_dots":eye_dots,"peak_eyes":peak_eyes,
            "wall_seconds":seconds,"frames_prepared":measured_frames,"nonempty_frames":emitted_frames,
            "fps":emitted_frames as f64/seconds,"prepared_fps":measured_frames as f64/seconds,
            "mean_frame_us":measured_us/n,"p95_frame_us":percentile(0.95),"p99_frame_us":percentile(0.99),
            "percentile_samples":durations.len(),"mean_cells_prepared":measured_prepared as f64/n,
            "mean_cells_updated":measured_cells as f64/n,"terminal_bytes":measured_bytes,
            "terminal_bytes_per_second":measured_bytes as f64/seconds
        });
        fs::write(path, serde_json::to_string_pretty(&value)?)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cpu_budget_paces_hidden_and_idle_windows() {
        assert_eq!(rate(40., true, false, true, false, 0., false).draw, 0.);
        assert_eq!(rate(40., true, true, true, true, 0., false).draw, 40.);
        assert_eq!(rate(40., true, true, false, false, 60., true).draw, 2.);
    }
}
