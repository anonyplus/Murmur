//! Lightweight, pill-only 60 FPS DXGI Desktop Duplication strip capturer.
//!
//! Designed strictly for the tiny top-edge floating Siri Liquid Glass pill (`~320×184` px):
//! - Uses `IDXGIOutput5::DuplicateOutput1` (`DXGI_FORMAT_B8G8R8A8_UNORM`) with clean fallback
//!   to `IDXGIOutput1::DuplicateOutput` and GDI `BitBlt` (all honor `WDA_EXCLUDEFROMCAPTURE`!).
//! - Crops ONLY the tiny pill strip via `CopySubresourceRegion` (~`0.18 ms/frame` GPU->CPU!).
//! - Instantiated on demand when the pill appears and released immediately on hide for
//!   strictly **0% idle GPU/CPU overhead** and zero contention with the `wgpu` dashboard.

/// Captured real desktop pixels directly behind the floating Siri pill.
#[derive(Clone)]
pub struct BackdropCrop {
    pub origin_x: i32,
    pub origin_y: i32,
    pub width: u32,
    pub height: u32,
    /// Tightly packed RGBA8 (`alpha = 255`), length = `width * height * 4`.
    pub rgba: Vec<u8>,
    /// True perceptual luminance (`0.0` pitch dark .. `1.0` pure white) behind the pill.
    pub mean_luma: f32,
}

fn compute_mean_luma(rgba: &[u8], w: u32, h: u32) -> f32 {
    if w == 0 || h == 0 || rgba.len() < (w * h * 4) as usize {
        return 0.25;
    }
    let step_x = (w / 12).max(1);
    let step_y = (h / 8).max(1);
    let mut sum = 0.0f64;
    let mut cnt = 0u64;
    let mut y = step_y / 2;
    while y < h {
        let mut x = step_x / 2;
        while x < w {
            let i = ((y * w + x) * 4) as usize;
            let r = rgba[i] as f64 / 255.0;
            let g = rgba[i + 1] as f64 / 255.0;
            let b = rgba[i + 2] as f64 / 255.0;
            sum += 0.2126 * r + 0.7152 * g + 0.0722 * b;
            cnt += 1;
            x += step_x;
        }
        y += step_y;
    }
    if cnt == 0 {
        0.25
    } else {
        (sum / cnt as f64) as f32
    }
}

/// Stateful pill-only real-time desktop capturer (lives exclusively on the overlay thread).
pub struct PillCapturer {
    #[cfg(windows)]
    dxgi: Option<win_dxgi::DxgiStrip>,
    #[cfg(windows)]
    last_init_attempt: Option<std::time::Instant>,
    #[cfg(windows)]
    last_gdi_poll: Option<std::time::Instant>,
}

impl PillCapturer {
    pub fn new() -> Self {
        Self {
            #[cfg(windows)]
            dxgi: None,
            #[cfg(windows)]
            last_init_attempt: None,
            #[cfg(windows)]
            last_gdi_poll: None,
        }
    }

    /// Release DXGI desktop duplication immediately when the pill hides (0% idle GPU/CPU).
    pub fn release(&mut self) {
        #[cfg(windows)]
        {
            if self.dxgi.is_some() {
                self.dxgi = None;
                self.last_init_attempt = None;
            }
            self.last_gdi_poll = None;
        }
    }

