//! Draws on the graphics card with small programs of our own (HLSL).
use super::{gpu::Card, video::Frame};
use std::{
    mem::size_of_val,
    sync::{Arc, Mutex},
};
use windows::{
    core::{s, Error, Result as Win, PCSTR},
    Win32::{
        Foundation::E_FAIL,
        Graphics::{
            Direct3D::{Fxc::*, *},
            Direct3D11::*,
            Dxgi::Common::*,
        },
    },
};

/// One triangle that is larger than the screen. Clockwise, or the graphics card takes it for the back of something.
const WHOLE: &str = "float4 main(uint n : SV_VertexID) : SV_Position { return float4(n == 2 ? 3 : -1, n == 1 ? 3 : -1, 0, 1); }";

/// One drawing program with its numbers.
pub struct Paint {
    card: Arc<Card>,
    vertex: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    numbers: ID3D11Buffer,
    smooth: ID3D11SamplerState,
}

/// Compiling takes a moment, so what was compiled once is kept. It is a few kilobytes.
fn compile(code: &str, target: PCSTR) -> Win<Arc<Vec<u8>>> {
    static KNOWN: Mutex<Vec<(String, Arc<Vec<u8>>)>> = Mutex::new(vec![]);
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, done)) = known.iter().find(|k| k.0 == code) {
        return Ok(done.clone());
    }
    let (mut done, mut problem) = (None, None);
    unsafe {
        D3DCompile(code.as_ptr() as _, code.len(), None, None, None, s!("main"), target, D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut done, Some(&mut problem)).map_err(|e| {
            let text = problem.as_ref().map(|p: &ID3DBlob| String::from_utf8_lossy(bytes(p)).into_owned());
            Error::new(e.code(), text.unwrap_or_default())
        })?;
    }
    let done = Arc::new(bytes(&done.ok_or_else(|| Error::from_hresult(E_FAIL))?).to_vec());
    known.push((code.into(), done.clone()));
    Ok(done)
}

fn bytes(b: &ID3DBlob) -> &[u8] {
    unsafe { std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()) }
}

impl Paint {
    /// `room`: how many numbers the program gets, in groups of four.
    pub fn new(card: &Arc<Card>, code: &str, room: usize) -> Win<Paint> {
        let (v, p) = (compile(WHOLE, s!("vs_4_0"))?, compile(code, s!("ps_5_0"))?);
        let (mut vertex, mut pixel, mut numbers, mut smooth) = (None, None, None, None);
        unsafe {
            card.device.CreateVertexShader(&v, None, Some(&mut vertex))?;
            card.device.CreatePixelShader(&p, None, Some(&mut pixel))?;
            let desc = D3D11_BUFFER_DESC { ByteWidth: room as u32 * 16, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() };
            card.device.CreateBuffer(&desc, None, Some(&mut numbers))?;
            let clamp = D3D11_TEXTURE_ADDRESS_CLAMP;
            card.device.CreateSamplerState(&D3D11_SAMPLER_DESC { Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR, AddressU: clamp, AddressV: clamp, AddressW: clamp, MaxLOD: f32::MAX, ..Default::default() }, Some(&mut smooth))?;
        }
        Ok(Paint { card: card.clone(), vertex: vertex.unwrap(), pixel: pixel.unwrap(), numbers: numbers.unwrap(), smooth: smooth.unwrap() })
    }

    /// Fills the targets, which all have this size.
    pub fn draw(&self, numbers: &[[f32; 4]], from: &[Option<ID3D11ShaderResourceView>], to: &[Option<ID3D11RenderTargetView>], (w, h): (u32, u32)) {
        let c = &self.card.context;
        unsafe {
            c.UpdateSubresource(&self.numbers, 0, None, numbers.as_ptr() as _, size_of_val(numbers) as u32, 0);
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(&self.vertex, None);
            c.PSSetShader(&self.pixel, None);
            c.PSSetConstantBuffers(0, Some(&[Some(self.numbers.clone())]));
            c.PSSetSamplers(0, Some(&[Some(self.smooth.clone())]));
            c.PSSetShaderResources(0, Some(from));
            c.OMSetRenderTargets(Some(to), None);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: w as f32, Height: h as f32, MaxDepth: 1.0, ..Default::default() }]));
            c.Draw(3, 0);
            // Neither the decoder nor the screen can use a picture while it is bound here.
            c.PSSetShaderResources(0, Some(&vec![None; from.len()]));
            c.OMSetRenderTargets(None, None);
        }
    }
}

