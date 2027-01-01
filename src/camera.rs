//! Видеосообщение («кружок»): камера и микрофон пишутся сразу в H.264 + AAC средствами Windows.
//! Файл собирается в памяти и ложится на диск уже зашифрованным.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use anyhow::Context as _;
use windows::{
    Win32::{
        Foundation::E_INVALIDARG,
        Media::MediaFoundation::*,
        System::Com::CoTaskMemFree,
    },
    core::{BOOL, GUID, IUnknown, Interface as _, Ref, implement},
};

use crate::{calls::picture::mirrored, lang::tr, model::Voice, video, voice::Recorder};

/// Сторона кружка, как у Telegram Desktop.
pub const SIDE: u32 = 400;
/// Короткая сторона кадра в видеозвонке.
const CALL_SIDE: u32 = 720;
/// Дольше Telegram кружки не принимает.
pub const MAX: Duration = Duration::from_secs(60);
const MIN: Duration = Duration::from_millis(700);
const RATE: u32 = 48_000;
/// Единица времени Media Foundation — 100 нс.
const TICKS: u64 = 10_000_000;

#[derive(Default)]
struct Shared {
    /// Последний кадр для показа, как в зеркале; BGRA, `SIDE` на `SIDE`.
    frame: Option<Vec<u8>>,
    /// Сколько уже записано.
    length: Duration,
    levels: Vec<f32>,
    error: Option<String>,
}

pub struct Camera {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    done: Mutex<mpsc::Receiver<anyhow::Result<Voice>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Camera {
    /// `synthetic`: вместо камеры и микрофона — придуманные картинка и звук (демо-режим и тесты).
    pub fn start(synthetic: bool) -> Self {
        let shared: Arc<Mutex<Shared>> = Default::default();
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, done) = mpsc::channel();
        let (into, stopped) = (shared.clone(), stop.clone());
        std::thread::spawn(move || {
            let made = record(synthetic, &into, &stopped, &tx);
            if let Err(e) = made {
                lock(&into).error = Some(e.to_string());
                let _ = tx.send(Err(e));
            }
        });
        Self { shared, stop, done: Mutex::new(done) }
    }

    pub fn length(&self) -> Duration {
        lock(&self.shared).length
    }

    pub fn levels(&self) -> Vec<f32> {
        lock(&self.shared).levels.clone()
    }

    pub fn error(&self) -> Option<String> {
        lock(&self.shared).error.clone()
    }

    /// Новый кадр, если он появился.
    pub fn take_frame(&self) -> Option<Vec<u8>> {
        lock(&self.shared).frame.take()
    }

    /// Останавливает запись и ждёт готовый файл. Долгая работа: не в потоке окна.
    pub fn finish(self) -> anyhow::Result<Voice> {
        self.stop.store(true, Ordering::Relaxed);
        let got = lock(&self.done).recv();
        got.unwrap_or_else(|_| Err(anyhow::anyhow!(tr("запись оборвалась", "the recording broke off"))))
    }
}

