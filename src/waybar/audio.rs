use crate::common::Result;
use serde_json::json;
use std::{
    io::{self, BufRead, Write},
    sync::{Arc, Mutex},
    thread,
};

use super::mpris::{self, Player};

fn spectrum(line: &str) -> ([usize; 8], bool) {
    let mut levels = [0; 8];
    for (slot, value) in levels.iter_mut().zip(line.trim().split(';')) {
        *slot = value.parse::<usize>().unwrap_or_default().min(7);
    }
    let audible = levels.iter().any(|v| *v > 0);
    (levels, audible)
}

pub fn command(args: &[String]) -> Result<()> {
    const HELP: &str = "Usage: arch audio --visualizer\n\narch audio\n└── --visualizer        Render Cava input as Waybar JSON";
    match args {
        [flag] if flag == "--visualizer" => main(),
        [] => {
            println!("{HELP}");
            Ok(())
        }
        [flag] if flag == "--help" || flag == "-h" => {
            println!("{HELP}");
            Ok(())
        }
        _ => crate::common::fail(HELP),
    }
}

pub fn main() -> Result<()> {
    render(io::stdin().lock())
}

pub fn render(input: impl BufRead) -> Result<()> {
    let state = Arc::new(Mutex::new(Player::default()));
    let worker = state.clone();
    thread::spawn(move || {
        if let Err(e) = mpris::watch(move |player| *worker.lock().unwrap() = player) {
            eprintln!("arch: media metadata unavailable: {e}");
        }
    });
    let bars = ["⢀", "⢄", "⢆", "⢇", "⢏", "⢟", "⢿", "⣿"];
    let mut output = io::BufWriter::new(io::stdout().lock());
    // Render each spectrum sample from Cava at 30 FPS.
    for line in input.lines() {
        let (levels, audible) = spectrum(&line?);
        let player = state.lock().unwrap().clone();
        let active = audible || player.status == "Playing";
        let (class, status) = if active {
            ("playing", "Playing")
        } else if player.status == "Paused" {
            ("paused", "Paused")
        } else {
            ("idle", "No audio")
        };
        let graph: String = levels.iter().map(|level| bars[*level]).collect();
        let mut tooltip = status.to_owned();
        for field in [&player.name, &player.artist, &player.title] {
            if !field.is_empty() {
                tooltip.push('\n');
                tooltip.push_str(field);
            }
        }
        let value = json!({"text": graph, "class": class, "tooltip": tooltip});
        if let Err(error) = writeln!(output, "{value}").and_then(|_| output.flush()) {
            if error.kind() == io::ErrorKind::BrokenPipe {
                return Ok(());
            }
            return Err(error.into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_malformed_spectrum_and_detects_silence() {
        assert_eq!(spectrum("0;0;0;0;0;0;0;0;"), ([0; 8], false));
        assert_eq!(spectrum("1;99;bad;3;"), ([1, 7, 0, 3, 0, 0, 0, 0], true));
    }
}