/// Brightness and colours of a video come apart, the colours at half the size. A cubic filter keeps fine lines sharp without false
/// patterns; the wider the reduction, the more pixels it looks at.
const FIT: &str = r"
Texture2DArray<float> light : register(t0);
Texture2DArray<float2> tint : register(t1);
SamplerState soft : register(s0);
cbuffer All : register(b0) {
    float4 cut;     // the part that is shown, in pixels of the video: left, top, width, height
    float2 screen;
    float2 turned;  // sine and cosine of the turn
    float2 step;    // how many pixels of the video one pixel of the screen covers, at least 1
    float2 size;    // of the video
    float4 r, g, b;
    float4 seen;    // left, top, right, bottom of the picture. What the file has beside it can be green.
    float4 kind;    // how the light is stored. 0: as on the screen, 1: with more colours, 2 (PQ) and 3 (HLG): also with more light
}
float weight(float d) {
    d = abs(d);
    return d < 1 ? (1.5 * d - 2.5) * d * d + 1 : d < 2 ? ((-.5 * d + 2.5) * d - 4) * d + 2 : 0;
}
float bright(float2 p) {
    float2 a = floor(p - 2 * step + .5);           // the first pixel that counts
    int2 n = ceil(2 * step);                       // pairs of pixels in each direction
    float sum = 0, all = 0;
    [loop] for (int j = 0; j < n.y; j++) {
        float2 y = a.y + 2 * j + float2(.5, 1.5);
        float2 wy = float2(weight((y.x - p.y) / step.y), weight((y.y - p.y) / step.y)) * (y > seen.y) * (y < seen.w);
        [loop] for (int i = 0; i < n.x; i++) {
            float2 x = a.x + 2 * i + float2(.5, 1.5);
            float2 wx = float2(weight((x.x - p.x) / step.x), weight((x.y - p.x) / step.x)) * (x > seen.x) * (x < seen.z);
            float4 four = light.Gather(soft, float3(float2(x.x + .5, y.x + .5) / size, 0));  // left below, right below, right above, left above
            float4 w = float4(wx.x * wy.y, wx.y * wy.y, wx.y * wy.x, wx.x * wy.x);
            sum += dot(four, w);
            all += dot(w, 1);
        }
    }
    return sum / all;
}
// Without this such a film looks pale. White is 203 nits in it. What is brighter than that is pressed together, or all lamps would be white.
float3 usual(float3 c) {
    c = saturate(c);
    if (kind.x == 2) {
        float3 e = pow(c, 1 / 78.84375);
        c = pow(max(e - .8359375, 0) / (18.8515625 - 18.6875 * e), 1 / .1593017578125) * 10000 / 203;
    } else if (kind.x == 3) {
        c = (c < .5 ? 4 * c * c : exp((c - .55991073) / .17883277) + .28466892) / 12;
        c *= pow(dot(c, float3(.2627, .678, .0593)), .2) * 1000 / 203;
    } else {
        c = c < .04045 ? c / 12.92 : pow((c + .055) / 1.055, 2.4);
    }
    c = max(mul(float3x3(1.6605, -.5876, -.0728, -.1246, 1.1329, -.0083, -.0182, -.1006, 1.1187), c), 0);
    float most = max(c.r, max(c.g, c.b));
    if (kind.x > 1 && most > .8) c *= (.8 + .2 * (most - .8) / (most - .6)) / most;
    c = min(c, 1);
    return c < .0031308 ? c * 12.92 : 1.055 * pow(c, 1 / 2.4) - .055;
}
float4 main(float4 at : SV_Position) : SV_Target {
    float2 c = at.xy / screen - .5;
    c = float2(c.x * turned.y + c.y * turned.x, c.y * turned.y - c.x * turned.x) + .5;
    float2 p = cut.xy + c * cut.zw;
    // The colours sit on the left one of two pixels.
    float2 q = clamp(p + float2(.5, 0), seen.xy + 1, seen.zw - 1);
    float4 v = float4(bright(p), tint.SampleLevel(soft, float3(q / size, 0), 0), 1);
    float3 rgb = float3(dot(r, v), dot(g, v), dot(b, v));
    return float4(kind.x > 0 ? usual(rgb) : rgb, 1);
}";

