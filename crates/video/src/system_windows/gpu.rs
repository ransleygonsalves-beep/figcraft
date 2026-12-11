//! Videos decoded by the graphics card straight into textures the GPU canvas draws, as browsers
//! play video: Windows' hardware decoder and video processor work on a Direct3D 11 device on the
//! canvas's own adapter, and each frame is copied (on the card) into a texture shared with the
//! canvas's Direct3D 12 device. No frame passes through main memory.
//!
//! Inside the fork's one `unsafe` exception (see CLAUDE.md, This fork): Media Foundation, Direct3D
//! and wgpu's hal interop are `unsafe` by nature; each block says why it holds.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use windows::Win32::Foundation::{CloseHandle, E_FAIL, GENERIC_ALL, HMODULE};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_QUERY_DESC,
    D3D11_QUERY_EVENT, D3D11_RESOURCE_MISC_SHARED, D3D11_RESOURCE_MISC_SHARED_NTHANDLE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Query, ID3D11Texture2D,
};
use windows::Win32::Graphics::Direct3D12::{ID3D12Device, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory4, IDXGIResource1};
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFDXGIBuffer, IMFDXGIDeviceManager, IMFSample, IMFSourceReader, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_D3D_MANAGER,
    MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READERF_ENDOFSTREAM, MF_VERSION,
    MFCreateAttributes, MFCreateDXGIDeviceManager, MFCreateMFByteStreamOnStream, MFCreateMediaType, MFCreateSourceReaderFromByteStream,
    MFMediaType_Video, MFSTARTUP_NOSOCKET, MFStartup,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::{GUID, Interface};

/// Media Foundation's RGBA video format (bytes R, G, B, A; Direct3D's `A8B8G8R8`, format 32, in the
/// media subtype pattern), which the bindings leave out.
const MF_VIDEO_FORMAT_ABGR32: GUID = GUID::from_u128(0x0000_0020_0000_0010_8000_00aa_0038_9b71);

/// Textures a video's frames are copied into in turn: a frame handed out stays untouched until as
/// many more have been decoded (playback holds a few: the one shown and those read ahead).
const SLOTS: usize = 8;

/// A video playing on the graphics card (its decoder lives on a thread of its own).
pub struct GpuVideo {
    tx: Sender<Req>,
    pub width: u32,
    pub height: u32,
}

/// A decoded frame: a texture of the canvas's device (RGBA, opaque), drawable and copyable.
pub type GpuFrame = wgpu::Texture;

enum Req {
    Frame { t: f64, reply: Sender<Result<GpuFrame, String>> },
}

impl GpuVideo {
    /// Open `bytes` for decoding into textures of `device` (a Direct3D 12 device of wgpu's): `Err`
    /// says why it can't (another graphics backend, no hardware decoder, a codec Windows lacks).
    pub fn open(device: &wgpu::Device, bytes: Arc<Vec<u8>>) -> Result<GpuVideo, String> {
        let (tx, rx) = channel();
        let (reply, opened) = channel();
        let device = device.clone();
        std::thread::Builder::new()
            .name("figcraft-video-gpu".into())
            .spawn(move || run(&device, &bytes, &reply, &rx))
            .map_err(|e| format!("the video thread couldn't start: {e}"))?;
        let (width, height) = opened.recv().map_err(|_| "the video thread stopped".to_string())??;
        Ok(GpuVideo { tx, width, height })
    }

    /// The frame showing `t` seconds in (from the first frame), decoded on the card.
    pub fn frame_at(&self, t: f64) -> Result<GpuFrame, String> {
        let (reply, rx) = channel();
        self.tx.send(Req::Frame { t, reply }).map_err(|_| "the video thread stopped")?;
        rx.recv().map_err(|_| "the video thread stopped".to_string())?
    }
}

/// The decoder's thread: open, answer frame requests until the video is dropped.
fn run(device: &wgpu::Device, bytes: &[u8], opened: &Sender<Result<(u32, u32), String>>, rx: &Receiver<Req>) {
    // SAFETY: first thing on this new thread, which no one else initialises; Media Foundation's
    // start-up with the version these bindings were made for.
    let ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() && MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_ok() };
    let mut v = match ready.then(|| Video::open(device, bytes)) {
        Some(Ok(v)) => v,
        Some(Err(e)) => {
            let _ = opened.send(Err(e));
            return;
        }
        None => {
            let _ = opened.send(Err("Windows' video decoding isn't available".into()));
            return;
        }
    };
    let _ = opened.send(Ok((v.width, v.height)));
    for req in rx {
        match req {
            Req::Frame { t, reply } => {
                let _ = reply.send(v.frame_at(t));
            }
        }
    }
}

