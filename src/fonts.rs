use std::ffi::{c_int, c_void, CString};
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

const FONTS: [(&str, &[u8]); 6] = [
    (
        "Roboto-Light.ttf",
        include_bytes!("../vendor/roboto/Roboto-Light.ttf"),
    ),
    (
        "Roboto-Regular.ttf",
        include_bytes!("../vendor/roboto/Roboto-Regular.ttf"),
    ),
    (
        "Roboto-Medium.ttf",
        include_bytes!("../vendor/roboto/Roboto-Medium.ttf"),
    ),
    (
        "Roboto-Bold.ttf",
        include_bytes!("../vendor/roboto/Roboto-Bold.ttf"),
    ),
    (
        "Roboto-Black.ttf",
        include_bytes!("../vendor/roboto/Roboto-Black.ttf"),
    ),
    (
        "FiraSansCondensed-Heavy.ttf",
        include_bytes!("../vendor/fira/FiraSansCondensed-Heavy.ttf"),
    ),
];

#[link(name = "fontconfig")]
extern "C" {
    fn FcConfigGetCurrent() -> *mut c_void;
    fn FcConfigAppFontAddFile(config: *mut c_void, file: *const u8) -> c_int;
}

pub fn register(cache: &Path) -> io::Result<()> {
    let directory = cache.join("fonts");
    fs::create_dir_all(&directory)?;
    // Use this process's Fontconfig configuration before GTK creates a font map.
    let config = unsafe { FcConfigGetCurrent() };
    if config.is_null() {
        return Err(io::Error::other("Fontconfig configuration unavailable"));
    }
    for (name, data) in FONTS {
        let path = directory.join(name);
        if fs::read(&path).ok().as_deref() != Some(data) {
            let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
            if let Err(error) =
                fs::write(&temporary, data).and_then(|_| fs::rename(&temporary, &path))
            {
                let _ = fs::remove_file(temporary);
                return Err(error);
            }
        }
        let filename = CString::new(path.as_os_str().as_bytes())?;
        // Fontconfig reads the NUL-terminated path and owns the registered font.
        if unsafe { FcConfigAppFontAddFile(config, filename.as_ptr().cast()) } == 0 {
            return Err(io::Error::other(format!("Fontconfig rejected {name}")));
        }
    }
    Ok(())
}
