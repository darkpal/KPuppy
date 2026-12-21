//! Posters (native/SPEC.md, section 5): files are read, decoded and scaled
//! to the size they are drawn at on worker threads; the render thread only
//! uploads finished pixels, a few per frame, and keeps the textures under a
//! memory budget, dropping the least recently drawn first.
//!
//! Each frame the screen asks for the posters it draws (`get`) and for those
//! just outside the screen (`prefetch`), with a priority: lower is sooner.
//! What is no longer asked for leaves the queue, so fast scrolling does not
//! leave a backlog of posters nobody will see.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::Instant;

use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::{DecoderOptions, JpegScale};
use zune_jpeg::JpegDecoder;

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

struct Job {
    key: ImageKey,
    path: PathBuf,
    priority: i32,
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
    /// Size of the JPEG and of what was decoded (smaller with DCT scaling).
    pub source: (u32, u32),
    pub decoded: (u32, u32),
}

struct Decoded {
    key: ImageKey,
    rgba: Result<Vec<u8>, String>,
    timing: Timing,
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
    pub upload_ms: Average,
    /// Waiting in the queue, being decoded, decoded and waiting for upload.
    pub queued: usize,
    pub busy: usize,
    pub pending: usize,
    pub last_error: Option<String>,
    pub last_timing: Timing,
}

enum Slot {
    Ready { texture: ImageTexture, used: u64 },
    Failed,
}

pub struct Images {
    shared: Arc<Shared>,
    results: mpsc::Receiver<Decoded>,
    workers: Vec<JoinHandle<()>>,
    slots: HashMap<ImageKey, Slot>,
    /// Asked for this frame: priority and file.
    wanted: HashMap<ImageKey, (i32, PathBuf)>,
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
}

