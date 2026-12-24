// PROTOTYPE, not for main: pipes presented frames to ffmpeg.
// See: tools/video-capture-prototype/README.md
use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

pub static TMP_VIDEO_RECORD: AtomicBool = AtomicBool::new(false);
static ENCODER: Mutex<Option<Child>> = Mutex::new(None);

pub fn tmp_video_on() -> bool {
    std::env::var_os("TMP_VIDEO_OUT").is_some()
}

pub fn tmp_video_finish() {
    if let Some(mut child) = ENCODER.lock().unwrap().take() {
        drop(child.stdin.take());
        println!("ffmpeg: {:?}", child.wait());
    }
}

pub(super) fn record(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture) {
    if !tmp_video_on() || !TMP_VIDEO_RECORD.load(Ordering::Relaxed) {
        return;
    }
    let (w, h) = (texture.width(), texture.height());
    let row = (w * 4).div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("tmp video"),
        size: u64::from(row) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(h),
            },
        },
        texture.size(),
    );
    queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let mapped = buffer.slice(..).get_mapped_range();
    let mut slot = ENCODER.lock().unwrap();
    let child = slot.get_or_insert_with(|| {
        let format = match texture.format() {
            wgpu::TextureFormat::Bgra8UnormSrgb | wgpu::TextureFormat::Bgra8Unorm => "bgra",
            _ => "rgba",
        };
        println!("recording {w}x{h} {:?}", texture.format());
        Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "rawvideo"])
            .args(["-pix_fmt", format, "-s", &format!("{w}x{h}"), "-r", "60", "-i", "-"])
            .args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "12"])
            .args(["-pix_fmt", "yuv420p"])
            .arg(std::env::var_os("TMP_VIDEO_OUT").unwrap())
            .stdin(Stdio::piped())
            .spawn()
            .expect("ffmpeg")
    });
    let stdin = child.stdin.as_mut().unwrap();
    for line in mapped.unwrap().chunks(row as usize) {
        stdin.write_all(&line[..(w * 4) as usize]).unwrap();
    }
}