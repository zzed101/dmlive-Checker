//! Decodes the embedded `MARK` PNG logo resource into a 32-bit premultiplied
//! DIB for AlphaBlend drawing on the top bar.

use super::base::*;
use crate::util;
use std::cell::RefCell;
use windows_sys::core::PCWSTR;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::*;

struct Logo {
    hdc: HDC,
    bmp: HBITMAP,
    previous: HGDIOBJ,
    w: i32,
    h: i32,
}

impl Drop for Logo {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.hdc, self.previous);
            DeleteObject(self.bmp);
            DeleteDC(self.hdc);
        }
    }
}

thread_local! {
    static LOGO: RefCell<Option<Logo>> = const { RefCell::new(None) };
}

pub unsafe fn init_logo(inst: HINSTANCE) {
    let name = util::wide("MARK");
    let hres = FindResourceW(inst, name.as_ptr(), 10usize as PCWSTR);
    if hres.is_null() {
        return;
    }
    let size = SizeofResource(inst, hres) as usize;
    let hglob = LoadResource(inst, hres);
    let ptr = LockResource(hglob) as *const u8;
    if ptr.is_null() || size == 0 {
        return;
    }
    let bytes = std::slice::from_raw_parts(ptr, size);
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = match dec.read_info() {
        Ok(r) => r,
        Err(_) => return,
    };
    let mut buf = vec![0u8; reader.output_buffer_size().unwrap_or(0)];
    let info = match reader.next_frame(&mut buf) {
        Ok(i) => i,
        Err(_) => return,
    };
    let (sw, sh) = (info.width as i32, info.height as i32);
    if sw <= 0 || sh <= 0 {
        return;
    }
    let ch: usize = match info.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Grayscale => 1,
        _ => 4,
    };
    if buf.len() < sw as usize * sh as usize * ch {
        return;
    }
    let sample = |x: i32, y: i32| -> (u8, u8, u8, u8) {
        let x = x.clamp(0, sw - 1) as usize;
        let y = y.clamp(0, sh - 1) as usize;
        let i = (y * sw as usize + x) * ch;
        let b = &buf[i..i + ch];
        match ch {
            4 => (b[0], b[1], b[2], b[3]),
            3 => (b[0], b[1], b[2], 255),
            2 => (b[0], b[0], b[0], b[1]),
            _ => (b[0], b[0], b[0], 255),
        }
    };
    // The toolbar mark is artwork. Preserve its colors in both themes.
    let target = d(42).max(1);
    let mut pixels = vec![0u32; (target * target) as usize];
    for ty in 0..target {
        for tx in 0..target {
            let fx = (tx as f32 + 0.5) * sw as f32 / target as f32 - 0.5;
            let fy = (ty as f32 + 0.5) * sh as f32 / target as f32 - 0.5;
            let x0 = fx.floor() as i32;
            let y0 = fy.floor() as i32;
            let ax = fx - x0 as f32;
            let ay = fy - y0 as f32;
            let mut c = [0f32; 4];
            for (dx, wx) in [(0, 1.0 - ax), (1, ax)] {
                for (dy, wy) in [(0, 1.0 - ay), (1, ay)] {
                    let p = sample(x0 + dx, y0 + dy);
                    let alpha = p.3 as f32 / 255.0;
                    let weight = wx * wy * alpha;
                    c[0] += p.0 as f32 * weight;
                    c[1] += p.1 as f32 * weight;
                    c[2] += p.2 as f32 * weight;
                    c[3] += weight * 255.0;
                }
            }
            let alpha = c[3].round().clamp(0.0, 255.0);
            let r = (c[0]).round().clamp(0.0, 255.0) as u32;
            let g = (c[1]).round().clamp(0.0, 255.0) as u32;
            let b = (c[2]).round().clamp(0.0, 255.0) as u32;
            pixels[(ty * target + tx) as usize] = b | (g << 8) | (r << 16) | ((alpha as u32) << 24);
        }
    }
    let mut bmi: BITMAPINFO = std::mem::zeroed();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = target;
    bmi.bmiHeader.biHeight = -target;
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let screen = GetDC(std::ptr::null_mut());
    let bmp = CreateDIBSection(screen, &bmi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
    ReleaseDC(std::ptr::null_mut(), screen);
    if bmp.is_null() || bits.is_null() {
        return;
    }
    std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u32, pixels.len());
    let hdc = CreateCompatibleDC(std::ptr::null_mut());
    if hdc.is_null() {
        DeleteObject(bmp);
        return;
    }
    let previous = SelectObject(hdc, bmp);
    LOGO.with(|l| *l.borrow_mut() = Some(Logo { hdc, bmp, previous, w: target, h: target }));
}

pub unsafe fn draw_logo(hdc: HDC, x: i32, y: i32, w: i32, h: i32) {
    LOGO.with(|l| {
        if let Some(logo) = l.borrow().as_ref() {
            let bf = BLENDFUNCTION {
                BlendOp: 0,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: 1,
            };
            AlphaBlend(hdc, x, y, w, h, logo.hdc, 0, 0, logo.w, logo.h, bf);
        }
    });
}
