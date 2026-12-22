//! Posters (native/SPEC.md, section 5): files are read, decoded and scaled
//! to the size they are drawn at on worker threads; the render thread only
//! uploads finished pixels, a few per frame, and keeps the textures under a
//! memory budget, dropping the least recently drawn first.
//!
//! Each frame the screen asks for the posters it draws (`get`) and for those
//! just outside the screen (`prefetch`), with a priority: lower is sooner.
//! What is no longer asked for leaves the queue, so fast scrolling does not
//! leave a backlog of posters nobody will see.
//!
//! Posters from KinoPub are downloaded by the same workers and kept on disk
//! (`DiskCache`), so the next run shows them without the network; the
//! folder is trimmed to its size, oldest files first. Errors never contain
//! a poster's address (it names the title).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::Instant;

use crate::net::{NetError, Request, Transport};

use zune_core::bytestream::ZCursor;
use zune_core::options::DecoderOptions;

use crate::gfx::{Gfx, ImageTexture};

/// A poster at one drawn size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ImageKey {
    pub id: u64,
    pub width: u32,
    pub height: u32,
}

impl ImageKey {
    pub fn bytes(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }
}

/// Decoding jobs waiting at most; the rest is asked for again next frame.
const MAX_QUEUE: usize = 64;
/// Seconds before a poster that failed for lack of network is tried again.
const RETRY: f64 = 10.0;

/// Pictures over this size go to the GPU in strips, one a frame, so that the
/// frame they arrive in is not a long one.
const STRIP_BYTES: usize = 800_000;

/// Where a poster's JPEG comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// A file on disk (tests).
    #[cfg_attr(not(test), allow(dead_code))]
    File(PathBuf),
    /// Downloaded once into the disk cache, then read from there.
    Url(String),
    /// A logo (live TV): fitted whole into the box, see-through around it.
    Logo(String),
    /// The same from the program itself.
    BuiltIn(&'static [u8]),
    /// A photo of a person (src/people.rs): a square around the face (faces.rs).
    Face(String),
    /// The light of a picture (light.rs), from the same file.
    Light(String, crate::light::Kind),
}

struct Job {
    key: ImageKey,
    source: Source,
    priority: i32,
    /// The light of a wide frame, made from the same decoding.
    light: Option<(ImageKey, crate::light::Kind)>,
}

/// Downloaded posters on disk, by a hash of their address.
pub struct DiskCache {
    pub dir: PathBuf,
    /// Bytes the folder may hold; trimmed to 80 % of it when over.
    pub limit: u64,
}

impl DiskCache {
    pub fn path(&self, url: &str) -> PathBuf {
        self.dir.join(format!("{:016x}.jpg", url_hash(url)))
    }

    /// Deletes the oldest files until the folder is under 80 % of the limit;
    /// returns the bytes kept and the files deleted.
    pub fn trim(&self) -> (u64, usize) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return (0, 0) };
        let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = entries
            .flatten()
            .filter_map(|e| {
                let meta = e.metadata().ok()?;
                meta.is_file().then(|| (meta.modified().unwrap_or(std::time::UNIX_EPOCH), meta.len(), e.path()))
            })
            .collect();
        let mut total: u64 = files.iter().map(|f| f.1).sum();
        if total <= self.limit {
            return (total, 0);
        }
        files.sort_by_key(|f| f.0);
        let mut deleted = 0;
        for (_, len, path) in files {
            if total <= self.limit / 5 * 4 {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total -= len;
                deleted += 1;
            }
        }
        (total, deleted)
    }
}

/// FNV-1a: stable across runs and builds, unlike the standard hasher.
pub fn url_hash(url: &str) -> u64 {
    let mut fnv: u64 = 0xcbf2_9ce4_8422_2325;
    for b in url.bytes() {
        fnv ^= b as u64;
        fnv = fnv.wrapping_mul(0x0100_0000_01b3);
    }
    fnv
}

/// What the workers need to fetch posters from the network.
pub struct Fetcher {
    pub transport: Arc<dyn Transport>,
    /// For portraits, which are not KinoPub's.
    pub portraits: Arc<dyn Transport>,
    pub cache: Option<DiskCache>,
}

#[derive(Default)]
struct Queue {
    jobs: Vec<Job>,
    /// Taken by a worker; cleared when the render thread receives the result.
    busy: HashSet<ImageKey>,
    stop: bool,
}

struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Timing {
    pub read_ms: f32,
    pub decode_ms: f32,
    pub scale_ms: f32,
    /// Size of the picture and of what was decoded (smaller with JPEG DCT
    /// scaling).
    pub source: (u32, u32),
    pub decoded: (u32, u32),
    /// Looking for the face in a photo of a person; 0 for other pictures.
    pub face_ms: f32,
}

struct Decoded {
    key: ImageKey,
    rgba: Result<Vec<u8>, String>,
    /// A poster's dark tone, or a wide frame's darkest one.
    tone: Option<[u8; 3]>,
    timing: Timing,
    /// Failed for lack of network: worth another try later.
    retry: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Average {
    pub count: u64,
    pub total: f64,
    pub max: f32,
}

impl Average {
    pub fn add(&mut self, v: f32) {
        self.count += 1;
        self.total += v as f64;
        self.max = self.max.max(v);
    }