    /// Poll for a live updated backdrop crop behind `(x, y, w, h)` (+ `overscan` px margin).
    ///
    /// Returns `Some(BackdropCrop)` whenever a new desktop frame arrived (or `force == true`),
    /// and `None` if nothing changed so the caller reuses its existing cached crop cleanly.
    pub fn poll_strip(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        overscan: i32,
        force: bool,
    ) -> Option<BackdropCrop> {
        #[cfg(windows)]
        {
            let now = std::time::Instant::now();
            let cx = x + w / 2;
            let cy = y + h / 2;

            // Lazy-init DXGI Desktop Duplication for the monitor holding the pill.
            let can_try = self.dxgi.is_none()
                && self
                    .last_init_attempt
                    .map(|t| now.duration_since(t) >= std::time::Duration::from_secs(4))
                    .unwrap_or(true);
            if can_try {
                self.last_init_attempt = Some(now);
                match win_dxgi::DxgiStrip::init_for_point(cx, cy) {
                    Ok(state) => {
                        log::info!(
                            "Pill DXGI 60 FPS live backdrop active ({}x{} at {},{})",
                            state.desktop_w,
                            state.desktop_h,
                            state.desktop_x,
                            state.desktop_y
                        );
                        self.dxgi = Some(state);
                    }
                    Err(e) => {
                        log::warn!("Pill DXGI unavailable ({e}); using live BitBlt fallback");
                    }
                }
            }

            if let Some(ref mut state) = self.dxgi {
                let on_monitor = cx >= state.desktop_x
                    && cx < state.desktop_x + state.desktop_w as i32
                    && cy >= state.desktop_y
                    && cy < state.desktop_y + state.desktop_h as i32;
                if !on_monitor {
                    self.dxgi = None;
                    self.last_init_attempt = None;
                }
            }

            if let Some(ref mut state) = self.dxgi {
                match state.poll_frame() {
                    Ok(updated) => {
                        if state.has_frame && (updated || force) {
                            if let Some(crop) = state.crop_strip(x, y, w, h, overscan) {
                                return Some(crop);
                            }
                        } else if state.has_frame {
                            return None;
                        }
                    }
                    Err(win_dxgi::PollError::AccessLost) => {
                        log::info!("Pill DXGI access lost — re-acquiring");
                        self.dxgi = None;
                        self.last_init_attempt = None;
                    }
                }
            }

            // Clean live BitBlt fallback (throttled to ~25 FPS when not forced, also honors WDA).
            let gdi_due = force
                || self
                    .last_gdi_poll
                    .map(|t| now.duration_since(t) >= std::time::Duration::from_millis(40))
                    .unwrap_or(true);
            if gdi_due {
                self.last_gdi_poll = Some(now);
                return capture_screen_strip_gdi(x, y, w, h, overscan);
            }
            None
        }

        #[cfg(not(windows))]
        {
            let _ = (x, y, w, h, overscan, force);
            None
        }
    }
}

/// One-shot GDI `BitBlt` desktop strip capture (~0.4 ms, honors `WDA_EXCLUDEFROMCAPTURE`).
#[cfg(windows)]
pub fn capture_screen_strip_gdi(
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    overscan: i32,
) -> Option<BackdropCrop> {
    use std::ptr;
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, ReleaseDC, SRCCOPY, SelectObject,
    };

    let ox = x - overscan;
    let oy = y - overscan;
    let cw = (w + overscan * 2).max(1);
    let ch = (h + overscan * 2).max(1);

    unsafe {
        let screen_dc = GetDC(ptr::null_mut());
        if screen_dc.is_null() {
            return None;
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: cw,
                biHeight: -ch,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [std::mem::zeroed()],
        };
        let mut bits: *mut core::ffi::c_void = ptr::null_mut();
        let hbmp = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
        let mut out = None;
        if !hbmp.is_null() && !bits.is_null() {
            let old = SelectObject(mem_dc, hbmp);
            BitBlt(mem_dc, 0, 0, cw, ch, screen_dc, ox, oy, SRCCOPY);
            let src = std::slice::from_raw_parts(bits as *const u8, (cw * ch * 4) as usize);
            let mut rgba = vec![255u8; (cw * ch * 4) as usize];
            for (d, s) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(src.as_chunks::<4>().0) {
                d[0] = s[2];
                d[1] = s[1];
                d[2] = s[0];
                d[3] = 255;
            }
            let mean_luma = compute_mean_luma(&rgba, cw as u32, ch as u32);
            out = Some(BackdropCrop {
                origin_x: ox,
                origin_y: oy,
                width: cw as u32,
                height: ch as u32,
                rgba,
                mean_luma,
            });
            SelectObject(mem_dc, old);
            DeleteObject(hbmp);
        }
        DeleteDC(mem_dc);
        ReleaseDC(ptr::null_mut(), screen_dc);
        out
    }
}

#[cfg(not(windows))]
pub fn capture_screen_strip_gdi(
    _x: i32,
    _y: i32,
    _w: i32,
    _h: i32,
    _overscan: i32,
) -> Option<BackdropCrop> {
    None
}

