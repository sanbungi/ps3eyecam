//! `ps3eyecam probe`: talks to the camera directly, without Windows' camera stack.

use ps3eye_core::*;
use std::io::Write;
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub fn run(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let nums: Vec<u32> = args.iter().filter_map(|s| s.parse().ok()).collect();
    let modes = match nums[..] {
        [w, h, fps] => vec![Mode::find(w, h, fps).ok_or("no such mode")?],
        _ => MODES.to_vec(),
    };
    let snapshot = args.iter().position(|a| a == "--ppm").and_then(|i| args.get(i + 1));
    let mut failed = 0;
    for m in modes {
        let name = format!("{}x{}@{}", m.width, m.height, m.fps);
        match measure(m) {
            Ok((fps, raw, worst)) => {
                let mean = raw.iter().map(|v| *v as u64).sum::<u64>() / raw.len() as u64;
                let (w, h) = (m.width as usize, m.height as usize);
                let mut nv12 = vec![0; PixelFormat::Nv12.frame_size(w, h)];
                let t = Instant::now();
                Converter::new(m.width, m.height).convert(&raw, PixelFormat::Nv12, &mut nv12, w);
                println!(
                    "{name:>12}: {fps:6.2} fps, worst gap {worst:.1?}, raw mean {mean}, convert {:.2?}",
                    t.elapsed()
                );
                if let Some(path) = snapshot {
                    write_ppm(path, &nv12, w, h)?;
                }
            }
            Err(e) => {
                failed += 1;
                println!("{name:>12}: {e}");
            }
        }
    }
    if failed > 0 { Err(format!("{failed} mode(s) failed").into()) } else { Ok(()) }
}

fn measure(m: Mode) -> Result<(f64, Vec<u8>, Duration), String> {
    let (tx, rx) = mpsc::channel();
    let stream = Stream::start(m, Settings::default(), move |e| {
        let _ = tx.send(match e {
            Event::Frame(f) => Ok((Instant::now(), f.to_vec())),
            Event::Interrupted(e) => Err(e.to_string()),
            Event::Lost => Err("camera lost".into()),
        });
    })
    .map_err(|e| e.to_string())?;
    std::thread::sleep(Duration::from_secs(3));
    drop(stream);
    let frames = rx.try_iter().collect::<Result<Vec<_>, _>>()?;
    if frames.len() < 2 {
        return Err(format!("only {} frame(s) in 3 s", frames.len()));
    }
    let span = frames[frames.len() - 1].0 - frames[0].0;
    let worst = frames.windows(2).map(|w| w[1].0 - w[0].0).max().unwrap_or_default();
    let fps = (frames.len() - 1) as f64 / span.as_secs_f64();
    Ok((fps, frames.into_iter().next_back().unwrap_or((Instant::now(), vec![])).1, worst))
}

fn write_ppm(path: &str, nv12: &[u8], w: usize, h: usize) -> std::io::Result<()> {
    let mut out = format!("P6 {w} {h} 255\n").into_bytes();
    for y in 0..h {
        for x in 0..w {
            let l = 1.164 * (nv12[y * w + x] as f32 - 16.0);
            let uv = &nv12[w * h + y / 2 * w + (x & !1)..];
            let (u, v) = (uv[0] as f32 - 128.0, uv[1] as f32 - 128.0);
            out.extend([l + 1.596 * v, l - 0.392 * u - 0.813 * v, l + 2.017 * u].map(|c| c as u8));
        }
    }
    std::fs::File::create(path)?.write_all(&out)
}