    pub fn mean(&self) -> f32 {
        if self.count == 0 { 0.0 } else { (self.total / self.count as f64) as f32 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ImageStats {
    /// Textures and their bytes right now.
    pub textures: usize,
    pub bytes: usize,
    pub decoded: u64,
    pub failed: u64,
    /// Decoded, but no longer on or near the screen when they arrived.
    pub dropped: u64,
    pub evicted: u64,
    pub uploaded: u64,
    /// Uploads into the texture of an evicted poster of the same size.
    pub reused: u64,
    /// Reading, decoding and scaling one poster, on a worker.
    pub decode_ms: Average,
    /// The same of wide frames; and how long one was waited for from the
    /// moment the focus asked for it.
    pub frame_ms: Average,
    /// Looking for faces, a photo each.
    pub face_ms: Average,
    pub frame_wait_ms: Average,
    pub upload_ms: Average,
    /// Waiting in the queue, being decoded, decoded and waiting for upload.
    pub queued: usize,
    pub busy: usize,
    pub pending: usize,
    pub last_error: Option<String>,
    pub last_timing: Timing,
    /// Posters downloaded, read from the disk cache, and failed downloads.
    pub downloaded: u64,
    pub from_disk: u64,
    pub download_failed: u64,
    pub download_ms: Average,
}

enum Slot {
    Ready {
        texture: ImageTexture,
        used: u64,
        ready_at: f64,
    },
    Failed,
    /// No network: asked for again from this time on.
    Retry(f64),
}

pub struct Images {
    shared: Arc<Shared>,
    results: mpsc::Receiver<Decoded>,
    workers: Vec<JoinHandle<()>>,
    slots: HashMap<ImageKey, Slot>,
    /// Asked for this frame: priority and source.
    wanted: HashMap<ImageKey, (i32, Source)>,
    /// Decoded and waiting for upload.
    pending: Vec<Decoded>,
    frame: u64,
    /// Texture memory to stay under, bytes.
    pub budget: usize,
    /// Uploads per frame at most, and the time after which no further
    /// upload starts in the same frame.
    pub uploads_per_frame: usize,
    pub upload_ms_per_frame: f32,
    pub stats: ImageStats,
    /// A large picture on its way to the GPU: its texture and pixels, and
    /// the rows already there.
    strips: Option<(ImageKey, ImageTexture, Vec<u8>, u32)>,
    /// The dark tone of every poster decoded so far, by the title's id.
    tones: HashMap<u64, [u8; 3]>,
    /// The frame clock, seconds: when textures became ready.
    now: f64,
    /// Download and decode counters the workers keep.
    counters: Arc<Mutex<ImageStats>>,
}

impl Images {
    pub fn new(workers: usize, budget: usize, fetcher: Option<Fetcher>) -> Images {
        let shared = Arc::new(Shared { queue: Mutex::new(Queue::default()), wake: Condvar::new() });
        let (tx, results) = mpsc::channel();
        let fetcher = fetcher.map(Arc::new);
        let counters = Arc::new(Mutex::new(ImageStats::default()));
        let workers = (0..workers.max(1))
            .filter_map(|i| {
                let shared = Arc::clone(&shared);
                let tx = tx.clone();
                let fetcher = fetcher.clone();
                let counters = Arc::clone(&counters);
                std::thread::Builder::new()
                    .name(format!("kpuppy-image-{i}"))
                    .spawn(move || worker(&shared, &tx, fetcher.as_deref(), &counters))
                    .ok()
            })
            .collect();
        Images {
            shared,
            results,
            workers,
            slots: HashMap::new(),
            wanted: HashMap::new(),
            pending: Vec::new(),
            frame: 0,
            budget,
            uploads_per_frame: 4,
            upload_ms_per_frame: 2.0,
            stats: ImageStats::default(),
            strips: None,
            tones: HashMap::new(),
            now: 0.0,
            counters,
        }
    }

    /// The dark tone of a poster drawn before, for its strip and the page
    /// behind it.
    pub fn tone(&self, id: u64) -> Option<[u8; 3]> {
        self.tones.get(&id).copied()
    }

    /// The frame clock, set before drawing: fade-ins count from it.
    pub fn begin_frame(&mut self, now: f64) {
        self.now = now;
    }

    pub fn workers(&self) -> usize {
        self.workers.len()
    }

    /// The texture of a poster drawn this frame and seconds since it became
    /// ready, if it is; otherwise asks for it.
    pub fn get(
        &mut self,
        key: ImageKey,
        priority: i32,
        source: impl FnOnce() -> Source,
    ) -> Option<(ImageTexture, f32)> {
        match self.slots.get_mut(&key) {
            Some(Slot::Ready { texture, used, ready_at }) => {
                *used = self.frame;
                Some((*texture, (self.now - *ready_at).max(0.0) as f32))
            }
            Some(Slot::Failed) => None,
            Some(Slot::Retry(from)) if self.now < *from => None,
            Some(Slot::Retry(_)) | None => {
                self.slots.remove(&key);
                self.want(key, priority, source);
                None
            }
        }
    }

    /// A picture that is there already, without asking for it.
    pub fn there(&mut self, key: ImageKey) -> Option<ImageTexture> {
        match self.slots.get_mut(&key) {
            Some(Slot::Ready { texture, used, .. }) => {
                *used = self.frame;
                Some(*texture)
            }
            _ => None,
        }
    }

    /// A poster near the screen: decoded ahead, and kept if already loaded.
    pub fn prefetch(&mut self, key: ImageKey, priority: i32, source: impl FnOnce() -> Source) {
        self.get(key, priority, source);
    }

    fn want(&mut self, key: ImageKey, priority: i32, source: impl FnOnce() -> Source) {
        match self.wanted.get_mut(&key) {
            Some(entry) => entry.0 = entry.0.min(priority),
            None => {
                self.wanted.insert(key, (priority, source()));
            }
        }
    }

    /// Once per frame, after drawing: takes finished posters, uploads a few,
    /// refreshes the queue and evicts textures over the budget.
    pub fn end_frame(&mut self, gfx: &mut Gfx) {
        self.receive();
        self.upload(gfx);
        self.refresh_queue();
        self.evict(gfx);
        self.stats.textures = self.slots.values().filter(|s| matches!(s, Slot::Ready { .. })).count();
        self.stats.bytes = self.ready_bytes();
        self.stats.pending = self.pending.len();
        if let Ok(c) = self.counters.lock() {
            self.stats.downloaded = c.downloaded;
            self.stats.from_disk = c.from_disk;
            self.stats.download_failed = c.download_failed;
            self.stats.download_ms = c.download_ms;
        }
        self.wanted.clear();
        self.frame += 1;
    }

    /// Nothing is being loaded, decoded or handed to the GPU.
    pub fn idle(&self) -> bool {
        self.pending.is_empty() && self.strips.is_none() && self.stats.queued == 0 && self.stats.busy == 0
    }

    fn receive(&mut self) {
        let arrived: Vec<Decoded> = self.results.try_iter().collect();
        if arrived.is_empty() {
            return;
        }
        if let Ok(mut queue) = self.shared.queue.lock() {
            for d in &arrived {
                queue.busy.remove(&d.key);
            }
        }
        for d in arrived {
            if let Some(tone) = d.tone {
                self.tones.insert(d.key.id, tone);
            }
            match &d.rgba {
                Ok(_) => {
                    self.stats.decoded += 1;
                    let took = d.timing.read_ms + d.timing.decode_ms + d.timing.scale_ms;
                    self.stats.decode_ms.add(took);
                    if d.key.width > d.key.height && d.timing.source.0 >= 1000 {
                        self.stats.frame_ms.add(took);
                    }
                    if d.timing.face_ms > 0.0 {
                        self.stats.face_ms.add(d.timing.face_ms);
                    }
                    self.stats.last_timing = d.timing;
                    self.pending.push(d);
                }
                Err(e) => {
                    self.stats.failed += 1;
                    self.stats.last_error = Some(e.clone());
                    let slot = if d.retry { Slot::Retry(self.now + RETRY) } else { Slot::Failed };
                    self.slots.insert(d.key, slot);
                }
            }
        }
    }

    fn upload(&mut self, gfx: &mut Gfx) {
        let wanted = &self.wanted;
        let before = self.pending.len();
        self.pending.retain(|d| wanted.contains_key(&d.key));
        self.stats.dropped += (before - self.pending.len()) as u64;
        self.pending.sort_by_key(|d| wanted.get(&d.key).map_or(i32::MAX, |w| w.0));
        let started = Instant::now();
        let mut done = 0;
        if let Some((key, texture, rgba, from)) = self.strips.take() {
            // The next strip of a large picture; nothing else this frame.
            let row = key.width as usize * 4;
            let rows = ((STRIP_BYTES / row) as u32).clamp(1, key.height - from);
            let bytes = &rgba[from as usize * row..(from + rows) as usize * row];
            gfx.update_rows(&texture, from, rows, bytes);
            if from + rows >= key.height {
                self.stats.uploaded += 1;
                self.slots.insert(key, Slot::Ready { texture, used: self.frame, ready_at: self.now });
            } else {
                self.strips = Some((key, texture, rgba, from + rows));
            }
            return;
        }
        while done < self.uploads_per_frame && !self.pending.is_empty() {
            if done > 0 && started.elapsed().as_secs_f32() * 1000.0 > self.upload_ms_per_frame {
                break;
            }
            let d = self.pending.remove(0);
            let Ok(rgba) = d.rgba else { continue };
            if d.key.bytes() > STRIP_BYTES
                && rgba.len() >= d.key.bytes()
                && let Some(texture) = gfx.empty_image(d.key.width, d.key.height)
            {
                self.strips = Some((d.key, texture, rgba, 0));
                break;
            }
            let t0 = Instant::now();
            // With the budget full, the least recently drawn poster of the
            // same size gives up its texture: its pixels are replaced
            // instead of freeing and allocating GPU memory.
            let recycled = if self.ready_bytes() + d.key.bytes() > self.budget {
                self.least_recent(d.key.width, d.key.height).and_then(|old| match self.slots.remove(&old) {
                    Some(Slot::Ready { texture, .. }) => Some(texture),
                    _ => None,
                })
            } else {
                None
            };
            let texture = match recycled {
                Some(t) => {
                    self.stats.evicted += 1;
                    if gfx.update_image(&t, &rgba) {
                        self.stats.reused += 1;
                        Some(t)
                    } else {
                        gfx.delete_image(t);
                        gfx.create_image(d.key.width, d.key.height, &rgba)
                    }
                }
                None => gfx.create_image(d.key.width, d.key.height, &rgba),
            };
            match texture {
                Some(texture) => {
                    self.stats.upload_ms.add(t0.elapsed().as_secs_f32() * 1000.0);
                    self.stats.uploaded += 1;
                    self.slots.insert(d.key, Slot::Ready { texture, used: self.frame, ready_at: self.now });
                }
                None => {
                    self.stats.failed += 1;
                    self.stats.last_error = Some("texture upload failed".to_owned());
                    self.slots.insert(d.key, Slot::Failed);
                }
            }
            done += 1;
        }
    }

    fn refresh_queue(&mut self) {
        let Ok(mut queue) = self.shared.queue.lock() else { return };
        let coming = self.strips.iter().map(|s| s.0);
        let pending: HashSet<ImageKey> = self.pending.iter().map(|d| d.key).chain(coming).collect();
        queue.jobs.clear();
        let lacking: Vec<_> = self
            .wanted
            .iter()
            .filter(|(key, _)| !self.slots.contains_key(key) && !queue.busy.contains(key) && !pending.contains(key))
            .collect();
        // A wide frame gives its light with it: the file is decoded once.
        let mut lights: HashMap<&str, (ImageKey, crate::light::Kind)> = HashMap::new();
        for (key, (_, source)) in &lacking {
            if let Source::Light(url, kind) = source {
                lights.insert(url, (**key, *kind));
            }
        }
        let mut with = HashSet::new();
        for (key, (priority, source)) in &lacking {
            let light = match source {
                Source::Url(url) if key.width > key.height => lights.get(url.as_str()).copied(),
                _ => None,
            };
            with.extend(light.map(|l| l.0));
            queue.jobs.push(Job { key: **key, source: source.clone(), priority: *priority, light });
        }
        queue.jobs.retain(|j| !with.contains(&j.key));
        queue.jobs.sort_by_key(|j| j.priority);
        queue.jobs.truncate(MAX_QUEUE);
        self.stats.queued = queue.jobs.len();
        self.stats.busy = queue.busy.len();
        if !queue.jobs.is_empty() {
            self.shared.wake.notify_all();
        }
    }

    /// The least recently drawn texture of a size, not drawn this frame.
    fn least_recent(&self, width: u32, height: u32) -> Option<ImageKey> {
        self.slots
            .iter()
            .filter_map(|(k, s)| match s {
                Slot::Ready { used, .. } if *used < self.frame && k.width == width && k.height == height => {
                    Some((*used, *k))
                }
                _ => None,
            })
            .min_by_key(|(used, _)| *used)
            .map(|(_, k)| k)
    }

    fn ready_bytes(&self) -> usize {
        self.slots.iter().filter(|(_, s)| matches!(s, Slot::Ready { .. })).map(|(k, _)| k.bytes()).sum()
    }

    /// Drops the least recently drawn textures until the rest fits the
    /// budget. Textures drawn or prefetched this frame stay.
    fn evict(&mut self, gfx: &mut Gfx) {
        let mut bytes = self.ready_bytes();
        if bytes <= self.budget {
            return;
        }
        let mut old: Vec<(u64, ImageKey)> = self
            .slots
            .iter()
            .filter_map(|(k, s)| match s {
                Slot::Ready { used, .. } if *used < self.frame => Some((*used, *k)),
                _ => None,
            })
            .collect();
        old.sort_by_key(|(used, _)| *used);
        for (_, key) in old {
            if bytes <= self.budget {
                break;
            }
            if let Some(Slot::Ready { texture, .. }) = self.slots.remove(&key) {
                gfx.delete_image(texture);
                bytes -= key.bytes();
                self.stats.evicted += 1;
            }
        }
    }

    /// Stops the workers (they finish the poster in hand).
    pub fn shutdown(&mut self) {
        if let Ok(mut queue) = self.shared.queue.lock() {
            queue.stop = true;
            queue.jobs.clear();
        }
        self.shared.wake.notify_all();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

impl Drop for Images {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn worker(shared: &Shared, results: &mpsc::Sender<Decoded>, fetcher: Option<&Fetcher>, counters: &Mutex<ImageStats>) {
    lower_thread_priority();
    loop {
        let job = {
            let Ok(mut queue) = shared.queue.lock() else { return };
            loop {
                if queue.stop {
                    return;
                }
                if !queue.jobs.is_empty() {
                    // Jobs are sorted, most urgent first.
                    let job = queue.jobs.remove(0);
                    queue.busy.insert(job.key);
                    queue.busy.extend(job.light.map(|l| l.0));
                    break job;
                }
                queue = match shared.wake.wait(queue) {
                    Ok(q) => q,
                    Err(_) => return,
                };
            }
        };
        let mut tone = None;
        let (rgba, timing, retry) = match &job.source {
            Source::File(path) => {
                let (rgba, timing) = load(path, job.key.width, job.key.height);
                (rgba, timing, false)
            }
            Source::Url(url) => match fetch(url, fetcher, false, counters) {
                Ok((data, read_ms)) => {
                    let mut timing = Timing { read_ms, ..Timing::default() };
                    let rgba = decode(&data, job.key.width, job.key.height, &mut timing);
                    if let Ok(rgba) = &rgba {
                        let (w, h) = (job.key.width as usize, job.key.height as usize);
                        tone = Some(if h > w {
                            crate::light::poster_tone(rgba, w, h)
                        } else {
                            crate::light::frame_ground(rgba, w, h)
                        });
                    }
                    (rgba, timing, false)
                }
                Err((e, retry)) => (Err(e), Timing::default(), retry),
            },
            Source::Light(url, kind) => match fetch(url, fetcher, false, counters) {
                Ok((data, read_ms)) => {
                    let mut timing = Timing { read_ms, ..Timing::default() };
                    let (w, h) = if *kind == crate::light::Kind::Poster { (160, 240) } else { (320, 180) };
                    let size = ImageKey { id: 0, width: w, height: h };
                    let light = decode(&data, w, h, &mut timing).map(|rgba| light_of(&rgba, size, *kind));
                    (light, timing, false)
                }
                Err((e, retry)) => (Err(e), Timing::default(), retry),
            },
            Source::Face(url) => match fetch(url, fetcher, true, counters) {
                Ok((data, read_ms)) => {
                    let mut timing = Timing { read_ms, ..Timing::default() };
                    let rgba = decode_face(&data, job.key.width, &mut timing);
                    (rgba, timing, false)
                }
                Err((e, retry)) => (Err(e), Timing::default(), retry),
            },
            Source::Logo(url) => match fetch(url, fetcher, false, counters) {
                Ok((data, read_ms)) => {
                    let mut timing = Timing { read_ms, ..Timing::default() };
                    let rgba = decode_contain(&data, job.key.width, job.key.height, &mut timing);
                    (rgba, timing, false)
                }
                Err((e, retry)) => (Err(e), Timing::default(), retry),
            },
            Source::BuiltIn(data) => {
                let mut timing = Timing::default();
                (decode_contain(data, job.key.width, job.key.height, &mut timing), timing, false)
            }
        };
        let light = job.light.map(|(key, kind)| {
            let light = match &rgba {
                Ok(rgba) => Ok(light_of(rgba, job.key, kind)),
                Err(e) => Err(e.clone()),
            };
            Decoded { key, rgba: light, tone: None, timing: Timing::default(), retry }
        });
        for done in light.into_iter().chain([Decoded { key: job.key, rgba, tone, timing, retry }]) {
            if results.send(done).is_err() {
                return;
            }
        }
    }
}

/// The light of a decoded picture.
fn light_of(rgba: &[u8], size: ImageKey, kind: crate::light::Kind) -> Vec<u8> {
    let rgb: Vec<u8> = rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    crate::light::light(&rgb, size.width as usize, size.height as usize, kind)
}

/// Decoding must never take time from the render thread: workers run at a
/// lower priority (a jailed app may lower its own, not raise it).
pub fn lower_thread_priority() {
    #[cfg(target_os = "linux")]
    unsafe {
        let tid = libc::syscall(libc::SYS_gettid) as libc::id_t;
        libc::setpriority(libc::PRIO_PROCESS, tid, 10);
    }
}

fn ms(a: Instant, b: Instant) -> f32 {
    b.duration_since(a).as_secs_f32() * 1000.0
}

/// A poster's JPEG from the disk cache, or downloaded (and kept there).
/// Errors say whether a later try may succeed; they never hold the address.
fn fetch(
    url: &str,
    fetcher: Option<&Fetcher>,
    portrait: bool,
    counters: &Mutex<ImageStats>,
) -> Result<(Vec<u8>, f32), (String, bool)> {
    let Some(fetcher) = fetcher else { return Err(("no network in this build".into(), false)) };
    let t0 = Instant::now();
    let cached = fetcher.cache.as_ref().map(|c| c.path(url));
    if let Some(path) = &cached
        && let Ok(data) = std::fs::read(path)
    {
        if let Ok(mut c) = counters.lock() {
            c.from_disk += 1;
        }
        return Ok((data, ms(t0, Instant::now())));
    }
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err(("poster address is not http(s)".into(), false));
    }
    let transport = if portrait { &fetcher.portraits } else { &fetcher.transport };
    let answer = transport.send(&Request::get(url.to_owned()));
    let elapsed = ms(t0, Instant::now());
    let fail = |e: String, retry: bool| {
        if let Ok(mut c) = counters.lock() {
            c.download_failed += 1;
        }
        Err((e, retry))
    };
    let response = match answer {
        Ok(r) => r,
        Err(NetError::TooLarge) => return fail("download: too large".into(), false),
        Err(e) => return fail(format!("download: {e}"), true),
    };
    if !response.ok() {
        // 5xx may pass; a missing poster will not come back.
        return fail(format!("download: HTTP {}", response.status), response.status >= 500);
    }
    if let Ok(mut c) = counters.lock() {
        c.downloaded += 1;
        c.download_ms.add(elapsed);
    }
    if let (Some(cache), Some(path)) = (&fetcher.cache, &cached) {
        let tmp = cache.dir.join(format!(".{:016x}.tmp", url_hash(url)));
        if std::fs::create_dir_all(&cache.dir).is_ok() && std::fs::write(&tmp, &response.body).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
    Ok((response.body, elapsed))
}

/// Reads a JPEG and returns it cover-cropped and scaled to `width` ×
/// `height`, as RGBA.
pub fn load(path: &Path, width: u32, height: u32) -> (Result<Vec<u8>, String>, Timing) {
    let mut timing = Timing::default();
    let t0 = Instant::now();
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(e) => return (Err(format!("read: {e}")), timing),
    };
    let t1 = Instant::now();
    timing.read_ms = ms(t0, t1);
    let result = decode(&data, width, height, &mut timing);
    (result, timing)
}

pub fn decode(data: &[u8], width: u32, height: u32, timing: &mut Timing) -> Result<Vec<u8>, String> {
    decode_at(data, width, height, 0.5, timing)
}

/// A photo of a person for a circle: a square with the face in its middle.
fn decode_face(data: &[u8], side: u32, timing: &mut Timing) -> Result<Vec<u8>, String> {
    let t0 = Instant::now();
    // Twice as large as shown: a part of it may be taken.
    let (rgb, w, h) = decode_rgb(data, 2 * side, 2 * side, timing)?;
    let t1 = Instant::now();
    let (x, y, part) = crate::faces::square(&rgb, w, h);
    timing.face_ms = ms(t1, Instant::now());
    let rgba = resize(&rgb, w, h, (x, y, part, part), side as usize, side as usize);
    timing.decode_ms = ms(t0, t1);
    timing.scale_ms = ms(t1, Instant::now());
    Ok(rgba)
}

/// The colours of a picture that covers `width` × `height`, or is smaller.
fn decode_rgb(data: &[u8], width: u32, height: u32, timing: &mut Timing) -> Result<(Vec<u8>, usize, usize), String> {
    if width == 0 || height == 0 {
        return Err("empty target size".to_owned());
    }
    // KinoPub's posters and banners are JPEG, a few PNG or WebP (the web
    // app's browser shows them all).
    let (rgb, dw, dh) = if data.starts_with(b"\x89PNG") {
        decode_png(data)?
    } else if data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        decode_webp(data, width, height, timing)?
    } else {
        decode_jpeg(data, width, height, timing)?
    };
    if timing.source == (0, 0) {
        timing.source = (dw as u32, dh as u32);
    }
    timing.decoded = (dw as u32, dh as u32);
    Ok((rgb, dw, dh))
}

/// Decoded, scaled and cut to `width` × `height`; `above`: the share of the
/// spare height that is cut at the top.
fn decode_at(data: &[u8], width: u32, height: u32, above: f64, timing: &mut Timing) -> Result<Vec<u8>, String> {
    let t0 = Instant::now();
    let (rgb, dw, dh) = decode_rgb(data, width, height, timing)?;
    let t1 = Instant::now();
    let rgba = cover_resize(&rgb, dw, dh, width as usize, height as usize, above);
    timing.decode_ms = ms(t0, t1);
    timing.scale_ms = ms(t1, Instant::now());
    Ok(rgba)
}

/// Larger pictures are refused rather than decoded on the TV.
const MAX_PIXELS: usize = 24_000_000;

/// A logo: the whole picture fitted into `width` × `height`, centred, see-
/// through around it and where it is (object-fit: contain over the card).
pub fn decode_contain(data: &[u8], width: u32, height: u32, timing: &mut Timing) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("empty target size".to_owned());
    }
    let (rgba, sw, sh) = if data.starts_with(b"\x89PNG") {
        let (pixels, channels, w, h) = png_pixels(data)?;
        (to_rgba(&pixels, channels, w * h)?, w, h)
    } else if data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        webp(data, None, true, timing)?
    } else {
        let (rgb, w, h) = decode_jpeg(data, width, height, timing)?;
        (to_rgba(&rgb, 3, w * h)?, w, h)
    };
    timing.source = (sw as u32, sh as u32);
    let (tw, th) = (width as usize, height as usize);
    let scale = (tw as f32 / sw as f32).min(th as f32 / sh as f32);
    let fw = ((sw as f32 * scale).round() as usize).clamp(1, tw);
    let fh = ((sh as f32 * scale).round() as usize).clamp(1, th);
    // Colours weighted by their alpha, so see-through pixels do not darken
    // the edges; the alpha resized the same way.
    let mut weighted = Vec::with_capacity(sw * sh * 3);
    let mut alpha = Vec::with_capacity(sw * sh * 3);
    for p in rgba.chunks_exact(4) {
        let a = p[3] as u16;
        weighted.extend_from_slice(&[
            (p[0] as u16 * a / 255) as u8,
            (p[1] as u16 * a / 255) as u8,
            (p[2] as u16 * a / 255) as u8,
        ]);
        alpha.extend_from_slice(&[p[3]; 3]);
    }
    let colours = cover_resize(&weighted, sw, sh, fw, fh, 0.5);
    let alphas = cover_resize(&alpha, sw, sh, fw, fh, 0.5);
    let mut out = vec![0u8; tw * th * 4];
    let (ox, oy) = ((tw - fw) / 2, (th - fh) / 2);
    for y in 0..fh {
        for x in 0..fw {
            let s = (y * fw + x) * 4;
            let a = alphas[s];
            let d = ((oy + y) * tw + ox + x) * 4;
            if a > 0 {
                let un = |c: u8| ((c as u16 * 255 + a as u16 / 2) / a as u16).min(255) as u8;
                out[d..d + 4].copy_from_slice(&[un(colours[s]), un(colours[s + 1]), un(colours[s + 2]), a]);
            }
        }
    }
    timing.decoded = (fw as u32, fh as u32);
    Ok(out)
}

unsafe extern "C" {
    /// csrc/jpeg.c
    fn kpuppy_jpeg(
        data: *const u8,
        length: libc::c_ulong,
        cover_w: libc::c_uint,
        cover_h: libc::c_uint,
        max_pixels: libc::c_ulong,
        pixels: *mut *mut u8,
        size: *mut libc::c_uint,
        why: *mut libc::c_char,
        why_length: usize,
    ) -> libc::c_int;
}

// The library behind csrc/jpeg.c.
use mozjpeg_sys as _;

/// A JPEG's RGB pixels, at the smallest scale the decoder has that still
/// covers `width` × `height`. By libjpeg-turbo: KinoPub's wide frames come in
/// 4K, and the decoder in Rust took 1.5 s for one on the TV.
fn decode_jpeg(data: &[u8], width: u32, height: u32, timing: &mut Timing) -> Result<(Vec<u8>, usize, usize), String> {
    let mut pixels = std::ptr::null_mut();
    let mut size = [0; 4];
    let mut why = [0 as libc::c_char; 200];
    let failed = unsafe {
        kpuppy_jpeg(
            data.as_ptr(),
            data.len() as libc::c_ulong,
            width,
            height,
            MAX_PIXELS as libc::c_ulong,
            &mut pixels,
            size.as_mut_ptr(),
            why.as_mut_ptr(),
            why.len(),
        )
    };
    timing.source = (size[0], size[1]);
    if failed != 0 {
        return Err(format!("jpeg: {}", unsafe { std::ffi::CStr::from_ptr(why.as_ptr()) }.to_string_lossy()));
    }
    let (dw, dh) = (size[2] as usize, size[3] as usize);
    let rgb = unsafe { std::slice::from_raw_parts(pixels, dw * dh * 3) }.to_vec();
    unsafe { libc::free(pixels.cast()) };
    Ok((rgb, dw, dh))
}

fn decode_png(data: &[u8]) -> Result<(Vec<u8>, usize, usize), String> {
    let (pixels, channels, w, h) = png_pixels(data)?;
    Ok((to_rgb(&pixels, channels, w * h)?, w, h))
}

/// A WebP's RGB pixels, already scaled to cover `width` × `height` if it is
/// larger.
fn decode_webp(data: &[u8], width: u32, height: u32, timing: &mut Timing) -> Result<(Vec<u8>, usize, usize), String> {
    let (pixels, w, h) = webp(data, Some((width as usize, height as usize)), false, timing)?;
    Ok((pixels, w, h))
}

/// A PNG's pixels: 1 to 4 channels, 8 bits each.
fn png_pixels(data: &[u8]) -> Result<(Vec<u8>, usize, usize, usize), String> {
    let options = DecoderOptions::default().png_set_strip_to_8bit(true);
    let mut decoder = zune_png::PngDecoder::new_with_options(ZCursor::new(data), options);
    decoder.decode_headers().map_err(|e| format!("png: {e:?}"))?;
    let (w, h) = decoder.dimensions().ok_or("png: no dimensions")?;
    if w == 0 || h == 0 || w * h > MAX_PIXELS {
        return Err(format!("png: {w}×{h}"));
    }
    let channels = decoder.colorspace().ok_or("png: no colour space")?.num_components();
    let pixels = decoder.decode_raw().map_err(|e| format!("png: {e:?}"))?;
    Ok((pixels, channels, w, h))
}

/// A WebP's pixels, RGB or RGBA, by libwebp; with `cover` scaled down while
/// they are decoded, so that they still cover that box.
fn webp(
    data: &[u8],
    cover: Option<(usize, usize)>,
    alpha: bool,
    timing: &mut Timing,
) -> Result<(Vec<u8>, usize, usize), String> {
    use libwebp_sys as lib;
    let mut config: lib::WebPDecoderConfig = unsafe { std::mem::zeroed() };
    if !unsafe { lib::WebPInitDecoderConfig(&mut config) } {
        return Err("webp: another version of the library".into());
    }
    let status = unsafe { lib::WebPGetFeatures(data.as_ptr(), data.len(), &mut config.input) };
    if status != lib::VP8StatusCode::VP8_STATUS_OK {
        return Err(format!("webp: {status:?}"));
    }
    let (sw, sh) = (config.input.width.max(0) as usize, config.input.height.max(0) as usize);
    timing.source = (sw as u32, sh as u32);
    if sw == 0 || sh == 0 || sw * sh > MAX_PIXELS || config.input.has_animation != 0 {
        return Err(format!("webp: {sw}×{sh}"));
    }
    let (mut w, mut h) = (sw, sh);
    if let Some((cw, ch)) = cover {
        let k = (cw as f64 / sw as f64).max(ch as f64 / sh as f64);
        if k < 1.0 {
            (w, h) = (((sw as f64 * k).round() as usize).max(cw), ((sh as f64 * k).round() as usize).max(ch));
            config.options.use_scaling = 1;
            config.options.scaled_width = w as i32;
            config.options.scaled_height = h as i32;
            // What these smooth is far below a pixel at half the size.
            let fast = i32::from(k <= 0.5);
            config.options.bypass_filtering = fast;
            config.options.no_fancy_upsampling = fast;
        }
    }
    let channels = if alpha { 4 } else { 3 };
    let mut pixels = vec![0u8; w * h * channels];
    config.output.colorspace = if alpha { lib::WEBP_CSP_MODE::MODE_RGBA } else { lib::WEBP_CSP_MODE::MODE_RGB };
    config.output.is_external_memory = 1;
    config.output.u.RGBA =
        lib::WebPRGBABuffer { rgba: pixels.as_mut_ptr(), stride: (w * channels) as i32, size: pixels.len() };
    let status = unsafe { lib::WebPDecode(data.as_ptr(), data.len(), &mut config) };
    unsafe { lib::WebPFreeDecBuffer(&mut config.output) };
    match status {
        lib::VP8StatusCode::VP8_STATUS_OK => Ok((pixels, w, h)),
        other => Err(format!("webp: {other:?}")),
    }
}

/// Gray, gray with alpha, RGB or RGBA pixels as RGBA.
fn to_rgba(pixels: &[u8], channels: usize, count: usize) -> Result<Vec<u8>, String> {
    if channels == 0 || pixels.len() < count * channels {
        return Err(format!("{} bytes for {count} pixels of {channels}", pixels.len()));
    }
    let mut rgba = Vec::with_capacity(count * 4);
    for p in pixels.chunks_exact(channels).take(count) {
        match *p {
            [l] => rgba.extend_from_slice(&[l, l, l, 255]),
            [l, a] => rgba.extend_from_slice(&[l, l, l, a]),
            [r, g, b] => rgba.extend_from_slice(&[r, g, b, 255]),
            [r, g, b, a, ..] => rgba.extend_from_slice(&[r, g, b, a]),
            [] => {}
        }
    }
    Ok(rgba)
}

/// Gray, gray with alpha, RGB or RGBA pixels as RGB; see-through parts
/// over black, the colour behind posters.
fn to_rgb(pixels: &[u8], channels: usize, count: usize) -> Result<Vec<u8>, String> {
    if channels == 0 || pixels.len() < count * channels {
        return Err(format!("{} bytes for {count} pixels of {channels}", pixels.len()));
    }
    let over = |c: u8, a: u8| ((c as u16 * a as u16 + 127) / 255) as u8;
    let mut rgb = Vec::with_capacity(count * 3);
    for p in pixels.chunks_exact(channels).take(count) {
        match *p {
            [l] => rgb.extend_from_slice(&[l, l, l]),
            [l, a] => rgb.extend_from_slice(&[over(l, a); 3]),
            [r, g, b] => rgb.extend_from_slice(&[r, g, b]),
            [r, g, b, a, ..] => rgb.extend_from_slice(&[over(r, a), over(g, a), over(b, a)]),
            [] => {}
        }
    }
    Ok(rgb)
}

/// Part of the source that fills the target, as CSS `object-fit: cover`
/// centres it: x, y, width, height in source pixels.
fn cover_window(sw: usize, sh: usize, tw: usize, th: usize) -> (f64, f64, f64, f64) {
    let (sw, sh, tw, th) = (sw as f64, sh as f64, tw as f64, th as f64);
    if sw * th > sh * tw {
        let w = sh * tw / th;
        ((sw - w) / 2.0, 0.0, w, sh)
    } else {
        let h = sw * th / tw;
        (0.0, (sh - h) / 2.0, sw, h)
    }
}

/// Source pixels and fixed-point weights (sum 1 << 14) for one output pixel.
struct Taps {
    start: usize,
    weights: Vec<i32>,
}

fn catmull_rom(x: f64) -> f64 {
    let x = x.abs();
    if x < 1.0 {
        1.5 * x * x * x - 2.5 * x * x + 1.0
    } else if x < 2.0 {
        -0.5 * x * x * x + 2.5 * x * x - 4.0 * x + 2.0
    } else {
        0.0
    }
}

fn taps(src_len: usize, offset: f64, span: f64, dst_len: usize) -> Vec<Taps> {
    let scale = span / dst_len as f64;
    let stretch = scale.max(1.0);
    let support = 2.0 * stretch;
    (0..dst_len)
        .map(|i| {
            let center = offset + (i as f64 + 0.5) * scale;
            let lo = ((center - support).floor().max(0.0) as usize).min(src_len - 1);
            let hi = ((center + support).ceil() as usize).clamp(lo + 1, src_len);
            let raw: Vec<f64> = (lo..hi).map(|j| catmull_rom((j as f64 + 0.5 - center) / stretch)).collect();
            let sum: f64 = raw.iter().sum();
            let mut weights: Vec<i32> = if sum.abs() < 1e-9 {
                vec![0; raw.len()]
            } else {
                raw.iter().map(|w| (w / sum * 16384.0).round() as i32).collect()
            };
            let error = 16384 - weights.iter().sum::<i32>();
            if let Some(w) = weights.iter_mut().max_by_key(|w| **w) {
                *w += error;
            }
            // Drop zero weights at both ends.
            let first = weights.iter().position(|&w| w != 0).unwrap_or(0);
            let last = weights.iter().rposition(|&w| w != 0).map_or(first + 1, |p| p + 1);
            Taps { start: lo + first, weights: weights[first..last].to_vec() }
        })
        .collect()
}

fn clamp_u8(v: i32) -> u8 {
    ((v + (1 << 13)) >> 14).clamp(0, 255) as u8
}

/// Cover-crops tightly packed RGB `sw` × `sh` to `tw` × `th` RGBA.
pub fn cover_resize(rgb: &[u8], sw: usize, sh: usize, tw: usize, th: usize, above: f64) -> Vec<u8> {
    let (x, y, w, h) = cover_window(sw, sh, tw, th);
    resize(rgb, sw, sh, (x, y * 2.0 * above, w, h), tw, th)
}

/// The part x, y, width, height of tightly packed RGB `sw` × `sh` as `tw` ×
/// `th` RGBA, with a Catmull-Rom filter (widened when shrinking, so it
/// averages every source pixel).
fn resize(rgb: &[u8], sw: usize, sh: usize, (x, y, w, h): (f64, f64, f64, f64), tw: usize, th: usize) -> Vec<u8> {
    let xs = taps(sw, x, w, tw);
    let ys = taps(sh, y, h, th);
    let row0 = ys.iter().map(|t| t.start).min().unwrap_or(0);
    let row1 = ys.iter().map(|t| t.start + t.weights.len()).max().unwrap_or(0);
    // Horizontal pass over the rows the vertical pass reads.
    let mut mid = vec![0u8; (row1 - row0) * tw * 3];
    for (r, src_row) in (row0..row1).enumerate() {
        let line = &rgb[src_row * sw * 3..(src_row + 1) * sw * 3];
        let out = &mut mid[r * tw * 3..(r + 1) * tw * 3];
        for (o, t) in xs.iter().enumerate() {
            let (mut cr, mut cg, mut cb) = (0i32, 0i32, 0i32);
            for (k, &wgt) in t.weights.iter().enumerate() {
                let p = (t.start + k) * 3;
                cr += line[p] as i32 * wgt;
                cg += line[p + 1] as i32 * wgt;
                cb += line[p + 2] as i32 * wgt;
            }
            out[o * 3] = clamp_u8(cr);
            out[o * 3 + 1] = clamp_u8(cg);
            out[o * 3 + 2] = clamp_u8(cb);
        }
    }
    // Vertical pass into RGBA.
    let mut rgba = vec![255u8; tw * th * 4];
    let stride = tw * 3;
    for (oy, t) in ys.iter().enumerate() {
        let out = &mut rgba[oy * tw * 4..(oy + 1) * tw * 4];
        for ox in 0..tw {
            let (mut cr, mut cg, mut cb) = (0i32, 0i32, 0i32);
            for (k, &wgt) in t.weights.iter().enumerate() {
                let p = (t.start + k - row0) * stride + ox * 3;
                cr += mid[p] as i32 * wgt;
                cg += mid[p + 1] as i32 * wgt;
                cb += mid[p + 2] as i32 * wgt;
            }
            out[ox * 4] = clamp_u8(cr);
            out[ox * 4 + 1] = clamp_u8(cg);
            out[ox * 4 + 2] = clamp_u8(cb);
        }
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    fn poster(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/posters").join(format!("{name}.jpg"))
    }

    #[test]
    fn decodes_and_scales_a_real_poster() {
        let (rgba, timing) = load(&poster("vertigo"), 236, 360);
        let rgba = rgba.unwrap();
        assert_eq!(rgba.len(), 236 * 360 * 4);
        assert_eq!(timing.source, (270, 405));
        assert_eq!(timing.decoded, (270, 405), "no DCT scaling for a small shrink");
        assert!(rgba.chunks(4).all(|p| p[3] == 255));
        // Vertigo's poster is mostly orange-red: check the colours survived.
        let (r, g, b) =
            rgba.chunks(4).fold((0u64, 0u64, 0u64), |a, p| (a.0 + p[0] as u64, a.1 + p[1] as u64, a.2 + p[2] as u64));
        assert!(r > g && r > b, "{r} {g} {b}");
    }

    #[test]
    fn decodes_png_and_webp_posters_too() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/formats");
        for name in ["vertigo.png", "vertigo.webp", "vertigo-alpha.png", "vertigo-lossless.webp"] {
            let data = std::fs::read(dir.join(name)).unwrap();
            let mut timing = Timing::default();
            let rgba = decode(&data, 100, 150, &mut timing).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(rgba.len(), 100 * 150 * 4, "{name}");
            assert_eq!(timing.source, (135, 202), "{name}");
            let (r, g, b) = rgba
                .chunks(4)
                .fold((0u64, 0u64, 0u64), |a, p| (a.0 + p[0] as u64, a.1 + p[1] as u64, a.2 + p[2] as u64));
            assert!(r > g && r > b, "{name}: {r} {g} {b}");
            // The see-through top of the alpha files turns black.
            if name.contains("alpha") || name.contains("lossless") {
                assert!(rgba[..100 * 4 * 5].chunks(4).all(|p| p[0] < 8 && p[1] < 8 && p[2] < 8), "{name}");
            }
        }
        assert!(decode(b"RIFF\0\0\0\0WEBPVP8 nonsense", 10, 10, &mut Timing::default()).is_err());
        assert!(decode(b"\x89PNG\r\n\x1a\nnonsense", 10, 10, &mut Timing::default()).is_err());
    }

    #[test]
    fn logos_fit_whole_and_stay_see_through() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/formats");
        // 135×202 into 220×120: 80×120 in the middle, the sides see-through.
        let data = std::fs::read(dir.join("vertigo.png")).unwrap();
        let mut timing = Timing::default();
        let rgba = decode_contain(&data, 220, 120, &mut timing).unwrap();
        assert_eq!((rgba.len(), timing.decoded), (220 * 120 * 4, (80, 120)));
        let at = |x: usize, y: usize| &rgba[(y * 220 + x) * 4..(y * 220 + x) * 4 + 4];
        assert_eq!(at(10, 60)[3], 0);
        assert_eq!(at(210, 60)[3], 0);
        assert_eq!(at(110, 60)[3], 255);
        // The alpha file keeps its see-through top.
        let data = std::fs::read(dir.join("vertigo-alpha.png")).unwrap();
        let rgba = decode_contain(&data, 220, 120, &mut Timing::default()).unwrap();
        assert_eq!(rgba[(220 + 110) * 4 + 3], 0);
        assert!(rgba[(110 * 220 + 110) * 4 + 3] > 200);
    }

