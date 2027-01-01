//! Looks at a file: a small picture of it for the cards, and what is really in it.
use super::{
    gpu::Card,
    picture::{com, grey, load, Picture, Want},
    player::{plain, Scaler},
    scene::Scene,
    video::{Frame, Media, Video, SECOND},
    Facts, Res,
};
use std::{path::Path, slice, sync::Arc};
use windows::{
    core::Result as Win,
    Win32::{
        Foundation::POINT,
        Graphics::{Direct3D11::*, Dxgi::Common::*, Gdi::*},
    },
};

/// On a thread of its own, because the caller may have promised Windows something else about threads.
fn apart<T: Send>(work: impl FnOnce() -> Res<T> + Send) -> Res<T> {
    std::thread::scope(|s| {
        s.spawn(|| {
            com();
            work()
        })
        .join()
        .unwrap_or_else(|_| Err("The file could not be looked at.".into()))
    })
}

/// The card of the main screen. Wallpapers that run in this program share it.
fn main_card() -> Win<Arc<Card>> {
    Card::of(unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) })
}

pub fn still(file: &Path, to: &Path, longest: u32) -> Res<Facts> {
    apart(|| {
        // Only a picture opens as a picture.
        if let Ok((small, (width, height))) = load(file, Want::Longest(longest)) {
            small.save(to)?;
            let part = grey(file).map_or(0.0, |(px, w, h)| sharp(&px, w, h, w));
            return Ok(Facts { width, height, seconds: 0.0, sharp: (part * width.max(height) as f32) as u32 });
        }
        let _media = Media::start().map_err(|e| plain(&e))?;
        let (picture, facts) = of_video(file, longest).map_err(|e| plain(&e))?;
        picture.save(to)?;
        Ok(facts)
    })
}

/// Two files with the same picture, even when one of them was saved anew and lost a little.
pub fn alike(a: &Path, b: &Path) -> bool {
    apart(|| Ok(matches!((grey(a), grey(b)), (Ok(a), Ok(b)) if (a.1, a.2) == (b.1, b.2) && near(&a.0, &b.0)))).unwrap_or(false)
}

/// At a sharp edge a few points lose more than all the others, so one in a thousand may.
fn near(a: &[u8], b: &[u8]) -> bool {
    let (sum, far) = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).fold((0, 0), |(sum, far), d| (sum + d as usize, far + (d > 8) as usize));
    sum <= a.len() && far * 1000 <= a.len()
}

/// How far into the film a good picture is looked for, one after the other. The first ones are often black.
const PLACES: [f64; 6] = [0.3, 0.55, 0.1, 0.75, 0.9, 0.0];
/// So many are measured, because one alone can be blurred by a movement.
const ENOUGH: usize = 2;

fn of_video(file: &Path, longest: u32) -> Win<(Picture, Facts)> {
    let card = main_card()?;
    let mut video = Video::open(&card, &file.to_string_lossy())?;
    let length = video.length()?;
    let (mut best, mut most, mut good, mut found) = (None, -1.0, 0, (0, 0));
    let mut sharpest = 0f32;
    let mut tools: Option<(Scaler, ID3D11Texture2D)> = None;
    for part in PLACES {
        let frame = match video.near((length as f64 * part) as i64) {
            Ok(f) => f,
            // A damaged part. The others can be fine.
            Err(_) if best.is_some() => continue,
            Err(e) if part == 0.0 => return Err(e),
            Err(_) => continue,
        };
        let real = frame.look.size();
        if real != found {
            let small = Want::Longest(longest).of(real).0;
            let to = card.texture(small, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_RENDER_TARGET)?;
            (found, tools) = (real, Some((Scaler::new(&card, &frame, small)?, to)));
        }
        let Some((scaler, to)) = &tools else { continue };
        scaler.draw(&card, &frame, to)?;
        let small = card.read(to)?;
        let (light, contrast) = mood(&small);
        // A picture is not good when it is black, white or nearly empty.
        let fine = (24.0..235.0).contains(&light) && contrast > 10.0;
        let score = contrast + if fine { 1000.0 - part as f32 } else { 0.0 };
        // Of the good ones the first is taken, of the others the one with the most in it.
        if score > most && !(fine && good > 0) {
            (best, most) = (Some(small), score);
        }
        if fine || contrast > 4.0 {
            sharpest = sharpest.max(sharp_of(&card, &frame)?);
            good += fine as usize;
        }
        if good >= ENOUGH || length == 0 {
            break;
        }
    }
    let picture = best.ok_or(windows::Win32::Media::MediaFoundation::MF_E_INVALID_STREAM_DATA)?;
    Ok((picture, Facts { width: found.0, height: found.1, seconds: length as f32 / SECOND as f32, sharp: (sharpest * found.0.max(found.1) as f32) as u32 }))
}

/// How bright a picture is, and how much its pixels differ.
fn mood(p: &Picture) -> (f32, f32) {
    let light: Vec<f32> = p.px.chunks_exact(4).step_by(7).map(|p| 0.114 * p[0] as f32 + 0.587 * p[1] as f32 + 0.299 * p[2] as f32).collect();
    let n = light.len().max(1) as f32;
    let mean = light.iter().sum::<f32>() / n;
    (mean, (light.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / n).sqrt())
}