fn failed(what: &str) -> impl Fn(windows::core::Error) -> String + '_ {
    move |e| format!("{what}: {}", e.message())
}

/// One open video and its textures.
struct Video {
    reader: IMFSourceReader,
    context: ID3D11DeviceContext,
    done: ID3D11Query,
    width: u32,
    height: u32,
    /// The first frame's time (100 ns units): the file's times count from it.
    start: i64,
    /// The last two samples read with their times: the first shows until the second's.
    samples: VecDeque<(i64, IMFSample)>,
    ended: bool,
    slots: Vec<(ID3D11Texture2D, GpuFrame)>,
    next: usize,
}

impl Video {
    fn open(device: &wgpu::Device, bytes: &[u8]) -> Result<Video, String> {
        let d3d12 = d3d12_device(device)?;
        let (d3d11, context) = d3d11_device_like(&d3d12)?;
        let reader = reader(bytes, &d3d11)?;
        // SAFETY: live COM objects made above on this thread; out-pointers to locals.
        let (width, height, done) = unsafe {
            let video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let got = reader.GetCurrentMediaType(video).map_err(failed("the video couldn't be opened"))?;
            let size = got.GetUINT64(&MF_MT_FRAME_SIZE).map_err(failed("the video has no size"))?;
            let desc = D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 };
            let mut done = None;
            d3d11.CreateQuery(&desc, Some(&mut done)).map_err(failed("the graphics card can't be waited on"))?;
            ((size >> 32) as u32, (size & 0xffff_ffff) as u32, done.ok_or("the graphics card can't be waited on")?)
        };
        if width == 0 || height == 0 || width > crate::MAX_SIDE || height > crate::MAX_SIDE {
            return Err(format!("the video is {width} × {height}: at most {} pixels a side", crate::MAX_SIDE));
        }
        let slots = (0..SLOTS).map(|_| shared_texture(device, &d3d11, &d3d12, width, height)).collect::<Result<Vec<_>, _>>()?;
        let mut v = Video { reader, context, done, width, height, start: 0, samples: VecDeque::new(), ended: false, slots, next: 0 };
        // The first frame says when the file's time starts.
        v.read_one()?;
        v.start = v.samples.front().map_or(0, |s| s.0);
        Ok(v)
    }

    /// Read the next sample (keeping the last two); false at the end of the stream.
    fn read_one(&mut self) -> Result<bool, String> {
        let video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        for _ in 0..64 {
            let (mut flags, mut stamp, mut sample) = (0u32, 0i64, None);
            // SAFETY: a live reader of this thread; out-pointers to locals.
            unsafe { self.reader.ReadSample(video, 0, None, Some(&mut flags), Some(&mut stamp), Some(&mut sample)) }
                .map_err(failed("the video couldn't be decoded"))?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                self.ended = true;
                return Ok(false);
            }
            let Some(sample) = sample else { continue };
            self.samples.push_back((stamp, sample));
            while self.samples.len() > 2 {
                self.samples.pop_front();
            }
            return Ok(true);
        }
        Err("the video couldn't be decoded".into())
    }

    /// The sample showing at `target` (100 ns units), if the last two read hold it.
    fn showing(&self, target: i64) -> Option<IMFSample> {
        match (self.samples.front(), self.samples.get(1)) {
            (Some(a), Some(b)) if a.0 <= target && target < b.0 => Some(a.1.clone()),
            (_, Some(b)) if self.ended && b.0 <= target => Some(b.1.clone()),
            (Some(a), None) if self.ended && a.0 <= target => Some(a.1.clone()),
            _ => None,
        }
    }

    /// The frame showing at `t` seconds, as the CPU decoder finds it (read on when it's under a
    /// second ahead, else seek), copied into the next texture.
    fn frame_at(&mut self, t: f64) -> Result<GpuFrame, String> {
        let target = self.start + (t.max(0.0) * 10_000_000.0) as i64;
        let sample = match self.showing(target) {
            Some(s) => s,
            None => self.decode_to(target)?,
        };
        self.copy_out(&sample)
    }

    fn decode_to(&mut self, target: i64) -> Result<IMFSample, String> {
        let near = self.samples.back().is_some_and(|b| target >= b.0 && target - b.0 < 10_000_000);
        if !near {
            // SAFETY: a live reader of this thread and a PROPVARIANT that lives across the call.
            unsafe {
                let pos = PROPVARIANT::from(target.max(self.start));
                self.reader.SetCurrentPosition(&GUID::zeroed(), &pos).map_err(failed("the video couldn't seek"))?;
            }
            self.samples.clear();
            self.ended = false;
        }
        for _ in 0..crate::MAX_FRAMES {
            if let Some(s) = self.showing(target) {
                return Ok(s);
            }
            if !self.read_one()? {
                return self.samples.back().map(|s| s.1.clone()).ok_or_else(|| "no frame of the video could be decoded".into());
            }
            // The seek landed after the target (its first frame): that one shows.
            if let (Some(a), None) = (self.samples.front(), self.samples.get(1))
                && a.0 > target
            {
                return Ok(a.1.clone());
            }
        }
        Err("the video couldn't be decoded".into())
    }

    /// Copy `sample`'s picture into the next shared texture, wait for the copy, and hand it out.
    fn copy_out(&mut self, sample: &IMFSample) -> Result<GpuFrame, String> {
        let (dst, frame) = self.slots.get(self.next).ok_or("no texture to decode into")?.clone();
        self.next = (self.next + 1) % SLOTS;
        // SAFETY: the sample's buffer is a DXGI surface of this thread's Direct3D 11 device (the
        // reader decodes on it); the copy stays within both textures, which have the same size and
        // format; the event query is this device's and is read until the copy has finished, so the
        // Direct3D 12 side never reads a half-written frame.
        unsafe {
            let buffer = sample.GetBufferByIndex(0).map_err(failed("the video couldn't be decoded"))?;
            let dxgi: IMFDXGIBuffer = buffer.cast().map_err(failed("the frame isn't on the graphics card"))?;
            let mut src: Option<ID3D11Texture2D> = None;
            dxgi.GetResource(&ID3D11Texture2D::IID, &mut src as *mut _ as *mut _).map_err(failed("the frame isn't on the graphics card"))?;
            let src = src.ok_or("the frame isn't on the graphics card")?;
            let index = dxgi.GetSubresourceIndex().map_err(failed("the frame isn't on the graphics card"))?;
            self.context.CopySubresourceRegion(&dst, 0, 0, 0, 0, &src, index, None);
            self.context.End(&self.done);
            self.context.Flush();
            // The event query answers TRUE once the copy has run on the card.
            for _ in 0..200_000 {
                let mut finished = windows::core::BOOL(0);
                let read = self.context.GetData(&self.done, Some(&mut finished as *mut _ as *mut _), size_of::<windows::core::BOOL>() as u32, 0);
                if read.is_ok() && finished.as_bool() {
                    break;
                }
                std::thread::yield_now();
            }
        }
        Ok(frame)
    }
}

