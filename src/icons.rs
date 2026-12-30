use egui::ColorImage;

pub fn load_window_icon() -> egui::IconData {
    let bytes = include_bytes!("../assets/CityKit.ico");
    match image::load_from_memory_with_format(bytes, image::ImageFormat::Ico) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            let (width, height) = rgba.dimensions();
            egui::IconData {
                rgba: rgba.into_raw(),
                width,
                height,
            }
        }
        Err(_) => egui::IconData {
            rgba: vec![255, 61, 139, 255].into_iter().cycle().take(64 * 64 * 4).collect(),
            width: 64,
            height: 64,
        },
    }
}

pub fn load_logo_image() -> Option<ColorImage> {
    let bytes = include_bytes!("../assets/logo-256.png");
    image::load_from_memory(bytes).ok().map(|i| {
        let rgba = i.to_rgba8();
        let (w, h) = rgba.dimensions();
        ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba)
    })
}

pub fn cap_icon_size(ci: ColorImage, max_dim: usize) -> ColorImage {
    if ci.size[0] <= max_dim && ci.size[1] <= max_dim {
        return ci;
    }
    let rgba: Vec<u8> = ci.pixels.iter().flat_map(|p| [p.r(), p.g(), p.b(), p.a()]).collect();
    if let Some(img) = image::RgbaImage::from_raw(ci.size[0] as u32, ci.size[1] as u32, rgba) {
        let dyn_img = image::DynamicImage::ImageRgba8(img);
        let resized = dyn_img.resize(max_dim as u32, max_dim as u32, image::imageops::FilterType::Lanczos3).to_rgba8();
        let (w, h) = resized.dimensions();
        return ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &resized);
    }
    ci
}

pub fn fallback_png_for(id: &str) -> Option<&'static [u8]> {
    match id {
        "vodka" => Some(include_bytes!("../assets/icons/vodka.png")),
        "tequila" => Some(include_bytes!("../assets/icons/tequila.png")),
        "lmb" => Some(include_bytes!("../assets/icons/lmb.png")),
        "darner" => Some(include_bytes!("../assets/icons/darner.png")),
        "victory" => Some(include_bytes!("../assets/icons/victory.png")),
        "suspect" => Some(include_bytes!("../assets/icons/suspect.png")),
        _ => None,
    }
}

/// Detect generic Windows default exe/window icons (large near-white/gray flat body with low color diversity).
pub fn is_generic_default_icon(ci: &ColorImage) -> bool {
    let mut coarse = std::collections::HashSet::new();
    let mut opaque = 0usize;
    let mut light_flat = 0usize;
    for p in &ci.pixels {
        if p.a() <= 200 { continue; }
        opaque += 1;
        coarse.insert((p.r() >> 4, p.g() >> 4, p.b() >> 4));
        if p.r() > 225 && p.g() > 225 && p.b() > 225 { light_flat += 1; }
    }
    if opaque == 0 { return true; }
    let mut neutral_light = 0usize;
    for p in &ci.pixels {
        if p.a() <= 200 { continue; }
        let mx = p.r().max(p.g()).max(p.b());
        let mn = p.r().min(p.g()).min(p.b());
        if mx.saturating_sub(mn) <= 18 && mx > 205 { neutral_light += 1; }
    }
    let nl_ratio = neutral_light as f32 / opaque as f32;
    let light_ratio = light_flat as f32 / opaque as f32;
    nl_ratio > 0.32 && (coarse.len() < 70 || light_ratio > 0.35)
}

pub fn icon_has_solid_content(ci: &ColorImage) -> bool {
    let total = ci.pixels.len();
    if total == 0 { return false; }
    let opaque = ci.pixels.iter().filter(|p| p.a() > 32).count();
    (opaque as f32 / total as f32) >= 0.04
}

pub fn decode_png_color_image(bytes: &[u8]) -> Option<ColorImage> {
    image::load_from_memory(bytes).ok().map(|i| {
        let rgba = i.to_rgba8();
        let (w, h) = rgba.dimensions();
        ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba)
    }).map(|ci| cap_icon_size(ci, 128))
}