/// Fetches the brightness of a picture of the film and measures it.
fn sharp_of(card: &Card, frame: &Frame) -> Win<f32> {
    let _lock = card.lock();
    let [x, y, w, h] = frame.look.seen;
    unsafe {
        let mut d = D3D11_TEXTURE2D_DESC::default();
        frame.texture.GetDesc(&mut d);
        let wide = d.Format == DXGI_FORMAT_P010;
        d = D3D11_TEXTURE2D_DESC { ArraySize: 1, Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, MiscFlags: 0, ..d };
        let mut copy = None;
        card.device.CreateTexture2D(&d, None, Some(&mut copy))?;
        let copy: ID3D11Texture2D = copy.unwrap();
        card.context.CopySubresourceRegion(&copy, 0, 0, 0, 0, &frame.texture, frame.slice, None);
        let mut there = D3D11_MAPPED_SUBRESOURCE::default();
        card.context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut there))?;
        let (line, all) = (there.RowPitch as usize, slice::from_raw_parts(there.pData as *const u8, there.RowPitch as usize * d.Height as usize));
        let (w, h, x, y) = (w as usize, h as usize, x as usize, y as usize);
        let done = if wide {
            // Ten bits: the upper byte is what eight bits would be.
            let px: Vec<u8> = (0..h).flat_map(|row| all[(y + row) * line + x * 2..][..w * 2].iter().skip(1).step_by(2).copied()).collect();
            sharp(&px, w, h, w)
        } else {
            sharp(&all[y * line + x..], w, h, line)
        };
        card.context.Unmap(&copy, 0);
        Ok(done)
    }
}

/// The parts of a picture that are looked at: so many pixels wide and high, and so many of them, those with the most in them.
const TILE: usize = 256;
const TILES: usize = 12;

/// How small a picture can be made without anybody seeing a difference: small and large again, compared with itself. 1: every pixel counts,
/// 0: there is nothing in it to tell by. `line`: bytes from one row to the next.
fn sharp(px: &[u8], w: usize, h: usize, line: usize) -> f32 {
    if w < TILE || h < TILE {
        return 1.0;
    }
    let mut tiles: Vec<(u32, usize)> = vec![];
    for ty in 0..h / TILE {
        for tx in 0..w / TILE {
            let start = ty * TILE * line + tx * TILE;
            let row = |y: usize| &px[start + y * line..][..TILE];
            let busy: u32 = (0..TILE - 2).step_by(4).map(|y| row(y).windows(3).map(|p| p[0].abs_diff(p[2]) as u32).sum::<u32>() + row(y).iter().zip(row(y + 2)).map(|(a, b)| a.abs_diff(*b) as u32).sum::<u32>()).sum();
            tiles.push((busy, start));
        }
    }
    tiles.sort_by(|a, b| b.cmp(a));
    let tiles: Vec<Vec<f32>> = tiles.iter().take(TILES).map(|(_, start)| (0..TILE * TILE).map(|i| px[start + i / TILE * line + i % TILE] as f32).collect()).collect();
    // The mean square of what is lost, in the middle one of all parts.
    let lost = |part: f32| {
        let small = (TILE as f32 * part) as usize;
        let (down, up) = (steps(TILE, small), steps(small, TILE));
        let mut all: Vec<f32> = tiles.iter().map(|t| t.chunks_exact(TILE).step_by(2).map(|row| lost_in(row, &down, &up)).sum::<f32>() / (TILE / 2) as f32).collect();
        all.sort_by(f32::total_cmp);
        all[all.len() / 2]
    };
    // There is detail up to the finest lines.
    let finest = lost(0.9);
    if finest >= 0.64 {
        return 1.0;
    }
    // What is left there is only noise. It is spread evenly over all sizes, so it is taken off.
    let mut before = 0.0;
    for step in (6..=17).rev() {
        let part = step as f32 * 0.05;
        let real = lost(part) - finest * (1.0 - part) / 0.1;
        if real > 1.0 {
            // Between this step and the one before.
            return part + 0.05 * ((real - 1.0) / (real - before).max(0.01)).clamp(0.0, 1.0);
        }
        before = real;
    }
    if before > 0.1 { 0.3 } else { 0.0 }
}

/// For each new value of a line: from which old one on, and how much of each. A good filter (Lanczos).
fn steps(from: usize, to: usize) -> Vec<(usize, Vec<f32>)> {
    let step = from as f32 / to as f32;
    let wide = step.max(1.0);
    let weight = |x: f32| {
        let p = std::f32::consts::PI * x;
        if x.abs() < 1e-4 { 1.0 } else if x.abs() >= 3.0 { 0.0 } else { 3.0 * p.sin() * (p / 3.0).sin() / (p * p) }
    };
    (0..to)
        .map(|i| {
            let middle = (i as f32 + 0.5) * step - 0.5;
            let first = (middle - 3.0 * wide).ceil().max(0.0) as usize;
            let last = ((middle + 3.0 * wide).floor() as usize).min(from - 1);
            let w: Vec<f32> = (first..=last).map(|j| weight((j as f32 - middle) / wide)).collect();
            let all: f32 = w.iter().sum();
            (first, w.iter().map(|v| v / all).collect())
        })
        .collect()
}

