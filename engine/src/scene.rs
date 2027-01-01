//! Ridgeline, the wallpaper that comes with Drift: mountains in mist. Its light follows the clock.
//! What changes slowly from pixel to pixel is worked out in small textures first, which
//! makes it many times cheaper: the heights of the ridges once for each column, mist and clouds at an eighth of the size.
use super::{gpu::Card, paint::Paint};
use std::sync::Arc;
use windows::{
    core::Result as Win,
    Win32::{
        Graphics::{Direct3D11::*, Dxgi::Common::*},
        System::SystemInformation::GetLocalTime,
    },
};

/// The scene begins here, because at 0 the clouds of all layers look alike.
const BEGIN: f64 = 40.0;
/// Mist and clouds are this much smaller.
const COARSE: u32 = 8;

const COMMON: &str = r"
cbuffer All : register(b0) { float2 r; float t, h; float edge; float3 none; }
float hash(float n) { return frac(sin(n) * 43758.5453); }
float hash2(float2 p) { p = frac(p * float2(123.34, 456.21)); p += dot(p, p + 45.32); return frac(p.x * p.y); }
float n1(float x) { float i = floor(x), f = frac(x); f = f * f * (3. - 2. * f); return lerp(hash(i), hash(i + 1.), f); }
float n2(float2 p) {
    float2 i = floor(p), f = frac(p); f = f * f * (3. - 2. * f);
    return lerp(lerp(hash2(i), hash2(i + float2(1, 0)), f.x), lerp(hash2(i + float2(0, 1)), hash2(i + float2(1, 1)), f.x), f.y);
}
float fbm(float2 p) { float s = 0., a = .5; for (int i = 0; i < 4; i++) { s += a * n2(p); p = p * 2.03 + 17.; a *= .5; } return s; }
float ridge(float x) { float s = 0., a = .5; for (int i = 0; i < 6; i++) { s += a * n1(x); x = x * 2.1 + 9.7; a *= .45; } return s; }
";

/// Two rows: how high the ridges 0 to 3 and 4 to 5 are in this column.
const HEIGHTS: &str = r"
float4 main(float4 at : SV_Position) : SV_Target {
    float across = at.x / r.x * (r.x / r.y);
    float4 all = 0;
    for (int n = 0; n < 4; n++) {
        float i = floor(at.y) * 4 + n, k = i / 5.;
        all[n] = lerp(.50, .06, k) + (ridge(across * lerp(1.5, .9, k) + i * 31.7 + t * lerp(.0012, .006, k)) - .45) * lerp(.20, .30, k);
    }
    return all;
}";

/// The mist of the six ridges, and the clouds.
const SOFT: &str = r"
struct Out { float4 a : SV_Target0; float4 b : SV_Target1; };
Out main(float4 at : SV_Position) {
    float2 uv = float2(at.x * 8 / r.x, 1 - at.y * 8 / r.y); float x = uv.x * (r.x / r.y);
    float m[8];
    for (int i = 0; i < 6; i++) { float k = i / 5.; m[i] = fbm(float2(x * 1.8 + t * .02 * (1. + k) + i * 5., uv.y * 5. - t * .006)); }
    m[6] = fbm(float2(x * 1.6 - t * .012, uv.y * 7. + t * .004)); m[7] = 0;
    Out o; o.a = float4(m[0], m[1], m[2], m[3]); o.b = float4(m[4], m[5], m[6], m[7]);
    return o;
}";

