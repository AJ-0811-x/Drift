//! The moving bars of the music. The compositor of Windows moves them, so this program sleeps meanwhile.
use crate::{
    face::{Bars, BARS},
    stage::{bar, LOOP},
};
use std::cell::OnceCell;
use windows::{
    core::{h, Interface, Result},
    System::DispatcherQueueController,
    Win32::{
        Foundation::HWND,
        System::WinRT::{Composition::ICompositorDesktopInterop, CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT},
    },
    UI::{
        Color,
        Composition::{AnimationIterationBehavior, Compositor, ContainerVisual, Desktop::DesktopWindowTarget},
    },
};
use windows_numerics::{Vector2, Vector3};

thread_local! {
    /// Made when music plays for the first time. Windows allows no second queue on a thread.
    static COMPOSITOR: OnceCell<Result<(DispatcherQueueController, Compositor)>> = const { OnceCell::new() };
}

fn compositor() -> Result<Compositor> {
    COMPOSITOR.with(|c| {
        c.get_or_init(|| {
            let options = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_NONE };
            Ok((unsafe { CreateDispatcherQueueController(options)? }, Compositor::new()?))
        })
        .as_ref()
        .map(|(_, c)| c.clone())
        .map_err(Clone::clone)
    })
}

/// Lies over the window, and is gone when it is dropped.
pub struct Overlay {
    target: DesktopWindowTarget,
    root: ContainerVisual,
}

impl Overlay {
    pub fn new(window: HWND) -> Result<Overlay> {
        let c = compositor()?;
        let target = unsafe { c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(window, true)? };
        let root = c.CreateContainerVisual()?;
        target.SetRoot(&root)?;
        Ok(Overlay { target, root })
    }

    /// Moves the bars at this place. `beat` is where they are now, so nobody sees that somebody else draws them.
    pub fn play(&self, bars: &Bars, beat: f64) -> Result<()> {
        let (c, [x, y, w, h]) = (compositor()?, bars.area.map(|v| v as f32));
        let (one, all, [_, r, g, b]) = (w / (2 * BARS - 1) as f32, self.root.Children()?, bars.colour.to_be_bytes());
        all.RemoveAll()?;
        let paint = c.CreateColorBrushWithColor(Color { A: 255, R: r, G: g, B: b })?;
        for i in 0..BARS {
            let (visual, clip) = (c.CreateSpriteVisual()?, c.CreateRectangleClip()?);
            visual.SetBrush(&paint)?;
            visual.SetSize(Vector2 { X: one, Y: h })?;
            visual.SetOffset(Vector3 { X: x + 2.0 * i as f32 * one, Y: y, Z: 0.0 })?;
            let round = Vector2 { X: one / 2.0, Y: one / 2.0 };
            clip.SetRight(one)?;
            clip.SetTopLeftRadius(round)?;
            clip.SetTopRightRadius(round)?;
            clip.SetBottomLeftRadius(round)?;
            clip.SetBottomRightRadius(round)?;
            for (side, sign) in [(h!("Top"), -0.5), (h!("Bottom"), 0.5)] {
                let move_ = c.CreateScalarKeyFrameAnimation()?;
                const STEPS: usize = 45; // 15 a second, with straight lines between them
                for step in 0..=STEPS {
                    let part = step as f64 / STEPS as f64;
                    let high = (h * bar(i, beat + part * LOOP)).max(one);
                    move_.InsertKeyFrameWithEasingFunction(part as f32, h / 2.0 + sign * high, &c.CreateLinearEasingFunction()?)?;
                }
                move_.SetDuration(windows::Foundation::TimeSpan { Duration: (LOOP * 1e7) as i64 })?;
                move_.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
                clip.StartAnimation(side, &move_)?;
            }
            visual.SetClip(&clip)?;
            all.InsertAtTop(&visual)?;
        }
        Ok(())
    }

    pub fn stop(&self) {
        let _ = self.root.Children().and_then(|c| c.RemoveAll());
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        let _ = self.target.Close();
    }
}