/// wgpu's Direct3D 12 device under `device` (`Err` on another backend).
fn d3d12_device(device: &wgpu::Device) -> Result<ID3D12Device, String> {
    // SAFETY: only the device's handle is taken (a COM reference of its own); nothing of wgpu's is
    // destroyed or changed through it.
    unsafe {
        let hal = device.as_hal::<wgpu::hal::api::Dx12>().ok_or("the canvas isn't drawn with Direct3D 12")?;
        Ok(hal.raw_device().clone())
    }
}

/// A Direct3D 11 device (and its context) on the adapter `d3d12` runs on, with video support,
/// protected for use from the decoder's own threads.
fn d3d11_device_like(d3d12: &ID3D12Device) -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
    // SAFETY: plain values and out-pointers to locals that live across each call; the factory,
    // adapter and device are live COM objects made just before they are used, on this thread.
    unsafe {
        let luid = d3d12.GetAdapterLuid();
        let factory: IDXGIFactory4 = CreateDXGIFactory1().map_err(failed("the graphics card couldn't be found"))?;
        let adapter: IDXGIAdapter1 = factory.EnumAdapterByLuid(luid).map_err(failed("the graphics card couldn't be found"))?;
        let (mut device, mut context) = (None, None);
        D3D11CreateDevice(
            &adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .map_err(failed("the graphics card can't decode video"))?;
        let device = device.ok_or("the graphics card can't decode video")?;
        let context = context.ok_or("the graphics card can't decode video")?;
        let _ = device.cast::<ID3D11Multithread>().map_err(failed("the graphics card can't decode video"))?.SetMultithreadProtected(true);
        Ok((device, context))
    }
}