fn lost_in(row: &[f32], down: &[(usize, Vec<f32>)], up: &[(usize, Vec<f32>)]) -> f32 {
    let scale = |row: &[f32], steps: &[(usize, Vec<f32>)]| -> Vec<f32> { steps.iter().map(|(a, w)| w.iter().zip(&row[*a..]).map(|(x, y)| x * y).sum()).collect() };
    let back = scale(&scale(row, down), up);
    // The ends of a line have no neighbours.
    let inside = 16..row.len() - 16;
    let n = inside.len() as f32;
    row[inside.clone()].iter().zip(&back[inside]).map(|(a, b)| (a - b) * (a - b)).sum::<f32>() / n
}

pub fn ridgeline(to: &Path, width: u32, height: u32, hour: f32) -> Res<()> {
    apart(|| {
        let draw = || {
            let card = main_card()?;
            let size = (width.max(1), height.max(1));
            let target = card.texture(size, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_RENDER_TARGET)?;
            Scene::new(&card, size)?.draw(0.0, Some(hour), &target)?;
            card.read(&target)
        };
        draw().map_err(|e: windows::core::Error| plain(&e))?.save(to)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Things of all sizes with clear edges, like leaves and grass.
    fn detailed(w: usize, h: usize) -> Vec<f32> {
        let (mut seed, mut left, mut light) = (7u32, 0, 0.0);
        let mut chance = |below: u32| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 16) % below
        };
        (0..w * h)
            .map(|_| {
                if left == 0 {
                    (left, light) = (2 + chance(30), 60.0 + chance(120) as f32);
                }
                left -= 1;
                light
            })
            .collect()
    }

    fn scaled(px: &[f32], w: usize, to: usize) -> Vec<f32> {
        let s = steps(w, to);
        px.chunks_exact(w).flat_map(|row| s.iter().map(|(a, k)| k.iter().zip(&row[*a..]).map(|(x, y)| x * y).sum::<f32>()).collect::<Vec<_>>()).collect()
    }

    #[test]
    fn a_blown_up_picture_is_found_out() {
        let (w, h) = (1024, 512);
        let bytes = |p: &[f32]| p.iter().map(|v| v.round().clamp(0.0, 255.0) as u8).collect::<Vec<_>>();
        let real = detailed(w, h);
        assert_eq!(sharp(&bytes(&real), w, h, w), 1.0);
        for true_width in [400usize, 512, 700] {
            let soft = scaled(&scaled(&real, w, true_width), true_width, w);
            let found = sharp(&bytes(&soft), w, h, w) * w as f32;
            assert!((found / true_width as f32 - 1.0).abs() < 0.12, "{true_width} was taken for {found}");
        }
        assert_eq!(sharp(&vec![90; w * h], w, h, w), 0.0, "there is nothing in it to tell by");
    }

    #[test]
    fn a_picture_saved_anew_is_known_again_and_another_one_is_not() {
        com();
        let dir = std::env::temp_dir().join(format!("drift-alike-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (w, h) = (1024, 512);
        let save = |name: &str, light: &dyn Fn(usize, usize) -> u8| {
            let px = (0..w * h).flat_map(|i| [light(i % w, i / w); 4]).collect();
            let file = dir.join(name);
            Picture { w: w as u32, h: h as u32, px }.save(&file).unwrap();
            file
        };
        // Blocks with hard edges, like windows of a house at night.
        let house = |x: usize, y: usize| if (x / 37 + y / 23) % 2 == 0 { 250 } else { 5 };
        let first = save("first.jpg", &house);
        let again = dir.join("again.jpg");
        super::still(&first, &again, w as u32).unwrap();
        assert!(alike(&first, &again));
        // One small lamp more, and everything a little lighter.
        let lamp = save("lamp.jpg", &|x, y| if x < 40 && y < 40 { 128 } else { house(x, y) });
        let light = save("light.jpg", &|x, y| house(x, y).saturating_add(4));
        assert!(!alike(&first, &lamp));
        assert!(!alike(&first, &light));
        std::fs::remove_dir_all(dir).unwrap();
        // What one in a thousand means.
        let (mut a, b) = (vec![9u8; 2000], vec![0u8; 2000]);
        a[2..].fill(0);
        assert!(near(&a, &b));
        a[2] = 9;
        assert!(!near(&a, &b));
    }

    #[test]
    fn a_black_picture_is_not_a_good_one() {
        let flat = |v: u8| Picture { w: 64, h: 64, px: vec![v; 64 * 64 * 4] };
        assert_eq!(mood(&flat(0)).0, 0.0);
        assert!(mood(&flat(200)).1 < 0.1);
    }
}
