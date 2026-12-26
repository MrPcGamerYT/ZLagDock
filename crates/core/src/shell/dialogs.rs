//! Windows' file dialogs over a window of ours (Settings'): a file to open, or where to save one.
//! Both block until the user is done (run them off the UI thread); None when cancelled.
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{FOS_FILEMUSTEXIST, FOS_OVERWRITEPROMPT, FileOpenDialog, FileSaveDialog, IFileDialog, IFileOpenDialog, IFileSaveDialog, SIGDN_FILESYSPATH};
use windows::core::{HSTRING, PCWSTR};

/// What a dialog lists: the type's name and its patterns ("*.Z LAG Dock;*.json").
pub struct Filter<'a> {
    pub name: &'a str,
    pub spec: &'a str,
}

/// Its filter (and title, unless ""), then shown over `owner` (0: none): the path picked.
unsafe fn run(d: &IFileDialog, owner: isize, title: &str, filter: &Filter) -> Option<String> {
    unsafe {
        let (name, spec) = (HSTRING::from(filter.name), HSTRING::from(filter.spec));
        d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: PCWSTR(spec.as_ptr()) }]).ok()?;
        if !title.is_empty() {
            d.SetTitle(&HSTRING::from(title)).ok()?;
        }
        d.Show((owner != 0).then(|| HWND(owner as _))).ok()?; // an error when cancelled
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

/// A file to open.
pub fn open_file(owner: isize, title: &str, filter: &Filter) -> Option<String> {
    unsafe {
        _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetOptions(d.GetOptions().ok()? | FOS_FILEMUSTEXIST).ok()?;
        run(&d, owner, title, filter)
    }
}

/// Where to save a file: `name` suggested; `ext` (no dot) added when the user types none, and
/// Windows asks before replacing a file.
pub fn save_file(owner: isize, title: &str, filter: &Filter, name: &str, ext: &str) -> Option<String> {
    unsafe {
        _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetOptions(d.GetOptions().ok()? | FOS_OVERWRITEPROMPT).ok()?;
        d.SetFileName(&HSTRING::from(name)).ok()?;
        d.SetDefaultExtension(&HSTRING::from(ext)).ok()?;
        run(&d, owner, title, filter)
    }
}