const WHOLE: &str = r"
Texture2D<float4> heights : register(t0);
Texture2D<float4> soft0 : register(t1);
Texture2D<float4> soft1 : register(t2);
SamplerState smooth : register(s0);
float3 day(float3 night, float3 dawn, float3 noon, float3 dusk) {
    float3 c = lerp(night, dawn, smoothstep(4.5, 6.5, h)); c = lerp(c, noon, smoothstep(6.5, 9., h));
    c = lerp(c, dusk, smoothstep(16., 18.5, h)); return lerp(c, night, smoothstep(18.5, 20.5, h));
}
float4 main(float4 at : SV_Position) : SV_Target {
    float2 pixel = float2(at.x, r.y - at.y);
    float2 uv = pixel / r; float asp = r.x / r.y; float2 p = float2(uv.x * asp, uv.y);
    float2 size; soft0.GetDimensions(size.x, size.y);
    float2 place = at.xy / 8 / size;
    float4 ma = soft0.SampleLevel(smooth, place, 0), mb = soft1.SampleLevel(smooth, place, 0);
    float mist[6] = { ma.x, ma.y, ma.z, ma.w, mb.x, mb.y };
    float4 ha = heights.Load(int3(at.x, 0, 0)), hb = heights.Load(int3(at.x, 1, 0));
    float high[6] = { ha.x, ha.y, ha.z, ha.w, hb.x, hb.y };
    float3 top = day(float3(.02, .04, .10), float3(.20, .28, .46), float3(.22, .45, .72), float3(.13, .13, .33));
    float3 low = day(float3(.11, .19, .30), float3(.96, .67, .52), float3(.78, .88, .93), float3(.94, .49, .35));
    float3 close = day(float3(.008, .016, .035), float3(.05, .07, .12), float3(.05, .13, .15), float3(.04, .04, .09));
    float night = 1. - smoothstep(4.5, 6., h) + smoothstep(19., 20.5, h);
    float3 c = lerp(low, top, pow(smoothstep(.38, 1., uv.y), .75));
    [branch] if (night > 0 && uv.y > .45) {   // stars
        float2 g = p * 90., cell = floor(g); float s = hash2(cell);
        float2 o = frac(g) - .5 - (float2(hash2(cell + 7.), hash2(cell + 13.)) - .5) * .6;
        c += night * step(.93, s) * smoothstep(.12, .0, length(o)) * (.55 + .45 * sin(t * .8 + s * 400.)) * smoothstep(.45, .9, uv.y) * float3(.8, .88, 1.);
    }
    // sun by day, moon by night
    float up = night > .5 ? .80 : lerp(.50, .86, sin(clamp((h - 5.) / 14., 0., 1.) * 3.1416));
    float d = distance(p, float2(asp * .68, up));
    float3 glow = lerp(float3(1., .86, .66), float3(.72, .82, 1.), step(.5, night));
    c += glow * (exp(-d * 7.) * .35 + smoothstep(.034, .031, d) * .75);
    // thin high cloud
    float cl = smoothstep(.45, .85, mb.z);
    c = lerp(c, lerp(low, 1., .25), cl * .28 * smoothstep(.4, .7, uv.y) * (1. - night * .7));
    // six ridges, far to near, with mist between them
    [unroll] for (int i = 0; i < 6; i++) {
        float k = i / 5., y = high[i];
        float3 m = lerp(lerp(low, top, .35), close, pow(k, .65) * .94 + .06);
        m = lerp(m, low, smoothstep(0., .26, y - uv.y) * mist[i] * lerp(.95, .25, k));
        c = lerp(c, m, smoothstep(-edge, edge, (y - uv.y) * r.y));
    }
    c += (hash2(pixel + frac(t)) - .5) / 255.;
    return float4(c, 1.);
}";

/// A texture that is drawn and then read.
struct Part {
    from: Option<ID3D11ShaderResourceView>,
    to: Option<ID3D11RenderTargetView>,
}

impl Part {
    fn new(card: &Card, size: (u32, u32), format: DXGI_FORMAT) -> Win<Part> {
        let texture = card.texture(size, format, D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE)?;
        let mut part = Part { from: None, to: None };
        unsafe {
            card.device.CreateShaderResourceView(&texture, None, Some(&mut part.from))?;
            card.device.CreateRenderTargetView(&texture, None, Some(&mut part.to))?;
        }
        Ok(part)
    }
}

pub struct Scene {
    card: Arc<Card>,
    size: (u32, u32),
    /// The size of mist and clouds.
    small: (u32, u32),
    heights: (Paint, Part),
    soft: (Paint, [Part; 2]),
    whole: Paint,
}

/// Hours since midnight, as a person reads them from the clock.
fn hour() -> f32 {
    let now = unsafe { GetLocalTime() };
    now.wHour as f32 + now.wMinute as f32 / 60.0
}

impl Scene {
    pub fn new(card: &Arc<Card>, size: (u32, u32)) -> Win<Scene> {
        let paint = |code: &str| Paint::new(card, &format!("{COMMON}{code}"), 2);
        // One more than fits, so that the last pixels also lie between two of them.
        let small = (size.0 / COARSE + 2, size.1 / COARSE + 2);
        let part = || Part::new(card, small, DXGI_FORMAT_R16G16B16A16_FLOAT);
        Ok(Scene {
            size,
            small,
            heights: (paint(HEIGHTS)?, Part::new(card, (size.0, 2), DXGI_FORMAT_R32G32B32A32_FLOAT)?),
            soft: (paint(SOFT)?, [part()?, part()?]),
            whole: paint(WHOLE)?,
            card: card.clone(),
        })
    }

    /// `t`: seconds since its beginning. `at`: another hour than now, 0 to 24.
    pub fn draw(&self, t: f64, at: Option<f32>, to: &ID3D11Texture2D) -> Win<()> {
        let (w, h) = self.size;
        // Soft edges as wide as on a screen with 1440 lines, or finer when there are fewer.
        let edge = (w.max(h) as f32 / 2560.0).max(w.min(h) as f32 / 1440.0).min(1.0);
        let numbers = [[w as f32, h as f32, (BEGIN + t) as f32, at.unwrap_or_else(hour)], [edge, 0.0, 0.0, 0.0]];
        let mut target = None;
        let _lock = self.card.lock();
        unsafe { self.card.device.CreateRenderTargetView(to, None, Some(&mut target))? };
        self.heights.0.draw(&numbers, &[], &[self.heights.1.to.clone()], (w, 2));
        let [a, b] = &self.soft.1;
        self.soft.0.draw(&numbers, &[], &[a.to.clone(), b.to.clone()], self.small);
        self.whole.draw(&numbers, &[self.heights.1.from.clone(), a.from.clone(), b.from.clone()], &[target], self.size);
        Ok(())
    }
}
