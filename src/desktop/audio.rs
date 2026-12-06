use crate::common::Result;
use serde_json::json;
use std::{
    io::{self, BufRead, Write},
    process::Command,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

#[derive(Clone, Default)]
struct Player {
    status: String,
    name: String,
    artist: String,
    title: String,
}

fn select_player(output: &str) -> Player {
    let players: Vec<_> = output
        .lines()
        .filter_map(|line| {
            let fields: Vec<_> = line.splitn(4, '\t').collect();
            (fields.len() == 4).then(|| Player {
                status: fields[0].into(),
                name: fields[1].into(),
                artist: fields[2].into(),
                title: fields[3].into(),
            })
        })
        .collect();
    players
        .iter()
        .find(|p| p.status == "Playing")
        .or_else(|| players.iter().find(|p| p.status == "Paused"))
        .or_else(|| players.first())
        .cloned()
        .unwrap_or_default()
}

fn spectrum(line: &str) -> ([usize; 8], bool) {
    let mut levels = [0; 8];
    for (slot, value) in levels.iter_mut().zip(line.trim().split(';')) {
        *slot = value.parse::<usize>().unwrap_or_default().min(7);
    }
    let audible = levels.iter().any(|v| *v > 0);
    (levels, audible)
}

pub fn main() -> Result<()> {
    let state = Arc::new(Mutex::new(Player::default()));
    let worker = Arc::clone(&state);
    thread::spawn(move || {
        loop {
            let player = Command::new("timeout")
                .args([
                    "2",
                    "playerctl",
                    "--all-players",
                    "metadata",
                    "--format",
                    "{{status}}\t{{playerName}}\t{{artist}}\t{{title}}",
                ])
                .output()
                .ok()
                .filter(|out| out.status.success())
                .map(|out| select_player(&String::from_utf8_lossy(&out.stdout)))
                .unwrap_or_default();
            *worker.lock().unwrap() = player;
            thread::sleep(Duration::from_secs(1));
        }
    });

    let bars = ["⢀", "⢄", "⢆", "⢇", "⢏", "⢟", "⢿", "⣿"];
    let mut output = io::BufWriter::new(io::stdout().lock());
    // Render each spectrum sample from Cava at 30 FPS.
    for line in io::stdin().lock().lines() {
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

    #[test]
    fn prefers_playing_player_over_paused_player() {
        let player = select_player("Paused\tfirst\tArtist\tOld\nPlaying\tsecond\tOther\tNew");
        assert_eq!(player.name, "second");
        assert_eq!(player.title, "New");
        assert!(select_player("").status.is_empty());
    }
}
