//! Pointer coordinates and fitted-image dimensions are local to the image control.
use super::*;

#[derive(Default)]
pub(super) struct View {
    steps: f64,
    pan: (f64,f64),
    last: Option<(i32,i32)>,
    dragging: bool,
    bounds: Cell<(f64,f64,f64,f64,f64,f64)>,
}

impl View {
    pub fn zoom(&self) -> f64 { self.steps.exp2() }

    // Store offsets as fractions of the scaled dimensions so expansion preserves the focal point.
    pub fn geometry(&self, r: RECT, fit: (f64,f64)) -> (i32,i32,i32,i32) {
        let cx = (r.left+r.right) as f64/2.;
        let cy = (r.top+r.bottom) as f64/2.;
        let w = (r.right-r.left) as f64;
        let h = (r.bottom-r.top) as f64;
        self.bounds.set((cx,cy,w,h,fit.0,fit.1));
        let axis = |c:f64,limit:f64,n:f64,p:f64| {
            let size = n*self.zoom();
            let max = ((size-limit)/2.).max(0.);
            ((c+(p*size).clamp(-max,max)-size/2.).round() as i32,size.round() as i32)
        };
        let (x,width) = axis(cx,w,fit.0,self.pan.0);
        let (y,height) = axis(cy,h,fit.1,self.pan.1);
        (x,y,width,height)
    }

    fn transform(&mut self, delta:f64, x:f64,y:f64) {
        let (cx,cy,w,h,fw,fh) = self.bounds.get();
        if fw<=0. || fh<=0. {return;}
        let old = self.zoom();
        self.steps = (self.steps+delta).clamp(0.,4.);
        let new = self.zoom();
        let axis = |pan:f64, center:f64, cursor:f64, fit:f64, span:f64| {
            let clamp = |p:f64,z:f64| {
                let max = (0.5-span/(2.*fit*z)).max(0.);
                p.clamp(-max,max)
            };
            let change = if delta==0. { cursor/(fit*new) }
                else { (cursor-center)*(1./new-1./old)/fit };
            clamp(clamp(pan,old)+change,new)
        };
        self.pan = (axis(self.pan.0,cx,x,fw,w),axis(self.pan.1,cy,y,fh,h));
    }
}

pub(super) unsafe extern "system" fn input(hwnd:HWND,msg:u32,wp:WPARAM,lp:LPARAM,id:usize,_:usize)->LRESULT {
    if msg==WM_SETCURSOR && lp as u16==HTCLIENT as u16 {
        SetCursor(LoadCursorW(std::ptr::null_mut(),IDC_HAND));
        return 1;
    }
    if msg==WM_CONTEXTMENU {
        PostMessageW(GetParent(hwnd),WM_COMMAND,SAVE as usize,hwnd as isize);
        return 0;
    }
    if msg==WM_NCDESTROY { RemoveWindowSubclass(hwnd,Some(input),id); }
    if !matches!(msg, WM_MOUSEMOVE|WM_MOUSEWHEEL|WM_LBUTTONDOWN|WM_LBUTTONUP|WM_CAPTURECHANGED|WM_LBUTTONDBLCLK|WM_MOUSELEAVE) {
        return DefSubclassProc(hwnd,msg,wp,lp);
    }
    let parent = GetParent(hwnd);
    let ptr = GetWindowLongPtrW(parent,GWLP_USERDATA) as *mut DialogData;
    if ptr.is_null() { return 0; }
    let DialogKind::Reader(reader) = &mut (*ptr).kind else {return 0;};
    let v = &mut reader.view;
    let (x,y) = (lp as i16 as i32,(lp>>16) as i16 as i32);
    match msg {
        WM_MOUSEWHEEL => {
            let mut pt = POINT{x,y};
            ScreenToClient(hwnd,&mut pt);
            let delta = (wp>>16) as i16;
            if delta != 0 {
                v.transform(delta as f64/480.,pt.x as f64,pt.y as f64);
                InvalidateRect(hwnd,std::ptr::null(),0);
            }
        }
        WM_LBUTTONDOWN|WM_LBUTTONDBLCLK => {
            v.last = Some((x,y));
            v.dragging = false;
            SetFocus(hwnd);
            SetCapture(hwnd);
        }
        WM_MOUSEMOVE => {
            if let Some((a,b))=v.last {
                if !v.dragging && (x-a).abs().max((y-b).abs()) < d(4) {return 0;}
                v.dragging=true;
                if v.zoom()>1. {SetCursor(LoadCursorW(std::ptr::null_mut(),IDC_SIZEALL));}
                v.last=Some((x,y));
                if v.zoom()>1. {
                    v.transform(0.,(x-a) as f64,(y-b) as f64);
                    InvalidateRect(hwnd,std::ptr::null(),0);
                }
            }
        }
        WM_LBUTTONUP => {
            let click = v.last.take().is_some_and(|(a,b)| !v.dragging &&
                (x-a).abs().max((y-b).abs()) < d(4));
            if GetCapture()==hwnd {ReleaseCapture();}
            if click {PostMessageW(parent,WM_COMMAND,PHOTO as usize,hwnd as isize);}
        }
        WM_CAPTURECHANGED => v.last=None,
        _ => {}
    }
    0
}

pub(super) unsafe fn buffered(reader:&Reader,dis:&DRAWITEMSTRUCT) {
    let (w,h)=(dis.rcItem.right,dis.rcItem.bottom);
    if w<=0 || h<=0 {return;}
    let dc = CreateCompatibleDC(dis.hDC);
    let bitmap = CreateCompatibleBitmap(dis.hDC,w,h);
    if dc.is_null() || bitmap.is_null() {
        gallery::paint(reader,dis);
    } else {
        let old=SelectObject(dc,bitmap);
        let mut frame=*dis;
        frame.hDC=dc;
        gallery::paint(reader,&frame);
        BitBlt(dis.hDC,0,0,w,h,dc,0,0,SRCCOPY);
        SelectObject(dc,old);
    }
    if !bitmap.is_null(){DeleteObject(bitmap);}
    if !dc.is_null(){DeleteDC(dc);}
}

#[test]
fn cursor_zoom_and_pan_stay_inside_image() {
    let mut v=View::default();
    let r=RECT{left:0,top:0,right:400,bottom:200};
    let fit=(400.,200.);
    assert_eq!(v.geometry(r,fit),(0,0,400,200));
    v.transform(1.,100.,50.);
    assert_eq!(v.geometry(r,fit),(-100,-50,800,400));
    v.transform(0.,900.,-900.);
    assert_eq!(v.geometry(r,fit),(0,-200,800,400));
    v.transform(-4.,300.,120.);
    assert_eq!(v.geometry(r,fit),(0,0,400,200));
}
