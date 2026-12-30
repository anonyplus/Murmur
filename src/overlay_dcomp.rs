//! Opt-in D3D11 indicator. The overlay thread owns the entire pipeline.
//! Desktop pixels never leave the adapter that drives the selected monitor.
use crate::{overlay::PillRenderParams, settings::OverlayStyle};
use std::{
    mem::{size_of, size_of_val},
    sync::OnceLock,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{E_FAIL, HANDLE, HWND, RECT},
        Graphics::{
            Direct3D::{Fxc::*, *},
            Direct3D11::*,
            DirectComposition::*,
            Dwm::{DWM_TIMING_INFO, DwmGetCompositionTimingInfo},
            Dxgi::{Common::*, *},
        },
    },
    core::{Error, Interface, PCSTR, Result, s},
};
use windows_sys::Win32::{Foundation::CloseHandle, UI::WindowsAndMessaging::*};

type RawWindow = windows_sys::Win32::Foundation::HWND;
type Uniforms = [[f32; 4]; 7];

fn contains(output: RECT, area: RECT) -> bool {
    output.left <= area.left
        && output.top <= area.top
        && output.right >= area.right
        && output.bottom >= area.bottom
}

fn intersects(a: RECT, b: RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

// Enumerating outputs is cheap compared with creating a device. Never create
// even a probe device on the discrete GPU when the iGPU owns this display.
fn owner(factory: &IDXGIFactory6, area: RECT) -> Result<(IDXGIAdapter, IDXGIOutput1, RECT)> {
    unsafe {
        for i in 0.. {
            let adapter: IDXGIAdapter1 =
                factory.EnumAdapterByGpuPreference(i, DXGI_GPU_PREFERENCE_MINIMUM_POWER)?;
            if adapter.GetDesc1()?.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            for j in 0.. {
                let Ok(output) = adapter.EnumOutputs(j) else {
                    break;
                };
                let desc = output.GetDesc()?;
                if desc.AttachedToDesktop.as_bool() && contains(desc.DesktopCoordinates, area) {
                    if desc.Rotation != DXGI_MODE_ROTATION_IDENTITY {
                        return Err(Error::new(E_FAIL, "Rotated output"));
                    }
                    return Ok((adapter.cast()?, output.cast()?, desc.DesktopCoordinates));
                }
            }
        }
    }
    Err(E_FAIL.into())
}

fn compile(entry: PCSTR, profile: PCSTR) -> Result<Vec<u8>> {
    let source = include_bytes!("overlay_dcomp.hlsl");
    let (mut blob, mut errors) = (None, None);
    unsafe {
        if let Err(err) = D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            PCSTR::null(),
            None,
            None,
            entry,
            profile,
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut blob,
            Some(&mut errors),
        ) {
            if let Some(log) = errors {
                let bytes =
                    std::slice::from_raw_parts(log.GetBufferPointer().cast(), log.GetBufferSize());
                return Err(Error::new(err.code(), String::from_utf8_lossy(bytes)));
            }
            return Err(err);
        }
        let blob = blob.ok_or(E_FAIL)?;
        Ok(
            std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize())
                .to_vec(),
        )
    }
}

struct Pipeline {
    _composition: IDCompositionDevice,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
    swap: IDXGISwapChain2,
    ready: HANDLE,
    wait_ms: u32,
    context: ID3D11DeviceContext,
    output: RECT,
    size: (usize, usize),
    duplication: IDXGIOutputDuplication,
    strip: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    target: ID3D11RenderTargetView,
    constants: ID3D11Buffer,
    previous: Option<(RECT, Uniforms)>,
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        unsafe {
            self.context.ClearState();
            self.context.Flush();
            CloseHandle(self.ready.0);
        }
    }
}

fn timeout_ms() -> u32 {
    let mut timing = DWM_TIMING_INFO {
        cbSize: size_of::<DWM_TIMING_INFO>() as u32,
        ..Default::default()
    };
    if unsafe { DwmGetCompositionTimingInfo(HWND::default(), &mut timing) }.is_ok() {
        let rate = timing.rateRefresh;
        if rate.uiNumerator > 0 {
            return (2000 * rate.uiDenominator as u64)
                .div_ceil(rate.uiNumerator as u64)
                .clamp(8, 100) as u32;
        }
    }
    40
}

