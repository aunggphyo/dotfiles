//! One lazy PulseAudio stream (also served by pipewire-pulse). Native I/O,
//! file decoding and persistence run off GTK's thread. No external players.
use super::*;
use std::{
    collections::VecDeque,
    ffi::{CString, c_char, c_void},
    os::unix::ffi::OsStrExt,
    ptr,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

const RATE: usize = 48000;
const BLOCK: usize = 480;
#[repr(C)]
#[derive(Default)]
struct Info {
    frames: i64,
    rate: i32,
    channels: i32,
    format: i32,
    sections: i32,
    seekable: i32,
}
#[link(name = "sndfile")]
unsafe extern "C" {
    fn sf_open(path: *const c_char, mode: i32, info: *mut Info) -> *mut c_void;
    fn sf_readf_float(file: *mut c_void, samples: *mut f32, frames: i64) -> i64;
    fn sf_close(file: *mut c_void) -> i32;
}
#[repr(C)]
struct Sample {
    format: i32,
    rate: u32,
    channels: u8,
}
#[link(name = "pulse-simple")]
unsafe extern "C" {
    fn pa_simple_new(
        server: *const c_char,
        name: *const c_char,
        direction: i32,
        device: *const c_char,
        stream: *const c_char,
        spec: *const Sample,
        map: *const c_void,
        attr: *const u32,
        error: *mut i32,
    ) -> *mut c_void;
    fn pa_simple_write(stream: *mut c_void, data: *const f32, len: usize, error: *mut i32) -> i32;
    fn pa_simple_flush(stream: *mut c_void, error: *mut i32) -> i32;
    fn pa_simple_free(stream: *mut c_void);
}
struct Output(*mut c_void);
impl Drop for Output {
    fn drop(&mut self) {
        unsafe { pa_simple_free(self.0) }
    }
}
impl Output {
    fn open() -> Option<Self> {
        // PA_SAMPLE_FLOAT32LE, PA_STREAM_PLAYBACK, default output. 20ms buffer.
        let spec = Sample {
            format: 5,
            rate: RATE as u32,
            channels: 1,
        };
        // A nonzero prebuffer restarts the stream clock after idle underruns.
        // With zero, subsequent clips can be discarded as late samples.
        let attr = [u32::MAX, 3840, 1920, 960, u32::MAX];
        // SAFETY: Pulse copies the C strings, sample spec and five-field buffer
        // attributes before returning. Only the worker owns the resulting handle.
        let p = unsafe {
            pa_simple_new(
                ptr::null(),
                c"Arch Notifications".as_ptr(),
                1,
                ptr::null(),
                c"Notification".as_ptr(),
                &spec,
                ptr::null(),
                attr.as_ptr(),
                ptr::null_mut(),
            )
        };
        (!p.is_null()).then(|| Self(p))
    }
    fn write(&self, data: &[f32]) -> bool {
        // SAFETY: the immutable slice remains live for the synchronous write.
        unsafe {
            pa_simple_write(
                self.0,
                data.as_ptr(),
                std::mem::size_of_val(data),
                ptr::null_mut(),
            ) == 0
        }
    }
}

fn decode(path: &Path) -> Option<Arc<[f32]>> {
    let metadata = path.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > 16 * 1024 * 1024 {
        return None;
    }
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut info = Info::default();
    // SAFETY: valid C path and SF_INFO, read-only handle closed on every return.
    let file = unsafe { sf_open(path.as_ptr(), 0x10, &mut info) };
    if file.is_null() {
        return None;
    }
    struct File(*mut c_void);
    impl Drop for File {
        fn drop(&mut self) {
            unsafe {
                sf_close(self.0);
            }
        }
    }
    let file = File(file);
    if !(1..=2).contains(&info.channels)
        || !(8000..=192000).contains(&info.rate)
        || info.frames <= 0
    {
        return None;
    }
    let channels = info.channels as usize;
    let frames = info.frames.min(i64::from(info.rate) * 3);
    let mut raw = vec![0.; frames as usize * channels];
    // SAFETY: interleaved buffer has frames * channels writable floats.
    let read = unsafe { sf_readf_float(file.0, raw.as_mut_ptr(), frames) };
    if read <= 0 {
        return None;
    }
    let n = read as usize * RATE / info.rate as usize;
    let mono =
        |i: usize| raw[i * channels..(i + 1) * channels].iter().sum::<f32>() / channels as f32;
    Some(
        (0..n)
            .map(|i| {
                let pos = i * info.rate as usize;
                let j = pos / RATE;
                let v = mono(j)
                    + (mono((j + 1).min(read as usize - 1)) - mono(j)) * (pos % RATE) as f32
                        / RATE as f32;
                let fade = (i.min(n - 1 - i) as f32 / 96.).min(1.);
                if v.is_finite() {
                    v.clamp(-1., 1.) * fade
                } else {
                    0.
                }
            })
            .collect(),
    )
}

#[derive(Debug)]
pub(super) struct Request {
    pub index: usize,
    pub source: Source,
    pub preview: bool,
    pub id: u32,
}
impl Request {
    fn lane(&self) -> usize {
        if self.preview {
            0
        } else {
            match EVENTS[self.index].0 {
                "volume" => 1,
                "critical" => 4,
                "screenshot" => 5,
                "reminder" => 6,
                "battery-low" | "charging" => 2,
                _ => 3,
            }
        }
    }
}
#[derive(Default)]
struct Pending {
    ledger: Option<(Vec<u8>, PathBuf)>,
    requests: [Option<Request>; 7],
    prefs: Option<Preferences>,
    reconnect: bool,
    stop_preview: bool,
}
pub(super) struct Worker {
    pending: Arc<Mutex<Pending>>,
    wake: mpsc::SyncSender<()>,
}
impl Worker {
    pub fn new(dirs: Vec<PathBuf>, prefs: Preferences) -> Self {
        let (wake, rx) = mpsc::sync_channel(1);
        let pending = Arc::new(Mutex::new(Pending::default()));
        let state = pending.clone();
        std::thread::spawn(move || run(state, rx, dirs, prefs));
        Self { pending, wake }
    }
    fn signal(&self) {
        let _ = self.wake.try_send(());
    }
    pub fn stop_preview(&self) {
        let mut pending = self.pending.lock().unwrap();
        pending.requests[0] = None;
        pending.stop_preview = true;
        drop(pending);
        self.signal();
    }
    pub fn send(&self, r: Request) {
        let lane = r.lane();
        self.pending.lock().unwrap().requests[lane] = Some(r);
        self.signal();
    }
    pub fn configure(&self, prefs: Preferences) {
        let mut state = self.pending.lock().unwrap();
        if !prefs.enabled || prefs.volume == 0 || prefs.theme == "silent" {
            state.requests = Default::default();
        }
        state.prefs = Some(prefs);
        drop(state);
        self.signal();
    }
    pub fn record(&self, data: Vec<u8>, path: PathBuf) {
        self.pending.lock().unwrap().ledger = Some((data, path));
        self.signal();
    }
    pub fn reconnect(&self) {
        self.pending.lock().unwrap().reconnect = true;
        self.signal();
    }
}

#[derive(Default)]
struct Cache(VecDeque<(PathBuf, std::time::SystemTime, Arc<[f32]>)>);
impl Cache {
    fn load(&mut self, path: PathBuf) -> Option<Arc<[f32]>> {
        let stamp = path.metadata().ok()?.modified().ok()?;
        if let Some((_, _, data)) = self.0.iter().find(|(p, t, _)| p == &path && *t == stamp) {
            return Some(data.clone());
        }
        let data = decode(&path)?;
        // At most 12 clips of 3 s mono f32 (6.6 MiB worst case).
        if self.0.len() >= 12 {
            self.0.pop_front();
        }
        self.0.push_back((path, stamp, data.clone()));
        Some(data)
    }
    fn named(&mut self, dirs: &[PathBuf], name: &str) -> Option<Arc<[f32]>> {
        if name.is_empty() || name.contains('/') {
            return None;
        }
        dirs.iter().find_map(|d| {
            ["wav", "oga", "ogg"]
                .iter()
                .find_map(|ext| self.load(d.join(format!("{name}.{ext}"))))
        })
    }
    fn resolve(
        &mut self,
        req: &Request,
        prefs: &Preferences,
        dirs: &[PathBuf],
    ) -> Option<Arc<[f32]>> {
        let event = EVENTS[req.index];
        let sounds = root().join("sounds");
        let mut fallback = event.0;
        let selected = match &req.source {
            Source::File(path) => self.load(path.clone()),
            Source::Named(name) => self.named(dirs, name),
            Source::Theme(key) => {
                fallback = key;
                if prefs.overrides.contains_key(event.0) {
                    None
                } else if prefs.theme == "system" {
                    self.named(dirs, event.3)
                } else if prefs.theme == "custom" {
                    self.named(&[sounds.join("custom")], key)
                } else {
                    None
                }
            }
        };
        selected.or_else(|| self.load(sounds.join("minimal").join(format!("{fallback}.wav"))))
    }
}
struct Voice {
    data: Arc<[f32]>,
    offset: usize,
}
fn run(
    pending: Arc<Mutex<Pending>>,
    rx: mpsc::Receiver<()>,
    dirs: Vec<PathBuf>,
    mut prefs: Preferences,
) {
    let mut cache = Cache::default();
    let mut output: Option<Output> = None;
    let mut voices: [Option<Voice>; 7] = Default::default();
    loop {
        if voices.iter().all(Option::is_none) {
            if output.is_some() {
                match rx.recv_timeout(Duration::from_secs(2)) {
                    Ok(()) => {}
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        output = None;
                        continue;
                    }
                    Err(_) => break,
                }
            } else if rx.recv().is_err() {
                break;
            }
        }
        let work = std::mem::take(&mut *pending.lock().unwrap());
        if let Some((data, path)) = work.ledger {
            if let Err(e) = runtime::save(path, data) {
                eprintln!("arch: reminder history: {e}")
            }
        }
        if work.reconnect {
            output = None;
        }
        if let Some(new) = work.prefs {
            prefs = new;
            if let Err(e) = runtime::save(config_file(), serde_json::to_vec_pretty(&prefs).unwrap())
            {
                eprintln!("arch: sound preferences: {e}")
            }
            if !prefs.enabled || prefs.volume == 0 || prefs.theme == "silent" {
                voices = Default::default();
                output = None;
                continue;
            }
        }
        if (work.stop_preview || work.requests[0].is_some())
            && voices[0].take().is_some()
            && voices.iter().all(Option::is_none)
            && let Some(out) = &output
        {
            // SAFETY: this worker exclusively owns the live stream.
            unsafe {
                pa_simple_flush(out.0, ptr::null_mut());
            }
        }
        let mut started = Vec::new();
        for (lane, req) in work.requests.into_iter().enumerate() {
            let Some(req) = req else { continue };
            voices[lane] = cache
                .resolve(&req, &prefs, &dirs)
                .map(|data| Voice { data, offset: 0 });
            if voices[lane].is_some() {
                started.push(req.id);
            }
        }
        if voices.iter().all(Option::is_none) {
            continue;
        }
        if output.is_none() {
            output = Output::open();
        }
        let Some(out) = output.as_ref() else {
            voices = Default::default();
            continue;
        };
        let mut block = [0f32; BLOCK];
        for slot in &mut voices {
            let Some(v) = slot else { continue };
            let tail = &v.data[v.offset..];
            for (x, y) in block.iter_mut().zip(tail) {
                *x += *y;
            }
            v.offset += BLOCK;
            if v.offset >= v.data.len() {
                *slot = None;
            }
        }
        for s in &mut block {
            *s = (*s * prefs.volume as f32 / 100.).tanh();
        }
        if !out.write(&block) {
            output = None;
            voices = Default::default();
        } else {
            for id in started {
                super::super::trace::mark("sound_player_started", id);
            }
        }
    }
}

#[test]
fn bundled_clips_have_exact_lengths_and_silent_edges() {
    let mut cache = Cache::default();
    for (i, ms) in [220, 350, 90, 610, 480, 460, 120, 330, 350, 500]
        .into_iter()
        .enumerate()
    {
        let path = crate::common::repo()
            .join(".config/arch/notifications/sounds/minimal")
            .join(format!("{}.wav", EVENTS[i].0));
        let data = cache.load(path.clone()).unwrap();
        assert_eq!(data.len(), ms * 48);
        assert!(data[0].abs() < 0.001 && data.last().unwrap().abs() < 0.001);
        assert!(data.iter().any(|v| v.abs() > 0.05));
        assert!(Arc::ptr_eq(&data, &cache.load(path).unwrap()));
    }
}