/// Брошенная запись выключает камеру; её файл никому не нужен и не сохраняется.
impl Drop for Camera {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Камера видеозвонка, пока он её держит: выключается вместе с этим значением.
pub struct Feed(Arc<AtomicBool>);

impl Drop for Feed {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Отдаёт кадры (ширина, высота, BGRA) со своего потока. `failed` — камеры нет или она отвалилась.
pub fn watch(synthetic: bool, mut got: impl FnMut(u32, u32, Vec<u8>) + Send + 'static, failed: impl FnOnce(String) + Send + 'static) -> Feed {
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    std::thread::spawn(move || {
        let mut run = || -> anyhow::Result<()> {
            if !synthetic {
                video::init_thread()?;
            }
            let mut lens = if synthetic { Lens::Drawn { n: 0 } } else { Lens::open(CALL_SIDE)? };
            while !stopped.load(Ordering::Relaxed) {
                let (w, h, data) = lens.next()?;
                anyhow::ensure!(w.min(h) > 1 && data.len() >= (w * h * 4) as usize, tr("камера не отдаёт картинку", "the camera gives no picture"));
                if !stopped.load(Ordering::Relaxed) {
                    got(w, h, data);
                }
            }
            Ok(())
        };
        if let Err(e) = run()
            && !stopped.load(Ordering::Relaxed)
        {
            failed(e.to_string());
        }
    });
    Feed(stop)
}

/// Откуда кадры.
enum Lens {
    Real { source: IMFMediaSource, stream: video::VideoStream },
    Drawn { n: u32 },
}

impl Drop for Lens {
    fn drop(&mut self) {
        // Без этого огонёк камеры гаснет не сразу.
        if let Self::Real { source, .. } = self {
            let _ = unsafe { source.Shutdown() };
        }
    }
}

/// Все камеры с их именами.
fn cameras() -> anyhow::Result<Vec<(String, IMFActivate)>> {
    unsafe {
        let mut wanted = None;
        MFCreateAttributes(&mut wanted, 1)?;
        let wanted = wanted.ok_or_else(|| anyhow::anyhow!("no attributes"))?;
        wanted.SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID)?;
        let (mut list, mut count) = (std::ptr::null_mut::<Option<IMFActivate>>(), 0u32);
        MFEnumDeviceSources(&wanted, &mut list, &mut count)?;
        // Забираем все: каждую надо отпустить, а список освободить.
        let found: Vec<IMFActivate> = (0..count as usize).filter_map(|i| (*list.add(i)).take()).collect();
        CoTaskMemFree(Some(list as *const _));
        Ok(found.into_iter().map(|c| (name_of(&c), c)).collect())
    }
}

fn name_of(camera: &IMFActivate) -> String {
    let mut name = vec![0u16; 256];
    let mut len = 0;
    match unsafe { camera.GetString(&MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, &mut name, Some(&mut len)) } {
        Ok(()) => String::from_utf16_lossy(&name[..len as usize]),
        Err(_) => String::new(),
    }
}

/// Имена камер для выбора. В демо-режиме устройства не трогаем.
pub fn names() -> Vec<String> {
    if crate::desktop::demo() {
        return vec!["FaceTime HD".into(), "OBS Virtual Camera".into()];
    }
    // Своим потоком: у окна другой способ работы с COM.
    let found = std::thread::spawn(|| -> anyhow::Result<Vec<String>> {
        video::init_thread()?;
        Ok(cameras()?.into_iter().map(|(name, _)| name).filter(|n| !n.is_empty()).collect())
    });
    found.join().ok().and_then(Result::ok).unwrap_or_default()
}

impl Lens {
    /// `side` — какой короткой стороны кадра хватит.
    fn open(side: u32) -> anyhow::Result<Self> {
        let wanted = crate::settings::call_camera();
        let mut found = cameras()?;
        // Выбранной сейчас может не быть: тогда первая, а не отказ.
        let at = found.iter().position(|(name, _)| !wanted.is_empty() && *name == wanted).unwrap_or(0);
        anyhow::ensure!(!found.is_empty(), tr("камера не найдена", "no camera found"));
        let source: IMFMediaSource = unsafe { found.swap_remove(at).1.ActivateObject()? };
        match unsafe { Self::stream(&source, side) } {
            Ok(stream) => Ok(Self::Real { source, stream }),
            Err(e) => {
                let _ = unsafe { source.Shutdown() };
                Err(e)
            }
        }
    }

    unsafe fn stream(source: &IMFMediaSource, side: u32) -> anyhow::Result<video::VideoStream> {
        unsafe {
            let mut options = None;
            MFCreateAttributes(&mut options, 1)?;
            let options = options.ok_or_else(|| anyhow::anyhow!("no attributes"))?;
            options.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
            let reader = MFCreateSourceReaderFromMediaSource(source, &options)?;
            let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let mut modes = Vec::new();
            for i in 0.. {
                let Ok(t) = reader.GetNativeMediaType(stream, i) else { break };
                let (Ok(size), Ok(rate)) = (t.GetUINT64(&MF_MT_FRAME_SIZE), t.GetUINT64(&MF_MT_FRAME_RATE)) else { continue };
                modes.push(((size >> 32) as u32, size as u32, (rate >> 32) as u32 / (rate as u32).max(1)));
            }
            let mode = best(&modes, side).ok_or_else(|| anyhow::anyhow!(tr("камера не отдаёт картинку", "the camera gives no picture")))?;
            video::VideoStream::live(reader, mode)
        }
    }