impl Pipeline {
    fn new(hwnd: RawWindow, area: RECT) -> Result<Self> {
        static VS: OnceLock<Result<Vec<u8>>> = OnceLock::new();
        static PS: OnceLock<Result<Vec<u8>>> = OnceLock::new();
        let vs = VS
            .get_or_init(|| compile(s!("vs_main"), s!("vs_5_0")))
            .as_ref()
            .map_err(Clone::clone)?;
        let ps = PS
            .get_or_init(|| compile(s!("ps_main"), s!("ps_5_0")))
            .as_ref()
            .map_err(Clone::clone)?;
        let width = (area.right - area.left) as u32;
        let height = (area.bottom - area.top) as u32;
        unsafe {
            let factory: IDXGIFactory6 = CreateDXGIFactory1()?;
            let (adapter, monitor, output) = owner(&factory, area)?;
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let (device, context) = (device.ok_or(E_FAIL)?, context.ok_or(E_FAIL)?);
            let duplication = monitor
                .DuplicateOutput(&device)
                .map_err(|e| Error::new(e.code(), format!("DuplicateOutput: {e}")))?;
            let format = DXGI_FORMAT_B8G8R8A8_UNORM;
            let sample = DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            };
            let swap: IDXGISwapChain2 = factory
                .CreateSwapChainForComposition(
                    &device,
                    &DXGI_SWAP_CHAIN_DESC1 {
                        Width: width,
                        Height: height,
                        Format: format,
                        SampleDesc: sample,
                        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                        BufferCount: 2,
                        Scaling: DXGI_SCALING_STRETCH,
                        SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                        AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                        Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
                        ..Default::default()
                    },
                    None,
                )?
                .cast()?;
            swap.SetMaximumFrameLatency(1)?;
            let composition: IDCompositionDevice =
                DCompositionCreateDevice(&device.cast::<IDXGIDevice>()?)?;
            let root = composition.CreateTargetForHwnd(HWND(hwnd), true)?;
            let visual = composition.CreateVisual()?;
            visual.SetContent(&swap)?;
            root.SetRoot(&visual)?;
            composition.Commit()?;

            let back: ID3D11Texture2D = swap.GetBuffer(0)?;
            let mut target = None;
            device.CreateRenderTargetView(&back, None, Some(&mut target))?;
            let target = target.ok_or(E_FAIL)?;
            let mut strip = None;
            device.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Width: width,
                    Height: height,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: format,
                    SampleDesc: sample,
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut strip),
            )?;
            let strip = strip.ok_or(E_FAIL)?;
            let mut view = None;
            device.CreateShaderResourceView(&strip, None, Some(&mut view))?;
            let view = view.ok_or(E_FAIL)?;
            let mut constants = None;
            device.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: size_of::<Uniforms>() as u32,
                    Usage: D3D11_USAGE_DYNAMIC,
                    CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut constants),
            )?;
            let constants = constants.ok_or(E_FAIL)?;
            let (mut vertex, mut pixel, mut sampler) = (None, None, None);
            device.CreateVertexShader(vs, None, Some(&mut vertex))?;
            device.CreatePixelShader(ps, None, Some(&mut pixel))?;
            device.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    ComparisonFunc: D3D11_COMPARISON_NEVER,
                    MaxAnisotropy: 1,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
            let mut rasterizer = None;
            device.CreateRasterizerState(
                &D3D11_RASTERIZER_DESC {
                    FillMode: D3D11_FILL_SOLID,
                    CullMode: D3D11_CULL_NONE,
                    ScissorEnable: true.into(),
                    DepthClipEnable: true.into(),
                    ..Default::default()
                },
                Some(&mut rasterizer),
            )?;
            context.RSSetState(rasterizer.as_ref());
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            context.VSSetShader(vertex.as_ref(), None);
            context.PSSetShader(pixel.as_ref(), None);
            context.PSSetSamplers(0, Some(&[sampler]));
            context.PSSetConstantBuffers(0, Some(&[Some(constants.clone())]));
            context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: width as f32,
                Height: height as f32,
                MaxDepth: 1.,
                ..Default::default()
            }]));
            let ready = swap.GetFrameLatencyWaitableObject();
            if ready.is_invalid() {
                return Err(Error::new(E_FAIL, "Missing frame latency object"));
            }
            Ok(Self {
                _composition: composition,
                _target: root,
                _visual: visual,
                swap,
                ready,
                wait_ms: timeout_ms(),
                context,
                output,
                size: (width as usize, height as usize),
                duplication,
                strip,
                view,
                target,
                constants,
                previous: None,
            })
        }
    }

    fn changed(&self, area: RECT, info: &DXGI_OUTDUPL_FRAME_INFO) -> bool {
        if info.LastPresentTime == 0 {
            return false;
        }
        // Bound metadata work. Overflow or unknown damage means refresh the whole strip.
        if info.TotalMetadataBufferSize == 0 {
            return true;
        }
        let mut dirty = [RECT::default(); 96];
        let mut moves = [DXGI_OUTDUPL_MOVE_RECT::default(); 48];
        let mut bytes = 0;
        unsafe {
            if self
                .duplication
                .GetFrameDirtyRects(size_of_val(&dirty) as u32, dirty.as_mut_ptr(), &mut bytes)
                .is_err()
                || dirty
                    .iter()
                    .take(bytes as usize / size_of::<RECT>())
                    .any(|r| intersects(*r, area))
            {
                return true;
            }
            if self
                .duplication
                .GetFrameMoveRects(size_of_val(&moves) as u32, moves.as_mut_ptr(), &mut bytes)
                .is_err()
            {
                return true;
            }
        }
        moves
            .iter()
            .take(bytes as usize / size_of::<DXGI_OUTDUPL_MOVE_RECT>())
            .any(|m| intersects(m.DestinationRect, area))
    }

    fn refresh(&self, area: RECT, moved: bool) -> Result<bool> {
        let mut frame = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;
        unsafe {
            match self.duplication.AcquireNextFrame(
                if self.previous.is_none() {
                    self.wait_ms
                } else {
                    0
                },
                &mut frame,
                &mut resource,
            ) {
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT && self.previous.is_some() => {
                    return Ok(false);
                }
                Err(e) => return Err(e),
                Ok(()) => {}
            }
            let copy = moved || self.changed(area, &frame);
            // Keep the acquired frame paired with exactly one release on every path.
            let source = resource
                .ok_or_else(|| Error::from(E_FAIL))
                .and_then(|r| r.cast::<ID3D11Texture2D>());
            if copy && let Ok(source) = &source {
                let src = D3D11_BOX {
                    left: area.left as u32,
                    top: area.top as u32,
                    front: 0,
                    right: area.right as u32,
                    bottom: area.bottom as u32,
                    back: 1,
                };
                self.context
                    .CopySubresourceRegion(&self.strip, 0, 0, 0, 0, source, 0, Some(&src));
            }
            self.duplication.ReleaseFrame()?;
            source?;
            Ok(copy)
        }
    }

    fn shade(&self, uniforms: &Uniforms) -> Result<()> {
        unsafe {
            // Flip-model Present unbinds the target. Bind before clearing it.
            self.context
                .OMSetRenderTargets(Some(&[Some(self.target.clone())]), None);
            let [cx, cy, hw, hh] = uniforms[0];
            let height = self.size.1 as i32;
            let pad = 2. + 5. * uniforms[2][0];
            self.context.ClearRenderTargetView(&self.target, &[0.; 4]);
            self.context.RSSetScissorRects(Some(&[RECT {
                left: ((cx - hw - pad) as i32).max(0),
                right: ((cx + hw + pad).ceil() as i32).min(self.size.0 as i32),
                top: ((cy - hh - pad) as i32).clamp(0, height),
                bottom: ((cy + hh + pad).ceil() as i32).clamp(0, height),
            }]));
            // Write-only dynamic constants avoid serializing the previous draw.
            // The desktop texture is always GPU-only.
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(
                &self.constants,
                0,
                D3D11_MAP_WRITE_DISCARD,
                0,
                Some(&mut mapped),
            )?;
            mapped.pData.cast::<Uniforms>().write(*uniforms);
            self.context.Unmap(&self.constants, 0);
            self.context
                .PSSetShaderResources(0, Some(&[Some(self.view.clone())]));
            self.context.Draw(3, 0);
            self.context.PSSetShaderResources(0, Some(&[None]));
            Ok(())
        }
    }

    fn draw(&mut self, rect: RECT, uniforms: Uniforms) -> Result<bool> {
        let area = RECT {
            left: rect.left - self.output.left,
            top: rect.top - self.output.top,
            right: rect.right - self.output.left,
            bottom: rect.bottom - self.output.top,
        };
        let moved = self.previous.is_none_or(|(old, _)| old != area);
        let changed = self.refresh(area, moved)?;
        if !changed && self.previous.is_some_and(|(_, u)| u == uniforms) {
            return Ok(false);
        }
        self.shade(&uniforms)?;
        unsafe {
            self.swap.Present(1, DXGI_PRESENT(0)).ok()?;
        }
        if changed {
            self.previous = Some((area, uniforms));
        } else if let Some((_, u)) = self.previous.as_mut() {
            *u = uniforms;
        }
        Ok(true)
    }
}