pub struct Shaded {
    paint: Paint,
    numbers: Vec<[f32; 4]>,
    to: (u32, u32),
}

/// From what is stored to red, green and blue, for one colour space.
fn matrix(colours: DXGI_COLOR_SPACE_TYPE, ten_bits: bool) -> [[f32; 4]; 3] {
    use windows::Win32::Graphics::Dxgi::Common::*;
    let (kr, kb) = match colours {
        DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P601 | DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P601 => (0.299, 0.114),
        DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709 | DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P709 => (0.2126, 0.0722),
        _ => (0.2627, 0.0593),
    };
    let full = [DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P601, DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P709, DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P2020].contains(&colours);
    // One step of 8 bits, as the graphics card reads it. Ten bits sit at the top of 16.
    let one = if ten_bits { 256.0 / 65535.0 } else { 1.0 / 255.0f64 };
    let (black, y, c) = if full { (0.0, 1.0 / (255.0 * one), 1.0 / (255.0 * one)) } else { (16.0 * one, 1.0 / (219.0 * one), 1.0 / (224.0 * one)) };
    let kg = 1.0 - kr - kb;
    let row = |cb: f64, cr: f64| [y, cb * c, cr * c, -black * y - (cb + cr) * c * 128.0 * one].map(|v| v as f32);
    [row(0.0, 2.0 * (1.0 - kr)), row(-2.0 * kb * (1.0 - kb) / kg, -2.0 * kr * (1.0 - kr) / kg), row(2.0 * (1.0 - kb), 0.0)]
}

impl Shaded {
    pub fn new(card: &Arc<Card>, from: &Frame, to: (u32, u32)) -> Win<Shaded> {
        let look = &from.look;
        let mut d = D3D11_TEXTURE2D_DESC::default();
        unsafe {
            from.texture.GetDesc(&mut d);
        }
        let [x, y, w, h] = look.cut(to);
        let lying = look.turn % 180 != 0;
        let (across, down) = if lying { (to.1, to.0) } else { to };
        let (sin, cos) = [(0.0, 1.0), (1.0, 0.0), (0.0, -1.0), (-1.0, 0.0)][(look.turn / 90 % 4) as usize];
        let [r, g, b] = matrix(look.colours, d.Format == DXGI_FORMAT_P010);
        let [left, top, wide, high] = look.seen.map(|v| v as f32);
        let kind = match look.colours {
            DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P2020 | DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P2020 => 1.0,
            DXGI_COLOR_SPACE_YCBCR_STUDIO_G2084_LEFT_P2020 => 2.0,
            DXGI_COLOR_SPACE_YCBCR_STUDIO_GHLG_TOPLEFT_P2020 => 3.0,
            _ => 0.0,
        };
        let numbers = vec![[x, y, w, h], [to.0 as f32, to.1 as f32, sin, cos], [(w / across as f32).max(1.0), (h / down as f32).max(1.0), d.Width as f32, d.Height as f32], r, g, b, [left, top, left + wide, top + high], [kind, 0.0, 0.0, 0.0]];
        Ok(Shaded { paint: Paint::new(card, FIT, 8)?, numbers, to })
    }

    pub fn draw(&self, card: &Card, from: &Frame, to: &ID3D11Texture2D) -> Win<()> {
        unsafe {
            let mut d = D3D11_TEXTURE2D_DESC::default();
            from.texture.GetDesc(&mut d);
            let view = |format| {
                let array = D3D11_TEX2D_ARRAY_SRV { MostDetailedMip: 0, MipLevels: 1, FirstArraySlice: from.slice, ArraySize: 1 };
                let desc = D3D11_SHADER_RESOURCE_VIEW_DESC { Format: format, ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2DARRAY, Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 { Texture2DArray: array } };
                let mut v = None;
                card.device.CreateShaderResourceView(&from.texture, Some(&desc), Some(&mut v)).map(|_| v)
            };
            let planes = if d.Format == DXGI_FORMAT_P010 { (DXGI_FORMAT_R16_UNORM, DXGI_FORMAT_R16G16_UNORM) } else { (DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8_UNORM) };
            let mut target = None;
            card.device.CreateRenderTargetView(to, None, Some(&mut target))?;
            self.paint.draw(&self.numbers, &[view(planes.0)?, view(planes.1)?], &[target], self.to);
            Ok(())
        }
    }
}