    /// Следующий кадр: ширина, высота и BGRA.
    fn next(&mut self) -> anyhow::Result<(u32, u32, Vec<u8>)> {
        match self {
            Self::Real { stream, .. } => stream.picture()?.ok_or_else(|| anyhow::anyhow!(tr("камера отключилась", "the camera went away"))),
            Self::Drawn { n } => {
                std::thread::sleep(Duration::from_millis(33));
                *n += 1;
                Ok((480, 360, drawn(480, 360, *n)))
            }
        }
    }
}

/// Самый маленький режим, которого хватает и который не дёргается; иначе самый крупный.
fn best(modes: &[(u32, u32, u32)], side: u32) -> Option<(u32, u32, u32)> {
    let enough = |m: &&(u32, u32, u32)| m.0.min(m.1) >= side && m.2 >= 24;
    let area = |m: &&(u32, u32, u32)| u64::from(m.0) * u64::from(m.1);
    modes.iter().filter(enough).min_by_key(area).or_else(|| modes.iter().max_by_key(area)).copied()
}

/// Картинка для демо: круг ходит по градиенту.
fn drawn(w: u32, h: u32, n: u32) -> Vec<u8> {
    let (cx, cy) = (w as f32 / 2. + (n as f32 / 20.).sin() * 90., h as f32 / 2. + (n as f32 / 27.).cos() * 60.);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let inside = (x as f32 - cx).hypot(y as f32 - cy) < 55.;
            let shade = (60 + y * 110 / h) as u8;
            out.extend_from_slice(&if inside { [90, 190, 250, 255] } else { [shade + 50, shade, 90, 255] });
        }
    }
    out
}

/// Середина кадра квадратом `side` на `side`.
fn square(w: u32, h: u32, data: &[u8], side: u32) -> Vec<u8> {
    let (w, h) = (w as usize, h as usize);
    let cut = w.min(h);
    let (left, top) = ((w - cut) / 2, (h - cut) / 2);
    let k = cut as f32 / side as f32;
    // Точка на исходном кадре и доля следующей за ней: соседние смешиваются.
    let at = |i: u32| {
        let p = ((i as f32 + 0.5) * k - 0.5).clamp(0., (cut - 1) as f32);
        (p as usize, (p as usize + 1).min(cut - 1), p.fract())
    };
    let columns: Vec<_> = (0..side).map(at).collect();
    let mut out = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        let (y0, y1, fy) = at(y);
        let (upper, lower) = ((top + y0) * w, (top + y1) * w);
        for &(x0, x1, fx) in &columns {
            for ch in 0..3 {
                let px = |row: usize, x: usize| f32::from(data[(row + left + x) * 4 + ch]);
                let a = px(upper, x0) + (px(upper, x1) - px(upper, x0)) * fx;
                let b = px(lower, x0) + (px(lower, x1) - px(lower, x0)) * fx;
                out.push((a + (b - a) * fy).round() as u8);
            }
            out.push(255);
        }
    }
    out
}