/// A source reader for `bytes` decoding on `d3d11`'s hardware decoder, giving RGBA frames on the card.
fn reader(bytes: &[u8], d3d11: &ID3D11Device) -> Result<IMFSourceReader, String> {
    // SAFETY: each call gets live COM objects made just before it on this thread, plain values,
    // and out-pointers to locals; `bytes` is copied by SHCreateMemStream.
    unsafe {
        let (mut token, mut manager): (u32, Option<IMFDXGIDeviceManager>) = (0, None);
        MFCreateDXGIDeviceManager(&mut token, &mut manager).map_err(failed("the graphics card can't decode video"))?;
        let manager = manager.ok_or("the graphics card can't decode video")?;
        manager.ResetDevice(d3d11, token).map_err(failed("the graphics card can't decode video"))?;
        let stream = SHCreateMemStream(Some(bytes)).ok_or("the video couldn't be read into memory")?;
        let bs = MFCreateMFByteStreamOnStream(&stream).map_err(failed("the video couldn't be opened"))?;
        let mut attrs: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attrs, 3).map_err(failed("the video couldn't be opened"))?;
        let attrs = attrs.ok_or("the video couldn't be opened")?;
        attrs.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &manager).map_err(failed("the video couldn't be opened"))?;
        attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1).map_err(failed("the video couldn't be opened"))?;
        attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1).map_err(failed("the video couldn't be opened"))?;
        let reader = MFCreateSourceReaderFromByteStream(&bs, &attrs).map_err(failed("Windows can't play this video"))?;
        let video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).map_err(failed("the video couldn't be opened"))?;
        reader.SetStreamSelection(video, true).map_err(failed("the video has no picture"))?;
        let want = MFCreateMediaType().map_err(failed("the video couldn't be opened"))?;
        want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(failed("the video couldn't be opened"))?;
        // Bytes R, G, B, A: what the canvas draws from.
        want.SetGUID(&MF_MT_SUBTYPE, &MF_VIDEO_FORMAT_ABGR32).map_err(failed("the video couldn't be opened"))?;
        reader.SetCurrentMediaType(video, None, &want).map_err(failed("the graphics card can't give this video as RGBA"))?;
        Ok(reader)
    }
}

/// A `width` × `height` RGBA texture made on `d3d11` and opened on `d3d12`, as a wgpu texture of
/// `device` (they share its memory).
fn shared_texture(
    device: &wgpu::Device,
    d3d11: &ID3D11Device,
    d3d12: &ID3D12Device,
    width: u32,
    height: u32,
) -> Result<(ID3D11Texture2D, GpuFrame), String> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
        CPUAccessFlags: 0,
        MiscFlags: (D3D11_RESOURCE_MISC_SHARED.0 | D3D11_RESOURCE_MISC_SHARED_NTHANDLE.0) as u32,
    };
    // SAFETY: the description is complete and valid for a shareable texture; the handle is closed
    // once the Direct3D 12 device holds the resource; the wgpu texture wraps a resource of wgpu's
    // own device, made to the description given it (size, format, one mip level and sample), not
    // yet used, in the common state its first barrier starts from.
    unsafe {
        let mut tex = None;
        d3d11.CreateTexture2D(&desc, None, Some(&mut tex)).map_err(failed("the graphics card couldn't make a frame texture"))?;
        let tex: ID3D11Texture2D = tex.ok_or("the graphics card couldn't make a frame texture")?;
        let shared: IDXGIResource1 = tex.cast().map_err(failed("the frame texture can't be shared"))?;
        let handle = shared.CreateSharedHandle(None, GENERIC_ALL.0, None).map_err(failed("the frame texture can't be shared"))?;
        let mut resource: Option<ID3D12Resource> = None;
        let opened = d3d12.OpenSharedHandle(handle, &mut resource);
        let _ = CloseHandle(handle);
        opened.map_err(failed("the canvas can't open the frame texture"))?;
        let resource = resource.ok_or_else(|| windows::core::Error::from(E_FAIL)).map_err(failed("the canvas can't open the frame texture"))?;
        let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        let hal = wgpu::hal::dx12::Device::texture_from_raw(resource, wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureDimension::D2, size, 1, 1);
        let frame = device.create_texture_from_hal::<wgpu::hal::api::Dx12>(
            hal,
            &wgpu::TextureDescriptor {
                label: Some("video frame"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::TextureUses::UNINITIALIZED,
        );
        Ok((tex, frame))
    }
}
