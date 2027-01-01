//! A page as a PNG, without a window and without a screen.
use crate::{
    node::*,
    paint::{Gpu, Paint, Skin},
    pics::{imaging, Pics},
    text::Fonts,
    ui::{unfold, Ui},
};
use std::{path::Path, rc::Rc};
use windows::{
    core::{Result, HSTRING},
    Win32::{
        Foundation::GENERIC_WRITE,
        Graphics::{Direct2D::*, Imaging::*},
        System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED},
    },
};

/// Draws the page as it is at rest, as large as `width` and `height` at 100 % times `scale`. `pointer`: the mouse is over the node with this key.
pub fn shoot<P: Page>(page: &P, file: &Path, width: f32, height: f32, scale: f32, colours: Colours, pointer: Option<&str>) -> std::result::Result<(), String> {
    let (items, sheets, ..) = unfold(page.view(width, height));
    let fail = |e: windows::core::Error| format!("no picture of the page: {}", e.message());
    let mut ui = Ui::new(Rc::new(Fonts::new().map_err(fail)?), scale);
    ui.now = 700.0; // so that a bar without an end can be seen
    ui.show(items, sheets, ((width * scale).round(), (height * scale).round()));
    if let Some(key) = pointer {
        let i = ui.find(key).ok_or(format!("nothing here has the key {key}"))?;
        ui.moved(Some(ui.shown(i).middle()));
        ui.now += 1000.0; // as it is when everything has arrived
    }
    save(&ui, file, colours).map_err(fail)
}

