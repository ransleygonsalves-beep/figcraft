//! Decoding on the graphics card into a texture of a wgpu Direct3D 12 device gives the frame the
//! CPU decoder gives (the same picture, read back from the texture), not another one, and not an
//! empty texture. Skips without a Direct3D 12 adapter or a hardware video decoder.

use std::sync::Arc;

use crate::gpu::GpuVideo;

const CLIP: &[u8] = include_bytes!("../../render/src/testdata/counter-96x64-24fps.mp4");

fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::DX12;
    let instance = wgpu::Instance::new(desc);
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()
}

/// `tex`'s pixels (RGBA rows), copied back from the card.
fn read_back(device: &wgpu::Device, queue: &wgpu::Queue, tex: &wgpu::Texture) -> Option<Vec<u8>> {
    let (w, h) = (tex.width(), tex.height());
    let row = (w * 4).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) },
        },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let mapped = buf.slice(..).get_mapped_range().ok()?;
    Some((0..h as usize).flat_map(|y| mapped[y * row as usize..y * row as usize + w as usize * 4].to_vec()).collect())
}

/// Mean difference of two RGBA pictures' colour channels.
fn distance(a: &[u8], b: &[u8]) -> f64 {
    let n = a.len().min(b.len()).max(1);
    a.iter().zip(b).enumerate().filter(|(i, _)| i % 4 != 3).map(|(_, (x, y))| f64::from(x.abs_diff(*y))).sum::<f64>() / (n as f64 * 0.75)
}

#[test]
fn the_card_decodes_the_frame_the_cpu_decoder_does() {
    let Some((device, queue)) = device() else {
        eprintln!("skipped: no Direct3D 12 adapter");
        return;
    };
    let gpu = match GpuVideo::open(&device, Arc::new(CLIP.to_vec())) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    assert_eq!((gpu.width, gpu.height), (96, 64));
    let mut cpu = crate::Player::new(crate::Clip::open(Arc::new(CLIP.to_vec())).unwrap()).unwrap();
    let at = |k: usize| (k as f64 + 0.5) / 24.0;
    let card = read_back(&device, &queue, &gpu.frame_at(at(6)).unwrap()).unwrap_or_default();
    let same = cpu.frame(6).unwrap().rgba;
    let other = cpu.frame(12).unwrap().rgba;
    let (near, far) = (distance(&card, &same), distance(&card, &other));
    assert!(near < far, "the card's frame 6 is {near:.1} from the CPU's frame 6 and {far:.1} from its frame 12");
    assert!(card.iter().any(|&b| b > 16), "the texture isn't empty");
}