#[derive(Default)]
pub(super) struct Indicator {
    pipeline: Option<Pipeline>,
    retry: Option<Instant>,
    switched: bool,
    submitted: bool,
}

fn change_style(hwnd: RawWindow, gpu: bool) -> bool {
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let new = if gpu {
            style & !WS_EX_LAYERED
        } else {
            style | WS_EX_LAYERED
        };
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new as isize);
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & (WS_EX_LAYERED | WS_EX_NOREDIRECTIONBITMAP)
            == new & (WS_EX_LAYERED | WS_EX_NOREDIRECTIONBITMAP)
    }
}

impl Indicator {
    pub fn active(&self) -> bool {
        self.switched
    }

    pub fn release(&mut self, hwnd: RawWindow, excluded: bool) {
        self.pipeline = None;
        self.submitted = false;
        if std::mem::take(&mut self.switched) {
            change_style(hwnd, false);
            unsafe {
                SetWindowDisplayAffinity(
                    hwnd,
                    if excluded {
                        WDA_EXCLUDEFROMCAPTURE
                    } else {
                        WDA_NONE
                    },
                );
            }
        }
    }

    pub fn available(&self) -> bool {
        self.retry.is_none_or(|t| Instant::now() >= t)
            && unsafe { GetSystemMetrics(SM_REMOTESESSION) } == 0
    }