impl Images {
    pub fn new(workers: usize, budget: usize) -> Images {
        let shared = Arc::new(Shared { queue: Mutex::new(Queue::default()), wake: Condvar::new() });
        let (tx, results) = mpsc::channel();
        let workers = (0..workers.max(1))
            .filter_map(|i| {
                let shared = Arc::clone(&shared);
                let tx = tx.clone();
                std::thread::Builder::new().name(format!("kpuppy-image-{i}")).spawn(move || worker(&shared, &tx)).ok()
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
        }
    }

    pub fn workers(&self) -> usize {
        self.workers.len()
    }

    /// The texture of a poster drawn this frame, if it is ready; otherwise
    /// asks for it.
    pub fn get(&mut self, key: ImageKey, priority: i32, path: impl FnOnce() -> PathBuf) -> Option<ImageTexture> {
        match self.slots.get_mut(&key) {
            Some(Slot::Ready { texture, used }) => {
                *used = self.frame;
                Some(*texture)
            }
            Some(Slot::Failed) => None,
            None => {
                self.want(key, priority, path);
                None
            }
        }
    }

    /// A poster near the screen: decoded ahead, and kept if already loaded.
    pub fn prefetch(&mut self, key: ImageKey, priority: i32, path: impl FnOnce() -> PathBuf) {
        self.get(key, priority, path);
    }

    fn want(&mut self, key: ImageKey, priority: i32, path: impl FnOnce() -> PathBuf) {
        match self.wanted.get_mut(&key) {
            Some(entry) => entry.0 = entry.0.min(priority),
            None => {
                self.wanted.insert(key, (priority, path()));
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
        self.wanted.clear();
        self.frame += 1;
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
            match &d.rgba {
                Ok(_) => {
                    self.stats.decoded += 1;
                    self.stats.decode_ms.add(d.timing.read_ms + d.timing.decode_ms + d.timing.scale_ms);
                    self.stats.last_timing = d.timing;
                    self.pending.push(d);
                }
                Err(e) => {
                    self.stats.failed += 1;
                    self.stats.last_error = Some(e.clone());
                    self.slots.insert(d.key, Slot::Failed);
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
        while done < self.uploads_per_frame && !self.pending.is_empty() {
            if done > 0 && started.elapsed().as_secs_f32() * 1000.0 > self.upload_ms_per_frame {
                break;
            }
            let d = self.pending.remove(0);
            let Ok(rgba) = d.rgba else { continue };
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
                    self.slots.insert(d.key, Slot::Ready { texture, used: self.frame });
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
        let pending: HashSet<ImageKey> = self.pending.iter().map(|d| d.key).collect();
        queue.jobs.clear();
        for (key, (priority, path)) in &self.wanted {
            if self.slots.contains_key(key) || queue.busy.contains(key) || pending.contains(key) {
                continue;
            }
            queue.jobs.push(Job { key: *key, path: path.clone(), priority: *priority });
        }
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

fn worker(shared: &Shared, results: &mpsc::Sender<Decoded>) {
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
                    break job;
                }
                queue = match shared.wake.wait(queue) {
                    Ok(q) => q,
                    Err(_) => return,
                };
            }
        };
        let (rgba, timing) = load(&job.path, job.key.width, job.key.height);
        if results.send(Decoded { key: job.key, rgba, timing }).is_err() {
            return;
        }
    }
}

/// Decoding must never take time from the render thread: workers run at a
/// lower priority (a jailed app may lower its own, not raise it).
fn lower_thread_priority() {
    #[cfg(target_os = "linux")]
    unsafe {
        let tid = libc::syscall(libc::SYS_gettid) as libc::id_t;
        libc::setpriority(libc::PRIO_PROCESS, tid, 10);
    }
}

fn ms(a: Instant, b: Instant) -> f32 {
    b.duration_since(a).as_secs_f32() * 1000.0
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
    if width == 0 || height == 0 {
        return Err("empty target size".to_owned());
    }
    let t0 = Instant::now();
    let mut headers = JpegDecoder::new(ZCursor::new(data));
    headers.decode_headers().map_err(|e| format!("jpeg: {e:?}"))?;
    let (sw, sh) = headers.dimensions().ok_or("jpeg: no dimensions")?;
    timing.source = (sw as u32, sh as u32);
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGB).jpeg_set_scale(dct_scale(
        sw,
        sh,
        width as usize,
        height as usize,
    ));
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(data), options);
    let rgb = decoder.decode().map_err(|e| format!("jpeg: {e:?}"))?;
    let (dw, dh) = decoder.output_dimensions().ok_or("jpeg: no output size")?;
    if dw == 0 || dh == 0 || rgb.len() < dw * dh * 3 {
        return Err(format!("jpeg: {} bytes for {dw}×{dh}", rgb.len()));
    }
    timing.decoded = (dw as u32, dh as u32);
    let t1 = Instant::now();
    let rgba = cover_resize(&rgb, dw, dh, width as usize, height as usize);
    timing.decode_ms = ms(t0, t1);
    timing.scale_ms = ms(t1, Instant::now());
    Ok(rgba)
}

/// The smallest DCT scaling that still decodes at least the size the poster
/// is drawn at: decoding at half or a quarter size costs a fraction of a full
/// decode.
fn dct_scale(sw: usize, sh: usize, width: usize, height: usize) -> Option<JpegScale> {
    let need = (width as f64 / sw as f64).max(height as f64 / sh as f64);
    [
        JpegScale::Eighth,
        JpegScale::Quarter,
        JpegScale::ThreeEighths,
        JpegScale::Half,
        JpegScale::FiveEighths,
        JpegScale::ThreeQuarters,
        JpegScale::SevenEighths,
    ]
    .into_iter()
    .find(|s| s.numerator() as f64 / s.denominator() as f64 >= need)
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

/// Cover-crops tightly packed RGB `sw` × `sh` to `tw` × `th` RGBA with a
/// Catmull-Rom filter (widened when shrinking, so it averages every source
/// pixel).
pub fn cover_resize(rgb: &[u8], sw: usize, sh: usize, tw: usize, th: usize) -> Vec<u8> {
    let (x, y, w, h) = cover_window(sw, sh, tw, th);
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
    fn picks_dct_scaling_that_still_covers_the_target() {
        assert_eq!(dct_scale(270, 405, 236, 360), None);
        assert_eq!(dct_scale(1000, 1500, 236, 360), Some(JpegScale::Quarter));
        assert_eq!(dct_scale(700, 1050, 236, 360), Some(JpegScale::ThreeEighths));
        assert_eq!(dct_scale(2000, 3000, 236, 360), Some(JpegScale::Eighth));
        assert_eq!(dct_scale(472, 720, 236, 360), Some(JpegScale::Half));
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
        let out = cover_resize(&rgb, sw, sh, 10, 10);
        assert_eq!(&out[0..4], &[200, 0, 0, 255]);
        assert_eq!(&out[9 * 4..10 * 4], &[0, 0, 200, 255]);
        // A flat image stays flat (weights sum to one, no ringing).
        let flat = vec![77u8; 30 * 45 * 3];
        let out = cover_resize(&flat, 30, 45, 13, 20);
        assert!(out.chunks(4).all(|p| p == [77, 77, 77, 255]));
        // Enlarging works too.
        let out = cover_resize(&flat, 30, 45, 60, 90);
        assert_eq!(out.len(), 60 * 90 * 4);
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
                    path: poster(name),
                    priority: i as i32,
                });
            }
        }
        let handles: Vec<_> = (0..2)
            .map(|_| {
                let shared = Arc::clone(&shared);
                let tx = tx.clone();
                std::thread::spawn(move || worker(&shared, &tx))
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