/// BGRA в NV12 (BT.601): его кодировщик Windows принимает без посредников.
fn nv12(data: &[u8], side: u32) -> Vec<u8> {
    let side = side as usize;
    let rgb = |x: usize, y: usize| {
        let p = &data[(y * side + x) * 4..];
        (i32::from(p[2]), i32::from(p[1]), i32::from(p[0]))
    };
    let mut out = Vec::with_capacity(side * side * 3 / 2);
    for p in data.chunks_exact(4) {
        let (r, g, b) = (i32::from(p[2]), i32::from(p[1]), i32::from(p[0]));
        out.push((((66 * r + 129 * g + 25 * b + 128) >> 8) + 16) as u8);
    }
    for y in (0..side).step_by(2) {
        for x in (0..side).step_by(2) {
            let four = [rgb(x, y), rgb(x + 1, y), rgb(x, y + 1), rgb(x + 1, y + 1)];
            let (r, g, b) = four.iter().fold((2, 2, 2), |s, p| (s.0 + p.0, s.1 + p.1, s.2 + p.2));
            let (r, g, b) = (r / 4, g / 4, b / 4);
            out.push((((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128) as u8);
            out.push((((112 * r - 94 * g - 18 * b + 128) >> 8) + 128) as u8);
        }
    }
    out
}

/// Ролик, пока он пишется: на диск он попадает только зашифрованным.
#[derive(Default)]
struct Memory {
    data: Vec<u8>,
    at: usize,
    /// Сколько байт прошло в каждой операции, которую Windows ещё не закрыла.
    done: HashMap<usize, u32>,
}

impl Memory {
    fn write(&mut self, bytes: &[u8]) -> u32 {
        let end = self.at + bytes.len();
        if self.data.len() < end {
            self.data.resize(end, 0);
        }
        self.data[self.at..end].copy_from_slice(bytes);
        self.at = end;
        bytes.len() as u32
    }

    fn read(&mut self, into: &mut [u8]) -> u32 {
        let from = self.data.get(self.at..).unwrap_or_default();
        let n = from.len().min(into.len());
        into[..n].copy_from_slice(&from[..n]);
        self.at += n;
        n as u32
    }
}

/// Готовый поток Windows поверх памяти для записи MP4 не годится: кодировщик на нём не запускается.
#[implement(IMFByteStream)]
struct InMemory(Arc<Mutex<Memory>>);

impl InMemory {
    fn finish(&self, done: u32, callback: Ref<IMFAsyncCallback>, state: Ref<IUnknown>) -> windows::core::Result<()> {
        unsafe {
            let result = MFCreateAsyncResult(None, callback.as_ref(), state.as_ref())?;
            lock(&self.0).done.insert(result.as_raw() as usize, done);
            MFInvokeCallback(&result)
        }
    }

    fn done(&self, result: Ref<IMFAsyncResult>) -> windows::core::Result<u32> {
        let key = result.ok()?.as_raw() as usize;
        lock(&self.0).done.remove(&key).ok_or_else(|| E_INVALIDARG.into())
    }
}

impl IMFByteStream_Impl for InMemory_Impl {
    fn GetCapabilities(&self) -> windows::core::Result<u32> {
        Ok(MFBYTESTREAM_IS_READABLE | MFBYTESTREAM_IS_WRITABLE | MFBYTESTREAM_IS_SEEKABLE)
    }
    fn GetLength(&self) -> windows::core::Result<u64> {
        Ok(lock(&self.0).data.len() as u64)
    }
    fn SetLength(&self, length: u64) -> windows::core::Result<()> {
        lock(&self.0).data.resize(length as usize, 0);
        Ok(())
    }
    fn GetCurrentPosition(&self) -> windows::core::Result<u64> {
        Ok(lock(&self.0).at as u64)
    }
    fn SetCurrentPosition(&self, at: u64) -> windows::core::Result<()> {
        lock(&self.0).at = at as usize;
        Ok(())
    }
    fn IsEndOfStream(&self) -> windows::core::Result<BOOL> {
        let memory = lock(&self.0);
        Ok((memory.at >= memory.data.len()).into())
    }
    fn Read(&self, into: *mut u8, len: u32, got: *mut u32) -> windows::core::Result<()> {
        // SAFETY: Windows даёт буфер не меньше `len` байт; так же и ниже.
        let n = lock(&self.0).read(unsafe { std::slice::from_raw_parts_mut(into, len as usize) });
        if !got.is_null() {
            unsafe { *got = n };
        }
        Ok(())
    }
    fn BeginRead(&self, into: *mut u8, len: u32, callback: Ref<IMFAsyncCallback>, state: Ref<IUnknown>) -> windows::core::Result<()> {
        let n = lock(&self.0).read(unsafe { std::slice::from_raw_parts_mut(into, len as usize) });
        self.finish(n, callback, state)
    }
    fn EndRead(&self, result: Ref<IMFAsyncResult>) -> windows::core::Result<u32> {
        self.done(result)
    }
    fn Write(&self, from: *const u8, len: u32) -> windows::core::Result<u32> {
        Ok(lock(&self.0).write(unsafe { std::slice::from_raw_parts(from, len as usize) }))
    }
    fn BeginWrite(&self, from: *const u8, len: u32, callback: Ref<IMFAsyncCallback>, state: Ref<IUnknown>) -> windows::core::Result<()> {
        let n = lock(&self.0).write(unsafe { std::slice::from_raw_parts(from, len as usize) });
        self.finish(n, callback, state)
    }
    fn EndWrite(&self, result: Ref<IMFAsyncResult>) -> windows::core::Result<u32> {
        self.done(result)
    }
    fn Seek(&self, origin: MFBYTESTREAM_SEEK_ORIGIN, offset: i64, _: u32) -> windows::core::Result<u64> {
        let mut memory = lock(&self.0);
        let base = if origin == msoCurrent { memory.at as i64 } else { 0 };
        memory.at = usize::try_from(base + offset).map_err(|_| windows::core::Error::from(E_INVALIDARG))?;
        Ok(memory.at as u64)
    }
    fn Flush(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn Close(&self) -> windows::core::Result<()> {
        Ok(())
    }
}

/// Пишет MP4 в память.
struct Writer {
    writer: IMFSinkWriter,
    memory: Arc<Mutex<Memory>>,
    video: u32,
    audio: u32,
}

impl Writer {
    fn new() -> anyhow::Result<Self> {
        let memory = Arc::new(Mutex::new(Memory::default()));
        let bytes: IMFByteStream = InMemory(memory.clone()).into();
        unsafe {
            let mut options = None;
            MFCreateAttributes(&mut options, 2)?;
            let options = options.ok_or_else(|| anyhow::anyhow!("no attributes"))?;
            options.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            // Кадры и звук приходят с настоящей скоростью: придерживать запись незачем.
            options.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
            let writer = MFCreateSinkWriterFromURL(None, &bytes, &options).context("MP4")?;
            let picture = |subtype: &GUID| -> windows::core::Result<IMFMediaType> {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                t.SetGUID(&MF_MT_SUBTYPE, subtype)?;
                t.SetUINT64(&MF_MT_FRAME_SIZE, u64::from(SIDE) << 32 | u64::from(SIDE))?;
                t.SetUINT64(&MF_MT_FRAME_RATE, 30 << 32 | 1)?;
                t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, 1 << 32 | 1)?;
                t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                Ok(t)
            };
            let out = picture(&MFVideoFormat_H264)?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, 1_000_000)?;
            let video = writer.AddStream(&out).context("H.264")?;
            writer.SetInputMediaType(video, &picture(&MFVideoFormat_NV12)?, None).context("NV12")?;
            let sound = |subtype: &GUID| -> windows::core::Result<IMFMediaType> {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                t.SetGUID(&MF_MT_SUBTYPE, subtype)?;
                t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 1)?;
                t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
                t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                Ok(t)
            };
            let out = sound(&MFAudioFormat_AAC)?;
            out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 12_000)?;
            let audio = writer.AddStream(&out).context("AAC")?;
            let input = sound(&MFAudioFormat_PCM)?;
            input.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 2)?;
            input.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE * 2)?;
            writer.SetInputMediaType(audio, &input, None).context("PCM")?;
            writer.BeginWriting().context("start")?;
            Ok(Self { writer, memory, video, audio })
        }
    }

    fn put(&self, stream: u32, bytes: &[u8], at: u64, len: u64) -> anyhow::Result<()> {
        unsafe {
            let buffer = MFCreateMemoryBuffer(bytes.len() as u32)?;
            let mut ptr = std::ptr::null_mut();
            buffer.Lock(&mut ptr, None, None)?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(bytes.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(at as i64)?;
            sample.SetSampleDuration(len as i64)?;
            self.writer.WriteSample(stream, &sample)?;
        }
        Ok(())
    }

    fn picture(&self, frame: &[u8], at: Duration) -> anyhow::Result<()> {
        self.put(self.video, &nv12(frame, SIDE), at.as_nanos() as u64 / 100, TICKS / 30)
    }

    /// `from` — номер первого отсчёта от начала ролика.
    fn sound(&self, samples: &[f32], from: usize) -> anyhow::Result<()> {
        if samples.is_empty() {
            return Ok(());
        }
        let bytes: Vec<u8> = samples.iter().flat_map(|s| ((s.clamp(-1., 1.) * 32_767.) as i16).to_le_bytes()).collect();
        let ticks = |n: usize| n as u64 * TICKS / u64::from(RATE);
        self.put(self.audio, &bytes, ticks(from), ticks(samples.len()))
    }

    fn finish(self) -> anyhow::Result<Vec<u8>> {
        unsafe {
            self.writer.Finalize().context("finish")?;
        }
        let out = std::mem::take(&mut lock(&self.memory).data);
        anyhow::ensure!(!out.is_empty(), "an empty recording");
        Ok(out)
    }
}