/// What this looks like now.
fn save(ui: &Ui, file: &Path, colours: Colours) -> Result<()> {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let mut gpu = Gpu::new()?;
    let (w, h) = (ui.size.0 as u32, ui.size.1 as u32);
    let target = gpu.bitmap(w, h, None, D2D1_BITMAP_OPTIONS_TARGET)?;
    let copy = gpu.bitmap(w, h, None, D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW)?;
    let mut pics = Pics::default();
    pics.at_once = true;
    unsafe {
        gpu.dc.SetTarget(&target);
        gpu.dc.BeginDraw();
        Paint { gpu: &mut gpu, pics: &mut pics, ui, skin: Skin::of(colours) }.all();
        gpu.dc.EndDraw(None, None)?;
        copy.CopyFromBitmap(None, &target, None)?;
        let map = copy.Map(D2D1_MAP_OPTIONS_READ)?;
        let px = std::slice::from_raw_parts(map.bits, map.pitch as usize * h as usize);

        let all = imaging()?;
        let stream = all.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(file), GENERIC_WRITE.0)?;
        let png = all.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        png.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        png.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.unwrap();
        frame.Initialize(None)?;
        frame.SetSize(w, h)?;
        frame.SetPixelFormat(&mut GUID_WICPixelFormat32bppBGRA.clone())?;
        frame.WritePixels(h, map.pitch, px)?;
        frame.Commit()?;
        png.Commit()?;
        copy.Unmap()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Next;
    use windows::Win32::UI::Input::KeyboardAndMouse::*;

    /// Things that `shoot` never shows, because they need the keyboard or time. Look at the pictures in design\\out\\kit.
    #[test]
    fn pictures_of_what_is_between_two_views() {
        let out = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../design/out/kit"));
        std::fs::create_dir_all(out).unwrap();
        let still = format!("{}/state-sky.png", out.display());
        let page = |chosen: usize, on: bool, words: &str| {
            let mut secret = field("12345-abcdef", "Key", |_| 0).key("secret").width(200.0);
            if let Kind::Field { secret: s, .. } = &mut secret.kind {
                *s = true;
            }
            let rows = ["My screens", "Live", "Still"].into_iter().enumerate().map(move |(n, t)| {
                row([icon('\u{e7f4}'), text(t).wide()]).gap(12.0).pads(10.0, 0.0).height(32.0).radius(8.0).key(t).press(0).hover(Fill::Veil).fill(if n == chosen { Fill::Veil } else { Fill::None }).on(n == chosen)
            });
            let tools = row([switch(on, "Pause", |_| 0).key("switch"), slider(0.3, "Loud", |_| 0).key("slider").width(120.0), button("Set as wallpaper", How::Main, 0).key("main"), icon_button('\u{e712}', "More things to do with this wallpaper", How::Normal, 0).key("more")]);
            let cards = (0..12).map(|n| pile([picture(still.clone())]).key(format!("card{n}")).ratio(1.6).radius(12.0).press(0));
            let right = column([row([field(words, "Search", |_| 0).key("field").width(200.0), secret]).gap(12.0), tools.gap(12.0), scroll(grid(180.0, cards).gap(16.0).pad(4.0), None).key("list")]);
            row([column(rows).gap(2.0).pad(8.0).width(180.0).high().fill(Fill::Side), right.gap(16.0).pads(24.0, 48.0).wide().high()]).across(Align::Spread).fill(Fill::Page)
        };
        let open = || {
            let panel = row([text("Lake at dawn").wide(), button("Set as wallpaper", How::Main, 0)]).pad(16.0).width(420.0).radius(14.0).fill(Fill::Dark);
            Layer { key: "open".into(), node: pile([picture(still.clone()), column([panel]).along(Align::Centre).across(Align::End).pad(24.0)]), place: Place::Fill, from: "card1".into(), close: Some(0), modal: false }
        };
        let show = |ui: &mut Ui, body: Node<i32>, layers: Vec<Layer<i32>>| {
            let (items, sheets, ..) = unfold(Scene { body, layers, keys: vec![] });
            ui.show(items, sheets, (800.0 * ui.scale, 560.0 * ui.scale));
        };
        let mut sky = Ui::new(Rc::new(Fonts::new().unwrap()), 1.0);
        show(&mut sky, pile([row([]).fill(Fill::Accent), row([]).fill(Fill::Shade), text("Sky").style(Style::Large).ink(Ink::White)]), vec![]);
        save(&sky, Path::new(&still), Colours::Light).unwrap();

        for (name, colours, scale) in [("dark", Colours::Dark, 1.0), ("light", Colours::Light, 1.25), ("contrast", Colours::Contrast, 1.0)] {
            let mut ui = Ui::new(Rc::new(Fonts::new().unwrap()), scale);
            let mut now = 0.0;
            let mut wait = |ui: &mut Ui, ms: f64| {
                for _ in 0..(ms / 10.0) as usize {
                    now += 10.0;
                    if ui.tick(now) == Next::Never {
                        now += 10.0;
                    }
                }
            };
            let snap = |ui: &Ui, what: &str| save(ui, &out.join(format!("state-{name}-{what}.png")), colours).unwrap();
            show(&mut ui, page(0, false, "Mountain lake"), vec![]);
            wait(&mut ui, 50.0);
            ui.set_focus(ui.find("field").map(|i| ui.items[i].id), true);
            ui.key(VK_HOME, false, false, false, false);
            ui.key(VK_RIGHT, true, true, false, false);
            let list = ui.shown(ui.find("list").unwrap()).middle();
            ui.wheel(list, 120.0, true);
            wait(&mut ui, 300.0);
            snap(&ui, "typing");
            ui.set_focus(ui.find("main").map(|i| ui.items[i].id), true);
            let more = ui.shown(ui.find("more").unwrap()).middle();
            ui.moved(Some(more));
            ui.corner = Some((2, false));
            wait(&mut ui, 1200.0);
            snap(&ui, "tip");
            ui.corner = None;
            ui.pressed(ui.shown(ui.find("field").unwrap()).middle(), 1, false);
            ui.released(None);
            show(&mut ui, page(1, true, "Mountain lake"), vec![]);
            wait(&mut ui, 40.0);
            snap(&ui, "change");
            show(&mut ui, page(1, true, "Mountain lake"), vec![open()]);
            wait(&mut ui, 30.0);
            snap(&ui, "grow");
            wait(&mut ui, 500.0);
            snap(&ui, "open");
        }
    }
}