    pub fn wait(&mut self) -> bool {
        use windows::Win32::{Foundation::WAIT_OBJECT_0, System::Threading::WaitForSingleObject};
        if std::mem::take(&mut self.submitted)
            && let Some(pipeline) = &self.pipeline
        {
            return unsafe { WaitForSingleObject(pipeline.ready, pipeline.wait_ms) }
                == WAIT_OBJECT_0;
        }
        false
    }

    pub fn render(&mut self, hwnd: RawWindow, p: &PillRenderParams<'_>) -> bool {
        if let Err(error) = self.try_draw(hwnd, p) {
            log::debug!("GPU indicator unavailable, using layered window: {error}");
        } else {
            return true;
        }
        self.release(hwnd, true);
        self.retry = Some(Instant::now() + Duration::from_secs(3));
        false
    }

    fn try_draw(&mut self, hwnd: RawWindow, p: &PillRenderParams<'_>) -> Result<()> {
        let rect = RECT {
            left: p.win_x,
            top: p.win_y,
            right: p.win_x + p.w as i32,
            bottom: p.win_y + p.h as i32,
        };
        if self
            .pipeline
            .as_ref()
            .is_some_and(|g| !contains(g.output, rect) || g.size != (p.w, p.h))
        {
            self.pipeline = None;
        }
        if self.pipeline.is_none() {
            self.switched = true;
            if !change_style(hwnd, true) {
                return Err(Error::new(
                    E_FAIL,
                    "Cannot switch to DirectComposition window style",
                ));
            }
            if unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) } == 0 {
                return Err(Error::from_thread());
            }
            self.pipeline = Some(Pipeline::new(hwnd, rect)?);
            self.submitted = true;
            if !self.wait() {
                return Err(Error::new(E_FAIL, "Swap chain did not become ready"));
            }
        }
        let weld = crate::overlay::notch_weld_factor(p.style, p.neck_k);
        let cy = crate::overlay::effective_center_y(
            p.style, p.center_y, p.body_h, weld, p.from_top, p.h as f32,
        );
        let mut u = [[0.; 4]; 7];
        u[0] = [p.w as f32 * 0.5, cy, p.body_w * 0.5, p.body_h * 0.5];
        u[1] = [p.t, p.rms, p.opacity, p.is_transcribing as u8 as f32];
        u[2] = [
            weld,
            p.from_top as u8 as f32,
            p.h as f32,
            (p.style == OverlayStyle::CompactOrb) as u8 as f32,
        ];
        for (dest, source) in u[3..].iter_mut().zip(p.levels.chunks_exact(4)) {
            dest.copy_from_slice(source);
        }
        self.submitted |= self.pipeline.as_mut().ok_or(E_FAIL)?.draw(rect, u)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn monitor_and_damage_use_half_open_coordinates() {
        let left = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        let pill = RECT {
            left: -180,
            top: 20,
            right: 0,
            bottom: 84,
        };
        assert!(contains(left, pill));
        assert!(!intersects(
            pill,
            RECT {
                left: 0,
                top: 0,
                right: 20,
                bottom: 50
            }
        ));
        assert!(intersects(
            pill,
            RECT {
                left: -1,
                top: 0,
                right: 20,
                bottom: 50
            }
        ));
        assert!(!contains(left, RECT { right: 1, ..pill }));
    }

    #[test]
    fn shader_budget() -> Result<()> {
        compile(s!("vs_main"), s!("vs_5_0"))?;
        let ps = compile(s!("ps_main"), s!("ps_5_0"))?;
        let disassembly =
            unsafe { D3DDisassemble(ps.as_ptr().cast(), ps.len(), 0, PCSTR::null())? };
        let listing = unsafe {
            std::slice::from_raw_parts(
                disassembly.GetBufferPointer().cast(),
                disassembly.GetBufferSize(),
            )
        };
        let count = String::from_utf8_lossy(listing)
            .lines()
            .filter(|l| {
                let l = l.trim();
                !l.is_empty()
                    && !l.starts_with('/')
                    && !l.starts_with("dcl_")
                    && !l.starts_with("ps_")
            })
            .count();
        println!("Pixel shader has {count} instructions");
        assert!((1..200).contains(&count));
        Ok(())
    }

    // Run explicitly on a real Windows desktop. Only timestamp query results
    // come back to the CPU. No desktop pixel data is mapped or saved.
    #[test]
    #[ignore = "needs an interactive local DXGI output"]
    fn hardware_indicator() -> Result<()> {
        use windows_sys::core::w;
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                std::ptr::null(),
                WS_POPUP,
                0,
                0,
                248,
                124,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            assert!(!hwnd.is_null());
            let mut indicator = Indicator::default();
            for scale in [1., 1.5] {
                let mut p = PillRenderParams {
                    win_x: 0,
                    win_y: 0,
                    w: (248. * scale) as usize,
                    h: (124. * scale) as usize,
                    body_w: 188. * scale,
                    body_h: 56. * scale,
                    center_y: 45. * scale,
                    neck_k: 0.,
                    t: 0.,
                    opacity: 1.,
                    levels: &[0.5; 16],
                    rms: 0.4,
                    style: OverlayStyle::Pill,
                    from_top: true,
                    is_recording: true,
                    is_transcribing: false,
                    is_error_toast: false,
                    hover_alpha: 0.,
                    hover_stop_hot: false,
                    hover_discard_hot: false,
                    backdrop: None,
                };
                for style in [
                    OverlayStyle::EdgeBar,
                    OverlayStyle::Notch,
                    OverlayStyle::CompactOrb,
                    OverlayStyle::Pill,
                ] {
                    p.style = style;
                    p.t += 0.1;
                    indicator.try_draw(hwnd, &p)?;
                    assert!(indicator.wait());
                }
                let gpu = indicator.pipeline.as_ref().unwrap();
                let ctx = &gpu.context;
                let device = ctx.GetDevice()?;
                let query = |kind| -> Result<ID3D11Query> {
                    let mut q = None;
                    device.CreateQuery(
                        &D3D11_QUERY_DESC {
                            Query: kind,
                            MiscFlags: 0,
                        },
                        Some(&mut q),
                    )?;
                    q.ok_or(E_FAIL.into())
                };
                let disjoint = query(D3D11_QUERY_TIMESTAMP_DISJOINT)?;
                let start = query(D3D11_QUERY_TIMESTAMP)?;
                let end = query(D3D11_QUERY_TIMESTAMP)?;
                let mut uniforms = gpu.previous.unwrap().1;

                ctx.Begin(&disjoint);
                ctx.End(&start);
                for _ in 0..128 {
                    uniforms[1][0] += 1. / 60.;

                    gpu.shade(&uniforms)?;
                }
                ctx.End(&end);
                ctx.End(&disjoint);
                ctx.Flush();
                // The safe wrapper maps S_FALSE (not ready yet) to Ok(()).
                // Wait for an actual result before consuming timestamp values.
                let read = |q: &ID3D11Query,
                            ptr: *mut std::ffi::c_void,
                            bytes: usize|
                 -> Result<()> {
                    let deadline = Instant::now() + Duration::from_secs(3);
                    loop {
                        let hr =
                            (ctx.vtable().GetData)(ctx.as_raw(), q.as_raw(), ptr, bytes as u32, 0);
                        hr.ok()?;
                        if hr.0 == 0 {
                            return Ok(());
                        }
                        if Instant::now() > deadline {
                            return Err(E_FAIL.into());
                        }
                        std::thread::sleep(Duration::from_millis(1));
                    }
                };
                let mut timing = D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default();
                read(&disjoint, (&raw mut timing).cast(), size_of_val(&timing))?;
                assert!(!timing.Disjoint.as_bool() && timing.Frequency > 0);
                let (mut a, mut b) = (0u64, 0u64);
                read(&start, (&raw mut a).cast(), 8)?;
                read(&end, (&raw mut b).cast(), 8)?;
                assert!(b > a);
                println!(
                    "{}x{} mean GPU shade {:.4} ms",
                    p.w,
                    p.h,
                    (b - a) as f64 * 1000. / (timing.Frequency as f64 * 128.)
                );
                indicator.release(hwnd, true);
                // Verify the same handle accepts the layered fallback immediately.
                use windows_sys::Win32::{
                    Foundation::{POINT, SIZE},
                    Graphics::Gdi::*,
                };
                let dc = CreateCompatibleDC(std::ptr::null_mut());
                let bitmap = CreateBitmap(8, 8, 1, 32, [0u32; 64].as_ptr().cast());
                let old = SelectObject(dc, bitmap);
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                let zero = POINT { x: 0, y: 0 };
                let success = UpdateLayeredWindow(
                    hwnd,
                    std::ptr::null_mut(),
                    &zero,
                    &SIZE { cx: 8, cy: 8 },
                    dc,
                    &zero,
                    0,
                    &blend,
                    ULW_ALPHA,
                );
                let err = std::io::Error::last_os_error();
                SelectObject(dc, old);
                DeleteObject(bitmap);
                DeleteDC(dc);
                assert_ne!(success, 0, "UpdateLayeredWindow failed: {err}");

                assert!(!indicator.active());
                assert_ne!(
                    GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYERED,
                    0
                );
            }
            DestroyWindow(hwnd);
        }
        Ok(())
    }
}