/// Звук встаёт на своё место в ролике: микрофон включается не тогда же, что камера.
#[derive(Default)]
struct Sound {
    /// Сколько отсчётов записи пропустить (камера включилась позже) или сколько тишины вставить.
    skip: Option<(usize, usize)>,
    /// Сколько уже ушло в ролик.
    put: usize,
}

impl Sound {
    /// Очередной кусок: с какого отсчёта ролика он начинается и сам звук. `begun` — сколько ролику,
    /// `recorded` — сколько уже записал микрофон.
    fn next(&mut self, recorder: &Recorder, begun: Duration) -> (usize, Vec<f32>) {
        let count = |s: f32| (s.max(0.) * RATE as f32) as usize;
        let have = recorder.seconds();
        if have <= 0. {
            return (self.put, Vec::new());
        }
        let lag = begun.as_secs_f32() - have;
        let (skip, gap) = *self.skip.get_or_insert((count(-lag), count(lag)));
        let from = self.put;
        let mut out = vec![0.; gap.saturating_sub(from)];
        out.extend(recorder.since(skip + (from + out.len()).saturating_sub(gap), RATE));
        self.put += out.len();
        (from, out)
    }
}

fn record(synthetic: bool, shared: &Mutex<Shared>, stop: &AtomicBool, done: &mpsc::Sender<anyhow::Result<Voice>>) -> anyhow::Result<()> {
    if !synthetic {
        video::init_thread()?;
    }
    let mut lens = if synthetic { Lens::Drawn { n: 0 } } else { Lens::open(SIDE)? };
    let recorder = Recorder::start(synthetic);
    // Под демо кодировщика может не быть: запись всё равно должна показываться.
    let writer = if synthetic { video::init_thread().and_then(|()| Writer::new()).inspect_err(|e| eprintln!("camera: {e:#}")).ok() } else { Some(Writer::new()?) };
    let (mut started, mut sound, mut cover) = (None::<Instant>, Sound::default(), None);
    let mut length = Duration::ZERO;
    while !stop.load(Ordering::Relaxed) && length < MAX {
        let (w, h, data) = lens.next()?;
        anyhow::ensure!(w.min(h) > 1 && data.len() >= (w * h * 4) as usize, tr("камера не отдаёт картинку", "the camera gives no picture"));
        if let Some(e) = recorder.error() {
            anyhow::bail!(e);
        }
        let frame = square(w, h, &data, SIDE);
        length = started.get_or_insert_with(Instant::now).elapsed();
        if let Some(writer) = &writer {
            writer.picture(&frame, length)?;
            let (from, samples) = sound.next(&recorder, length);
            writer.sound(&samples, from)?;
        }
        // Первые кадры камеры часто тёмные: на обложку идёт кадр чуть позже.
        if cover.is_none() || length < Duration::from_millis(600) {
            cover = Some(frame.clone());
        }
        let mut s = lock(shared);
        s.frame = Some(mirrored(&frame, SIDE));
        s.length = length;
        s.levels = recorder.levels(40);
    }
    drop(lens);
    // Минута вышла раньше, чем нажали «отправить»: ждём решения с выключенной камерой.
    let (samples, _) = recorder.finish();
    drop(samples);
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(30));
    }
    // Отменили: слушать некому, но узнать об этом можно, только отправив.
    let made = save(writer, length, cover);
    if let Err(mpsc::SendError(Ok(voice))) = done.send(made) {
        let _ = std::fs::remove_file(voice.path);
    }
    Ok(())
}