#[cfg(windows)]
mod win_dxgi {
    use super::*;
    use windows::Win32::Graphics::Direct3D::{
        D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
    };
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_CPU_ACCESS_READ,
        D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
        D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING,
        D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
    };
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
    use windows::Win32::Graphics::Dxgi::{
        DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO, IDXGIDevice,
        IDXGIOutput, IDXGIOutput1, IDXGIOutput5, IDXGIOutputDuplication, IDXGIResource,
    };
    use windows::core::Interface;

    pub enum PollError {
        AccessLost,
    }

    pub struct DxgiStrip {
        device: ID3D11Device,
        context: ID3D11DeviceContext,
        dupl: IDXGIOutputDuplication,
        desktop_cache: Option<ID3D11Texture2D>,
        staging: Option<(u32, u32, ID3D11Texture2D)>,
        pub desktop_x: i32,
        pub desktop_y: i32,
        pub desktop_w: u32,
        pub desktop_h: u32,
        pub has_frame: bool,
    }

    impl DxgiStrip {
        pub fn init_for_point(px: i32, py: i32) -> anyhow::Result<Self> {
            unsafe {
                let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
                let mut device: Option<ID3D11Device> = None;
                let mut context: Option<ID3D11DeviceContext> = None;
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_HARDWARE,
                    Default::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&levels),
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )?;
                let device = device.ok_or_else(|| anyhow::anyhow!("D3D11 device null"))?;
                let context = context.ok_or_else(|| anyhow::anyhow!("D3D11 context null"))?;

                let dxgi_dev: IDXGIDevice = device.cast()?;
                let adapter = dxgi_dev.GetAdapter()?;

                let mut chosen: Option<(IDXGIOutput, i32, i32, u32, u32)> = None;
                let mut first_out: Option<(IDXGIOutput, i32, i32, u32, u32)> = None;
                let mut idx = 0u32;
                while let Ok(out) = adapter.EnumOutputs(idx) {
                    idx += 1;
                    let Ok(desc) = out.GetDesc() else { continue };
                    let r = desc.DesktopCoordinates;
                    let w = (r.right - r.left).max(0) as u32;
                    let h = (r.bottom - r.top).max(0) as u32;
                    if w == 0 || h == 0 {
                        continue;
                    }
                    if first_out.is_none() {
                        first_out = Some((out.clone(), r.left, r.top, w, h));
                    }
                    if px >= r.left && px < r.right && py >= r.top && py < r.bottom {
                        chosen = Some((out, r.left, r.top, w, h));
                        break;
                    }
                }
                let (output, dx, dy, dw, dh) = chosen
                    .or(first_out)
                    .ok_or_else(|| anyhow::anyhow!("No active DXGI output"))?;

                let formats = [DXGI_FORMAT_B8G8R8A8_UNORM];
                let dupl = if let Ok(out5) = output.cast::<IDXGIOutput5>() {
                    match out5.DuplicateOutput1(&device, 0, &formats) {
                        Ok(d) => d,
                        Err(_) => output.cast::<IDXGIOutput1>()?.DuplicateOutput(&device)?,
                    }
                } else {
                    output.cast::<IDXGIOutput1>()?.DuplicateOutput(&device)?
                };

                Ok(Self {
                    device,
                    context,
                    dupl,
                    desktop_cache: None,
                    staging: None,
                    desktop_x: dx,
                    desktop_y: dy,
                    desktop_w: dw,
                    desktop_h: dh,
                    has_frame: false,
                })
            }
        }

        /// Non-blocking `0 ms` poll draining up to the NEWEST available desktop frame
        /// so rapid 60–120 Hz scrolling never lags behind queued DWM frames!
        pub fn poll_frame(&mut self) -> Result<bool, PollError> {
            unsafe {
                let mut updated = false;
                for _ in 0..4 {
                    let mut frame_info = DXGI_OUTDUPL_FRAME_INFO::default();
                    let mut resource: Option<IDXGIResource> = None;
                    let hr = self.dupl.AcquireNextFrame(0, &mut frame_info, &mut resource);
                    match hr {
                        Ok(()) => {}
                        Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => break,
                        Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => {
                            return Err(PollError::AccessLost);
                        }
                        Err(_) => break,
                    }

                    let has_image_update = !self.has_frame
                        || frame_info.LastPresentTime != 0
                        || frame_info.TotalMetadataBufferSize > 0;

                    if has_image_update
                        && let Some(res) = resource
                            && let Ok(src_tex) = res.cast::<ID3D11Texture2D>() {
                                let mut desc = D3D11_TEXTURE2D_DESC::default();
                                src_tex.GetDesc(&mut desc);
                                if desc.Format == DXGI_FORMAT_B8G8R8A8_UNORM {
                                    let need_cache = self
                                        .desktop_cache
                                        .as_ref()
                                        .map(|c| {
                                            let mut cd = D3D11_TEXTURE2D_DESC::default();
                                            c.GetDesc(&mut cd);
                                            cd.Width != desc.Width || cd.Height != desc.Height
                                        })
                                        .unwrap_or(true);
                                    if need_cache {
                                        let cache_desc = D3D11_TEXTURE2D_DESC {
                                            Width: desc.Width,
                                            Height: desc.Height,
                                            MipLevels: 1,
                                            ArraySize: 1,
                                            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                                            SampleDesc: DXGI_SAMPLE_DESC {
                                                Count: 1,
                                                Quality: 0,
                                            },
                                            Usage: D3D11_USAGE_DEFAULT,
                                            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                                            CPUAccessFlags: 0,
                                            MiscFlags: 0,
                                        };
                                        let mut created: Option<ID3D11Texture2D> = None;
                                        if self
                                            .device
                                            .CreateTexture2D(&cache_desc, None, Some(&mut created))
                                            .is_ok()
                                        {
                                            self.desktop_cache = created;
                                        }
                                    }
                                    if let Some(ref cache) = self.desktop_cache {
                                        self.context.CopyResource(cache, &src_tex);
                                        self.has_frame = true;
                                        updated = true;
                                    }
                                }
                            }

                    let _ = self.dupl.ReleaseFrame();
                }
                Ok(updated)
            }
        }

        /// Copy ONLY the tiny pill strip (`~320×184` px) from the GPU desktop texture to CPU!
        pub fn crop_strip(
            &mut self,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            overscan: i32,
        ) -> Option<BackdropCrop> {
            let cache = self.desktop_cache.as_ref()?;
            let mon_l = self.desktop_x;
            let mon_t = self.desktop_y;
            let mon_r = mon_l + self.desktop_w as i32;
            let mon_b = mon_t + self.desktop_h as i32;

            let req_l = x - overscan;
            let req_t = y - overscan;
            let req_r = x + w + overscan;
            let req_b = y + h + overscan;

            let cl_l = req_l.clamp(mon_l, mon_r);
            let cl_t = req_t.clamp(mon_t, mon_b);
            let cl_r = req_r.clamp(mon_l, mon_r);
            let cl_b = req_b.clamp(mon_t, mon_b);
            if cl_r <= cl_l || cl_b <= cl_t {
                return None;
            }
            let cw = (cl_r - cl_l) as u32;
            let ch = (cl_b - cl_t) as u32;

            unsafe {
                let need_staging = self
                    .staging
                    .as_ref()
                    .map(|(sw, sh, _)| *sw != cw || *sh != ch)
                    .unwrap_or(true);
                if need_staging {
                    let st_desc = D3D11_TEXTURE2D_DESC {
                        Width: cw,
                        Height: ch,
                        MipLevels: 1,
                        ArraySize: 1,
                        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        Usage: D3D11_USAGE_STAGING,
                        BindFlags: 0,
                        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                        MiscFlags: 0,
                    };
                    let mut created: Option<ID3D11Texture2D> = None;
                    self.device
                        .CreateTexture2D(&st_desc, None, Some(&mut created))
                        .ok()?;
                    self.staging = Some((cw, ch, created?));
                }

                let (_, _, ref st_tex) = *self.staging.as_ref()?;
                let src_box = D3D11_BOX {
                    left: (cl_l - mon_l) as u32,
                    top: (cl_t - mon_t) as u32,
                    front: 0,
                    right: (cl_r - mon_l) as u32,
                    bottom: (cl_b - mon_t) as u32,
                    back: 1,
                };
                self.context
                    .CopySubresourceRegion(st_tex, 0, 0, 0, 0, cache, 0, Some(&src_box));

                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                self.context
                    .Map(st_tex, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                    .ok()?;

                let pitch = mapped.RowPitch as usize;
                let src_ptr = mapped.pData as *const u8;
                let mut rgba = vec![255u8; (cw * ch * 4) as usize];
                for yy in 0..ch as usize {
                    let row = std::slice::from_raw_parts(src_ptr.add(yy * pitch), cw as usize * 4);
                    let dst = &mut rgba[yy * cw as usize * 4..(yy + 1) * cw as usize * 4];
                    for (d, s) in dst.as_chunks_mut::<4>().0.iter_mut().zip(row.as_chunks::<4>().0) {
                        d[0] = s[2];
                        d[1] = s[1];
                        d[2] = s[0];
                        d[3] = 255;
                    }
                }
                self.context.Unmap(st_tex, 0);

                let mean_luma = compute_mean_luma(&rgba, cw, ch);
                Some(BackdropCrop {
                    origin_x: cl_l,
                    origin_y: cl_t,
                    width: cw,
                    height: ch,
                    rgba,
                    mean_luma,
                })
            }
        }
    }
}
