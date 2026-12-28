//! Decode local copies on the reader worker. No URI is passed to Windows imaging.
use super::*;
use crate::{net, wiki::pictures::Picture};
use std::path::Path;
use crate::wiki::storage;
use std::ptr::null_mut;
// SHCreateMemStream returns an IStream with a single owned reference.
// Keep it alive until the GDI+ image using its bytes has been disposed.
struct Stream(*mut std::ffi::c_void);
impl Drop for Stream {
    fn drop(&mut self) {
        unsafe {
            let vtable=*(self.0 as *const *const *const std::ffi::c_void);
            let release: unsafe extern "system" fn(*mut std::ffi::c_void)->u32=
                std::mem::transmute(*vtable.add(2));
            release(self.0);
        }
    }
}
use windows_sys::Win32::Graphics::GdiPlus as gd;

pub struct Bitmap {
    data: Vec<u32>,
    width: i32,
    height: i32,
}

fn init() -> bool {
    static READY: OnceLock<bool> = OnceLock::new();
    *READY.get_or_init(|| unsafe {
        let mut token = 0;
        let input = gd::GdiplusStartupInput {
            GdiplusVersion: 1, SuppressExternalCodecs: 1, ..Default::default()
        };
        gd::GdiplusStartup(&mut token, &input, null_mut()) == 0
    })
}

struct Image(*mut gd::GpImage);
impl Drop for Image {
    fn drop(&mut self) { unsafe { gd::GdipDisposeImage(self.0); } }
}

impl Bitmap {
    // The scan buffer is premultiplied BGRA, PixelFormat32bppPARGB.
    unsafe fn view(width:i32, height:i32, pixels:*const u8) -> Option<Image> {
        let mut bitmap = null_mut();
        if gd::GdipCreateBitmapFromScan0(width,height,width*4,
            0x000e200b, pixels, &mut bitmap) != 0 { return None; }
        Some(Image(bitmap.cast()))
    }

    fn decode(bytes:&[u8])->Option<Self> {
        if !init() || bytes.len()>links::MAX_INDEX_DOCUMENT {return None;}
        if ![b"\xff\xd8\xff".as_slice(), b"\x89PNG\r\n\x1a\n",
            b"GIF87a", b"GIF89a", b"BM"].iter().any(|magic| bytes.starts_with(magic)) { return None; }
        unsafe {
            let mut raw = null_mut();
            let ptr=SHCreateMemStream(bytes.as_ptr(),bytes.len() as u32);
            if ptr.is_null() {return None;}
            let stream=Stream(ptr);
            if gd::GdipLoadImageFromStream(stream.0,&mut raw)!=0 {
                return None;
            }
            let source = Image(raw);
            let (mut w,mut h) = (0,0);
            if gd::GdipGetImageWidth(source.0,&mut w) != 0 || gd::GdipGetImageHeight(source.0,&mut h) != 0 ||
                w == 0 || h == 0 || w as u64 * h as u64 > 36_000_000 || w.max(h) > 16000 { return None; }
            let scale = (3200.0 / w.max(h) as f64).min(1.0);
            let width = ((w as f64 * scale).round() as i32).max(1);
            let height = ((h as f64 * scale).round() as i32).max(1);
            let mut out = Self { width, height, data: vec![0; (width * height) as usize] };
            let target = Self::view(width,height,out.data.as_mut_ptr().cast())?;
            let mut g = null_mut();
            if gd::GdipGetImageGraphicsContext(target.0, &mut g) != 0 { return None; }
            gd::GdipSetInterpolationMode(g, gd::InterpolationModeHighQualityBicubic);
            let ok = gd::GdipDrawImageRectI(g,source.0,0,0,width,height) == 0;
            gd::GdipDeleteGraphics(g);
            drop(target);
            ok.then_some(out)
        }
    }

    unsafe fn draw(&self, dc: HDC, area: RECT, view: &viewport::View) {
        let Some(image) = Self::view(self.width,self.height,self.data.as_ptr().cast()) else { return; };
        let mut g = null_mut();
        if gd::GdipCreateFromHDC(dc, &mut g) != 0 { return; }
        let (w,h) = (area.right-area.left, area.bottom-area.top);
        let scale = (w as f64/self.width as f64).min(h as f64/self.height as f64);
        let fit = (scale*self.width as f64,scale*self.height as f64);
        let rect = view.geometry(area, fit);
        gd::GdipSetClipRectI(g, area.left, area.top, w,h,gd::CombineModeReplace);
        gd::GdipSetInterpolationMode(g, gd::InterpolationModeBilinear);
        gd::GdipDrawImageRectI(g,image.0,rect.0,rect.1,rect.2,rect.3);
        gd::GdipDeleteGraphics(g);
    }
}