fn save(writer: Option<Writer>, length: Duration, cover: Option<Vec<u8>>) -> anyhow::Result<Voice> {
    anyhow::ensure!(length >= MIN, tr("запись слишком короткая", "the recording is too short"));
    let cover = cover.ok_or_else(|| anyhow::anyhow!(tr("нет кадров", "no frames")))?;
    let rgb: Vec<u8> = cover.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
    let small = image::RgbImage::from_raw(SIDE, SIDE, rgb).ok_or_else(|| anyhow::anyhow!(tr("кадр обрезан", "truncated frame")))?;
    let mut jpeg = Vec::new();
    let small = image::imageops::thumbnail(&small, 320, 320);
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 85).encode_image(&small)?;
    let bytes = match writer {
        Some(writer) => writer.finish()?,
        None => Vec::new(),
    };
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let path = crate::outgoing::temp_media().join(format!("round-{}-{stamp}.mp4", std::process::id()));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::vault::write(&path, &bytes)?;
    Ok(Voice { path, seconds: length.as_secs_f32().round().max(1.) as u32, waveform: Vec::new(), round: Some(jpeg) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_smallest_smooth_mode_that_fits_wins() {
        let modes = [(1920, 1080, 30), (640, 480, 30), (640, 480, 15), (320, 240, 30), (1280, 720, 60)];
        assert_eq!(best(&modes, SIDE), Some((640, 480, 30)));
        assert_eq!(best(&modes, CALL_SIDE), Some((1280, 720, 60)));
        // Ничего подходящего: берём самое крупное из того, что есть.
        assert_eq!(best(&[(320, 240, 30), (352, 288, 15)], SIDE), Some((352, 288, 15)));
        assert_eq!(best(&[], SIDE), None);
    }

    #[test]
    fn the_middle_is_cut_out_and_mirrored_only_for_the_window() {
        // Ширина втрое больше высоты: слева синее, в середине зелёное и красное, справа синее.
        let (w, h) = (12, 4);
        let color = |x: u32| match x {
            4 | 5 => [0, 255, 0, 255],
            6 | 7 => [0, 0, 255, 255],
            _ => [255, 0, 0, 255],
        };
        let data: Vec<u8> = (0..h).flat_map(|_| (0..w).flat_map(color)).collect();
        let cut = square(w, h, &data, 4);
        assert_eq!((&cut[..4], &cut[12..16]), ([0, 255, 0, 255].as_slice(), [0, 0, 255, 255].as_slice()));
        assert_eq!(&mirrored(&cut, 4)[..4], [0, 0, 255, 255]);
    }

    #[test]
    fn grey_stays_grey_in_nv12() {
        let out = nv12(&[128, 128, 128, 255].repeat(16), 4);
        assert_eq!(out.len(), 24);
        assert!(out[..16].iter().all(|y| (124..=128).contains(y)) && out[16..].iter().all(|c| (127..=129).contains(c)));
    }

    /// Настоящий кодировщик Windows: под Wine его нет.
    #[test]
    fn a_recorded_round_message_plays_back() {
        video::init_thread().unwrap();
        // Запись в демо обходится и без кодировщика, поэтому его ошибку видно только здесь.
        if let Err(e) = Writer::new() {
            panic!("{e:#}");
        }
        let camera = Camera::start(true);
        let deadline = Instant::now() + Duration::from_secs(40);
        while camera.length() < Duration::from_millis(1500) && Instant::now() < deadline {
            assert_eq!(camera.error(), None);
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(camera.take_frame().is_some_and(|f| f.len() == (SIDE * SIDE * 4) as usize));
        let voice = camera.finish().unwrap();
        assert!(voice.round.as_ref().is_some_and(|jpeg| jpeg.starts_with(&[0xff, 0xd8])));
        assert!(crate::vault::is_sealed(&voice.path));
        assert!(std::fs::metadata(&voice.path).unwrap().len() > 2000, "an empty recording");
        let cover = std::env::temp_dir().join(format!("ciel-test-round-{}.jpg", std::process::id()));
        let (w, h, length) = video::probe(&voice.path, &cover).unwrap();
        let _ = std::fs::remove_file(cover);
        let _ = std::fs::remove_file(voice.path);
        assert_eq!((w, h), (SIDE as i32, SIDE as i32));
        assert!((1300..4000).contains(&length.as_millis()), "{length:?}");
    }

    #[test]
    fn a_late_microphone_gets_silence_in_front() {
        let recorder = Recorder::start(true);
        let deadline = Instant::now() + Duration::from_secs(30);
        while recorder.seconds() < 0.1 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut sound = Sound::default();
        let (from, first) = sound.next(&recorder, Duration::from_secs(5));
        assert_eq!(from, 0);
        assert!(first.len() > 4 * RATE as usize && first[..RATE as usize].iter().all(|s| *s == 0.));
        let (from, _) = sound.next(&recorder, Duration::from_secs(5));
        assert_eq!(from, first.len());
    }
}
