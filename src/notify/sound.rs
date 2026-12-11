//! Existing sound files/players, dispatched immediately on GIO's worker pool.
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex},
};

#[derive(Default)]
pub struct Sounds {
    paths: Arc<Mutex<HashMap<String, PathBuf>>>,
    playing: Arc<Mutex<HashSet<String>>>,
}
impl Sounds {
    pub fn play(&self, kind: String, file: Option<String>, id: u32) {
        let key = file.clone().unwrap_or_else(|| kind.clone());
        if id == 0 && !self.playing.lock().unwrap().insert(key.clone()) {
            return;
        }
        let paths = self.paths.clone();
        let playing = self.playing.clone();
        // Start the worker now, before GTK constructs a notification card. Only
        // its completion is awaited by the main context; playback never blocks it.
        let worker = gio::spawn_blocking(move || {
            let cached = paths
                .lock()
                .unwrap()
                .get(&key)
                .cloned()
                .filter(|p| p.is_file());
            let path = cached.or_else(|| {
                if let Some(file) = file {
                    let p = PathBuf::from(file);
                    p.is_file().then_some(p)
                } else {
                    crate::workflows::sound_path(&kind).ok()
                }
            });
            if let Some(path) = path {
                let mut cache = paths.lock().unwrap();
                if cache.len() >= 32 && !cache.contains_key(&key) {
                    cache.clear();
                }
                cache.insert(key.clone(), path.clone());
                drop(cache);
                super::trace::mark("sound_start_request", id);
                if let Ok(mut child) = crate::workflows::play_sound_file(&path) {
                    super::trace::mark("sound_player_started", id);
                    let _ = child.wait();
                }
            }
            if id == 0 {
                playing.lock().unwrap().remove(&key);
            }
        });
        gio::glib::spawn_future_local(async move {
            let _ = worker.await;
        });
    }
}
