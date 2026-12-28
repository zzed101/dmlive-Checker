use super::*;

const EDIT: u32 = 870;
const APPLY: u32 = 871;
const CANCEL: u32 = 872;
const RESET: u32 = 873;
const FIRST: u32 = 880;
const PREVIEW: i32 = 900;
const FIELDS: [&str; 6] = ["date", "show", "venue", "city", "state", "country"];

unsafe fn preview(data: *mut DialogData) -> Option<String> {
    let edit = (*data).path_edit;
    let mut buf = vec![0; GetWindowTextLengthW(edit) as usize + 1];
    GetWindowTextW(edit, buf.as_mut_ptr(), buf.len() as i32);
    let text = util::from_wide(&buf);
    let mut valid = true;
    for (i, event) in naming::EXAMPLES.iter().enumerate() {
        let result = if text.trim().is_empty() { Err("Enter a pattern or restore the default.") }
            else { naming::render(&text, event) };
        let row = match result {
            Ok(name) => name,
            Err(e) if valid => { valid = false; e.to_string() }
            Err(_) => String::new(),
        };
        ctl::label_set_text(GetDlgItem((*data).hwnd, PREVIEW+i as i32), &row);
    }
    ctl::set_enabled((*data).ok_button, valid);
    valid.then_some(text)
}

pub unsafe fn command(data: *mut DialogData, id: u32, code: u32) {
    let edit = (*data).path_edit;
    if id == EDIT && code == EN_CHANGE { preview(data); return; }
    if code != BN_CLICKED { return; }
    match id {
        CANCEL => { close_dialog((*data).hwnd); }
        APPLY => if let Some(text) = preview(data) {
            (*data).pattern = Some(if text == naming::DEFAULT { String::new() } else { text });
            close_dialog((*data).hwnd);
        }
        RESET => {
            SetWindowTextW(edit, util::wide(naming::DEFAULT).as_ptr());
            SetFocus(edit);
        }
        880..=891 => {
            let index = (id-FIRST) as usize;
            let key = FIELDS[index % 6];
            let field = if index >= 6 { key.to_uppercase() } else { key.to_owned() };
            SetFocus(edit);
            SendMessageW(edit, EM_REPLACESEL, 1, util::wide(&format!("%{field}%")).as_ptr() as isize);
        }
        _ => {}
    }
}

pub unsafe fn edit(parent: *mut DialogData) {
    let owner = (*parent).hwnd;
    let (w,h) = (d(604),d(368));
    let dlg = match create_dialog(owner, "Concert folder naming", w,h, Box::new(DialogData::new(w,h))) {
        Ok(dlg) => dlg, Err(e) => { error_box(owner,&e); return; }
    };
    let hwnd = dlg.hwnd;
    let data = dlg.data;
    let inst = app().inst;
    let mut layout = Vec::new();
    let mut label = |id, text: &str, y, bold| {
        let ctrl = ctl::new_label(hwnd,inst,id,text,bold,if bold {Fg::Ink} else {Fg::Muted},
            LabelBg::Surface,Align::Left,false,0);
        ctl::place(ctrl,20,y,564,22,A_DEFAULT,&mut layout);
    };
    label(0,"Folder name pattern",12,true);
    label(0,"Insert a field at the cursor. The second row converts its value to uppercase.",73,false);
    label(0,"Optional text: %city%{, %state%}     ·     %show% includes the venue and location.",171,false);
    label(0,"Preview",199,true);
    for i in 0..3 { label(PREVIEW as usize+i,"",224+i as i32*24,false); }
    let edit = ctl::new_edit(hwnd,inst,EDIT as usize,0,None,false);
    ctl::place(edit,20,39,564,26,A_DEFAULT,&mut layout);
    (*data).path_edit = edit;
    (*data).tab_order.push(edit);
    for i in 0..12 {
        let field = FIELDS[i%6];
        let key = if i>=6 { field.to_uppercase() } else { field.to_owned() };
        let b = ctl::new_button(hwnd,inst,FIRST as usize+i,&format!("%{key}%"),BtnKind::Normal,false);
        ctl::place(b,20+(i%6) as i32*95,101+(i/6) as i32*36,89,28,A_DEFAULT,&mut layout);
        (*data).tab_order.push(b);
    }
    for (id,text,x,width) in [(RESET,"Restore default",20,130),(APPLY,"Apply",386,95),(CANCEL,"Cancel",489,95)] {
        let b = ctl::new_button(hwnd,inst,id as usize,text,if id==APPLY {BtnKind::Primary} else {BtnKind::Normal},false);
        if id==APPLY { (*data).ok_button=b; }
        ctl::place(b,x,318,width,28,A_DEFAULT,&mut layout);
        (*data).tab_order.push(b);
    }
    proc::set_dialog_layout(hwnd,layout);
    let text = (*parent).pattern.as_deref().filter(|s| !s.is_empty()).unwrap_or(naming::DEFAULT);
    SetWindowTextW(edit,util::wide(text).as_ptr());
    (*data).kind = DialogKind::Naming;
    preview(data);
    apply_title_theme(hwnd);
    run_modal(&dlg,edit,false);
    if (*data).pattern.is_some() { (*parent).pattern = (*data).pattern.take(); }
}