pub fn load(dir: &Path, p: &Picture, refresh: bool) -> Option<Bitmap> {
    static LOCKS: [std::sync::Mutex<()>; 64] = [const { std::sync::Mutex::new(()) };64];
    let _guard=LOCKS[crc32fast::hash(p.url.as_bytes()) as usize%64].lock().ok()?;
    load_with(dir, p, refresh, |url| net::block_on(net::fetch_wiki_bytes(url)).ok().map(|(data,_)| data))
}

fn load_with(dir: &Path, p: &Picture, refresh: bool, fetch: impl Fn(&str) -> Option<Vec<u8>>) -> Option<Bitmap> {
    let cached=||Bitmap::decode(&storage::image(dir,&p.url)?);
    let preview=||{
        if p.preview==p.url {return None;}
        let bytes=storage::image(dir,&p.preview)?;
        let bitmap=Bitmap::decode(&bytes)?;
        let _=storage::save_image(dir,&p.url,&bytes);
        Some(bitmap)
    };
    if !refresh {
        if let Some(b)=cached().or_else(preview) {return Some(b);}
    }
    for src in std::iter::once(&p.url).chain((p.url!=p.preview).then_some(&p.preview)) {
        let Some(data)=fetch(src) else {continue;};
        if let Some(b)=Bitmap::decode(&data) {
            if let Err(e)=storage::save_image(dir,&p.url,&data) {
                net::log_diagnostics("Reader image storage failed",&e);
            }
            return Some(b);
        }
    }
    cached().or_else(preview)
}

pub unsafe fn paint(reader: &Reader, dis: &DRAWITEMSTRUCT) {
    let p = pal();
    let a = &reader.articles[reader.active];
    let rc = dis.rcItem;
    let dc = dis.hDC;
    fill_rect(dc,&rc,p.paper);
    let Some(pic) = a.photos.get(a.index) else { return; };
    let mut inset = rc;
    InflateRect(&mut inset,-d(12),-d(10));
    let mut label = inset;
    label.bottom = label.top+d(22);
    let counter = if reader.view.zoom() > 1.0 {
        format!("{} / {}   {:.0}%",a.index+1,a.photos.len(),reader.view.zoom()*100.0)
    } else { format!("Image {} of {}",a.index+1,a.photos.len()) };
    draw_text(dc,&counter,label,p.blue,true,Align::Left,true);
    draw_text(dc,if reader.expanded { "Reduce" } else { "Enlarge" },label,p.muted,false,Align::Right,true);
    if label.right-label.left >= d(355) {
        draw_text(dc,"Wheel to zoom · Drag to pan",label,p.muted,false,Align::Center,true);
    }
    inset.top = label.bottom + d(8);
    let mut cap = inset;
    if !pic.caption.is_empty() {
        let text = util::wide(&pic.caption);
        let old = SelectObject(dc,font(false).cast());
        let flags = DT_WORDBREAK | DT_NOPREFIX;
        let height = DrawTextW(dc,text.as_ptr(),-1,&mut cap,flags | DT_CALCRECT);
        cap = inset;
        cap.top = (inset.bottom-height).max(inset.bottom - (inset.bottom-inset.top)/3);
        inset.bottom = cap.top - d(12);
        SetTextColor(dc,p.muted);
        SetBkMode(dc,TRANSPARENT as i32);
        DrawTextW(dc,text.as_ptr(),-1,&mut cap,flags | DT_END_ELLIPSIS);
        SelectObject(dc,old);
    }
    if let Some(bitmap) = &a.bitmap {
        bitmap.draw(dc,inset,&reader.view);
    } else {
        draw_text(dc,if a.loading { "Loading image…" } else { "Image unavailable" },inset,p.muted,false,Align::Center,true);
    }
    if dis.itemState & ODS_FOCUS != 0 { FrameRect(dc,&rc,brush(p.blue)); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_fallback_survives_offline_and_invalid_refresh() {
        let p = Picture {
            url: "https://dmlive.wiki/images/full.png".into(),
            preview: "https://dmlive.wiki/images/preview.png".into(),
            caption: "Ticket".into(),
        };
        let dir = std::env::temp_dir().join(format!("gallery-{}", util::guid_hex()));
        let png = include_bytes!("../../../../assets/mark.png");
        let preview = load_with(&dir,&p,false,|url| (url == p.preview).then(|| png.to_vec())).unwrap();
        let cached = load_with(&dir,&p,false,|_| panic!("cache miss")).unwrap();
        assert_eq!(preview.data, cached.data);
        let refreshed = load_with(&dir,&p,true,|_| Some(b"Bad response".to_vec())).unwrap();
        assert_eq!(preview.data, refreshed.data);
        storage::remove_alias(&dir,&p.url);
        assert!(load_with(&dir,&p,false,|_|None).is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn native_decoder_returns_real_pixels() {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mark.png");
        let bitmap = Bitmap::decode(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(bitmap.data.len(), (bitmap.width*bitmap.height) as usize);
        assert!(bitmap.data.iter().any(|pixel| *pixel != 0));
        assert!(Bitmap::decode(b"unsupported").is_none());
    }
}