/// Extract high-resolution icon from a local executable via IShellItemImageFactory.
#[cfg(windows)]
pub fn extract_exe_icon(exe_path: &std::path::Path) -> Option<ColorImage> {
    if !exe_path.exists() {
        return None;
    }
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{
        DeleteObject, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER,
        BI_RGB, DIB_RGB_COLORS, HGDIOBJ, HBITMAP,
    };
    use windows::Win32::UI::Shell::{
        IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK,
    };
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let wide: Vec<u16> = OsStr::new(exe_path).encode_wide().chain(Some(0)).collect();
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;
        let hbm: HBITMAP = factory
            .GetImage(windows::Win32::Foundation::SIZE { cx: 128, cy: 128 }, SIIGBF_BIGGERSIZEOK)
            .ok()?;
        if hbm.0.is_null() {
            return None;
        }

        let mut bmp = BITMAP::default();
        let got = GetObjectW(
            HGDIOBJ(hbm.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bmp as *mut BITMAP as *mut std::ffi::c_void),
        );
        if got == 0 || bmp.bmWidth <= 0 || bmp.bmHeight <= 0 {
            let _ = DeleteObject(HGDIOBJ(hbm.0));
            return None;
        }
        let w = bmp.bmWidth as u32;
        let h = bmp.bmHeight as u32;
        if w > 1024 || h > 1024 {
            let _ = DeleteObject(HGDIOBJ(hbm.0));
            return None;
        }

        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
        let hdc = windows::Win32::Graphics::Gdi::GetDC(HWND::default());
        let lines = GetDIBits(
            hdc,
            hbm,
            0,
            h,
            Some(buf.as_mut_ptr() as *mut std::ffi::c_void),
            &mut bi,
            DIB_RGB_COLORS,
        );
        let _ = ReleaseDC(HWND::default(), hdc);
        let _ = DeleteObject(HGDIOBJ(hbm.0));
        if lines == 0 {
            return None;
        }

        // BGRA -> RGBA, un-premultiply approximate for shell icons
        for px in buf.chunks_exact_mut(4) {
            let (b, g, r, a) = (px[0], px[1], px[2], px[3]);
            if a > 0 && a < 255 {
                let af = a as f32 / 255.0;
                px[0] = ((r as f32 / af).min(255.0)) as u8;
                px[1] = ((g as f32 / af).min(255.0)) as u8;
                px[2] = ((b as f32 / af).min(255.0)) as u8;
            } else {
                px[0] = r;
                px[1] = g;
                px[2] = b;
            }
            px[3] = a;
        }
        Some(ColorImage::from_rgba_unmultiplied(
            [w as usize, h as usize],
            &buf,
        )).map(|ci| cap_icon_size(ci, 128))
    }
}

#[cfg(not(windows))]
pub fn extract_exe_icon(_exe_path: &std::path::Path) -> Option<ColorImage> {
    None
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn window_icon_and_real_exe_icons_decode() {
        let wi = super::load_window_icon();
        assert_eq!(wi.rgba.len(), (wi.width * wi.height * 4) as usize);
        assert!(wi.width >= 128);

        let mut candidates = vec![
            std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_default()).join("explorer.exe"),
        ];
        if let Ok(extra) = std::env::var("CK_ICON_TEST_EXES") {
            for p in extra.split(';').map(|s| s.trim()).filter(|s| !s.is_empty()) {
                candidates.push(std::path::PathBuf::from(p));
            }
        }
        for path in candidates {
            let p_str = path.display().to_string();
            if path.exists() {
                let ci = super::extract_exe_icon(&path);
                assert!(ci.is_some(), "should extract icon from {p_str}");
                let ci = ci.unwrap();
                assert!(ci.size[0] >= 32 && ci.size[1] >= 32);
                // Must not be solid single color (verify real icon pixels)
                let first = [ci.pixels[0].r(), ci.pixels[0].g(), ci.pixels[0].b()];
                let varied = ci.pixels.iter().any(|px| [px.r(), px.g(), px.b()] != first);
                assert!(varied, "icon should contain varied colors");
            }
        }
    }
}
