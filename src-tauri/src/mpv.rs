//! Minimal libmpv binding, loaded at runtime so PlayBox still starts if the DLL is missing.
use libloading::Library;
use std::ffi::{c_char, c_int, c_void, CStr, CString};

#[repr(C)]
struct Event { id: c_int, error: c_int, reply_userdata: u64, data: *mut c_void }

type Create = unsafe extern "C" fn() -> *mut c_void;
type Init = unsafe extern "C" fn(*mut c_void) -> c_int;
type SetOpt = unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int;
type Command = unsafe extern "C" fn(*mut c_void, *mut *const c_char) -> c_int;
type GetProp = unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_char;
type Free = unsafe extern "C" fn(*mut c_void);
type Wait = unsafe extern "C" fn(*mut c_void, f64) -> *mut Event;
type Destroy = unsafe extern "C" fn(*mut c_void);

pub struct Mpv {
    _lib: Library,
    h: *mut c_void,
    set_opt: SetOpt, command: Command, get_prop: GetProp, set_prop: SetOpt, free: Free, wait: Wait, destroy: Destroy,
}
unsafe impl Send for Mpv {}

pub const EV_NONE: i32 = 0;
pub const EV_SHUTDOWN: i32 = 1;
pub const EV_END_FILE: i32 = 7;
pub const EV_CLIENT_MSG: i32 = 16;

#[repr(C)]
struct ClientMsg { num_args: c_int, args: *const *const c_char }

impl Mpv {
    /// Full player window with the bundled uosc controls.
    pub fn new() -> Result<Mpv, String> {
        let dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("mpv-config")))
            .map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
        let mut o: Vec<(&str, String)> = vec![
            ("config", "yes".into()), ("config-dir", dir), ("idle", "yes".into()), ("force-window", "no".into()), ("keep-open", "no".into()),
            ("hwdec", "auto-safe".into()), ("vo", "gpu-next".into()), ("osc", "no".into()), ("osd-bar", "no".into()), ("border", "yes".into()), ("fullscreen", "yes".into()),
            ("input-default-bindings", "yes".into()), ("input-vo-keyboard", "yes".into()), ("sub-auto", "fuzzy".into()),
            ("autofit", "75%".into()), ("volume-max", "130".into()), ("title", "PlayBox — ${media-title}".into()),
            ("cache", "yes".into()), ("demuxer-max-bytes", "200MiB".into()), ("save-position-on-quit", "no".into()),
            ("ytdl", "no".into()), ("screenshot-directory", "~~desktop/".into()), ("background-color", "#000000".into()),
        ];
        o.push(("osd-font-size", "30".into()));
        Self::build(o)
    }

    /// Headless handle that dumps one frame as a JPEG (for thumbnails).
    pub fn new_thumb(outdir: &str) -> Result<Mpv, String> {
        Self::build(vec![
            ("config", "no".into()), ("load-scripts", "no".into()), ("osc", "no".into()), ("input-default-bindings", "no".into()),
            ("vo", "image".into()), ("vo-image-format", "jpg".into()), ("vo-image-jpeg-quality", "85".into()), ("vo-image-outdir", outdir.into()),
            ("ao", "null".into()), ("aid", "no".into()), ("sid", "no".into()), ("hwdec", "no".into()), ("hr-seek", "yes".into()),
            ("frames", "1".into()), ("idle", "no".into()), ("terminal", "no".into()), ("really-quiet", "yes".into()), ("ytdl", "no".into()),
        ])
    }

    fn build(opts: Vec<(&str, String)>) -> Result<Mpv, String> {
        unsafe {
            let lib = Library::new("libmpv-2.dll").map_err(|e| format!("libmpv-2.dll not found next to PlayBox ({e})"))?;
            let create: Create = *lib.get::<Create>(b"mpv_create\0").map_err(|e| e.to_string())?;
            let init: Init = *lib.get::<Init>(b"mpv_initialize\0").map_err(|e| e.to_string())?;
            let set_opt: SetOpt = *lib.get::<SetOpt>(b"mpv_set_option_string\0").map_err(|e| e.to_string())?;
            let command: Command = *lib.get::<Command>(b"mpv_command\0").map_err(|e| e.to_string())?;
            let get_prop: GetProp = *lib.get::<GetProp>(b"mpv_get_property_string\0").map_err(|e| e.to_string())?;
            let set_prop: SetOpt = *lib.get::<SetOpt>(b"mpv_set_property_string\0").map_err(|e| e.to_string())?;
            let free: Free = *lib.get::<Free>(b"mpv_free\0").map_err(|e| e.to_string())?;
            let wait: Wait = *lib.get::<Wait>(b"mpv_wait_event\0").map_err(|e| e.to_string())?;
            let destroy: Destroy = *lib.get::<Destroy>(b"mpv_terminate_destroy\0").map_err(|e| e.to_string())?;
            let h = create();
            if h.is_null() { return Err("mpv_create failed".into()); }
            let m = Mpv { _lib: lib, h, set_opt, command, get_prop, set_prop, free, wait, destroy };
            for (k, v) in opts { m.opt(k, &v); }
            if init(h) < 0 { return Err("mpv_initialize failed".into()); }
            Ok(m)
        }
    }
    fn opt(&self, k: &str, v: &str) {
        let (k, v) = (CString::new(k).unwrap(), CString::new(v).unwrap());
        unsafe { (self.set_opt)(self.h, k.as_ptr(), v.as_ptr()); }
    }
    pub fn set(&self, k: &str, v: &str) {
        let (k, v) = (CString::new(k).unwrap(), CString::new(v).unwrap());
        unsafe { (self.set_prop)(self.h, k.as_ptr(), v.as_ptr()); }
    }
    pub fn cmd(&self, args: &[&str]) -> bool {
        let c: Vec<CString> = args.iter().map(|a| CString::new(*a).unwrap()).collect();
        let mut p: Vec<*const c_char> = c.iter().map(|x| x.as_ptr()).collect();
        p.push(std::ptr::null());
        unsafe { (self.command)(self.h, p.as_mut_ptr()) >= 0 }
    }
    pub fn get(&self, k: &str) -> Option<String> {
        let k = CString::new(k).unwrap();
        unsafe {
            let p = (self.get_prop)(self.h, k.as_ptr());
            if p.is_null() { return None; }
            let s = CStr::from_ptr(p).to_string_lossy().to_string();
            (self.free)(p as *mut c_void);
            Some(s)
        }
    }
    pub fn poll(&self) -> i32 { self.wait_for(0.0) }
    /// Like `poll`, but also returns the first argument of a `script-message` (for EV_CLIENT_MSG).
    pub fn poll_msg(&self) -> (i32, Option<String>) {
        unsafe {
            let e = (self.wait)(self.h, 0.0);
            if e.is_null() { return (EV_NONE, None); }
            let id = (*e).id;
            if id == EV_CLIENT_MSG && !(*e).data.is_null() {
                let m = &*((*e).data as *const ClientMsg);
                if m.num_args > 0 && !m.args.is_null() && !(*m.args).is_null() {
                    return (id, Some(CStr::from_ptr(*m.args).to_string_lossy().to_string()));
                }
            }
            (id, None)
        }
    }
    pub fn wait_for(&self, secs: f64) -> i32 {
        unsafe { let e = (self.wait)(self.h, secs); if e.is_null() { EV_NONE } else { (*e).id } }
    }
}
impl Drop for Mpv {
    fn drop(&mut self) { unsafe { (self.destroy)(self.h); } }
}