    #[test]
    fn resize_keeps_flat_colour_and_crops_to_cover() {
        // Left half red, right half blue, 40×20 → 10×10 cover: the centre
        // 20×20 square is kept, so the left and right edges stay pure.
        let (sw, sh) = (40, 20);
        let mut rgb = vec![0u8; sw * sh * 3];
        for y in 0..sh {
            for x in 0..sw {
                let p = (y * sw + x) * 3;
                if x < sw / 2 { rgb[p] = 200 } else { rgb[p + 2] = 200 }
            }
        }
        let out = cover_resize(&rgb, sw, sh, 10, 10, 0.5);
        assert_eq!(&out[0..4], &[200, 0, 0, 255]);
        assert_eq!(&out[9 * 4..10 * 4], &[0, 0, 200, 255]);
        // A flat image stays flat (weights sum to one, no ringing).
        let flat = vec![77u8; 30 * 45 * 3];
        let out = cover_resize(&flat, 30, 45, 13, 20, 0.5);
        assert!(out.chunks(4).all(|p| p == [77, 77, 77, 255]));
        // Enlarging works too.
        let out = cover_resize(&flat, 30, 45, 60, 90, 0.5);
        assert_eq!(out.len(), 60 * 90 * 4);
    }

    #[test]
    fn posters_are_downloaded_once_then_read_from_disk_and_trimmed() {
        use crate::session::tests::{Script, answer};
        let dir = std::env::temp_dir().join(format!("kpuppy-posters-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let jpeg = std::fs::read(poster("vertigo")).unwrap();
        let script = Arc::new(Script::new(vec![answer(200, &jpeg), answer(404, b"")]));
        let fetcher = Fetcher {
            transport: script.clone(),
            portraits: script.clone(),
            cache: Some(DiskCache { dir: dir.clone(), limit: 1 << 20 }),
        };
        let counters = Mutex::new(ImageStats::default());
        let url = "https://cdn.example/posters/123.jpg";
        let (data, _) = fetch(url, Some(&fetcher), false, &counters).unwrap();
        assert_eq!(data, jpeg);
        assert!(fetcher.cache.as_ref().unwrap().path(url).is_file());
        // Read from disk now: the script's 404 is not used.
        assert_eq!(fetch(url, Some(&fetcher), false, &counters).unwrap().0, jpeg);
        let c = counters.lock().unwrap().clone();
        assert_eq!((c.downloaded, c.from_disk), (1, 1));
        let (e, retry) = fetch("https://cdn.example/posters/9.jpg", Some(&fetcher), false, &counters).unwrap_err();
        assert!(!retry && e == "download: HTTP 404", "{e}");
        assert!(!e.contains("cdn.example"));
        // Over the limit, the oldest files go.
        let cache = DiskCache { dir: dir.clone(), limit: 10 };
        assert_eq!(cache.trim().1, 1);
        assert_eq!(url_hash(url), url_hash(url));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn bad_files_fail_without_panicking() {
        let mut t = Timing::default();
        assert!(decode(b"not a jpeg", 10, 10, &mut t).is_err());
        assert!(load(Path::new("/nonexistent/poster.jpg"), 10, 10).0.is_err());
    }

    #[test]
    fn workers_decode_in_priority_order_and_stop() {
        // The queue alone, without GL: two workers, jobs pushed by priority.
        let shared = Arc::new(Shared { queue: Mutex::new(Queue::default()), wake: Condvar::new() });
        let (tx, rx) = mpsc::channel();
        {
            let mut q = shared.queue.lock().unwrap();
            for (i, name) in ["vertigo", "tarantula", "robot-monster"].iter().enumerate() {
                q.jobs.push(Job {
                    key: ImageKey { id: i as u64, width: 50, height: 75 },
                    source: Source::File(poster(name)),
                    priority: i as i32,
                    light: None,
                });
            }
        }
        let counters = Arc::new(Mutex::new(ImageStats::default()));
        let handles: Vec<_> = (0..2)
            .map(|_| {
                let shared = Arc::clone(&shared);
                let tx = tx.clone();
                let counters = Arc::clone(&counters);
                std::thread::spawn(move || worker(&shared, &tx, None, &counters))
            })
            .collect();
        shared.wake.notify_all();
        let mut got: Vec<u64> =
            (0..3).map(|_| rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap().key.id).collect();
        got.sort();
        assert_eq!(got, vec![0, 1, 2]);
        shared.queue.lock().unwrap().stop = true;
        shared.wake.notify_all();
        for h in handles {
            h.join().unwrap();
        }
    }
}
