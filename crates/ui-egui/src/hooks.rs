/// Told every frame whether any tab has unsaved work, or an OCR review is not yet accepted or
/// rejected, so a host page can warn before leaving.
pub type HostDirtyFn = Box<dyn FnMut(bool)>;

/// Delivers a saved document to an embedding web page: name, bytes, and whether Save As was requested.
pub type HostSaveFn = Box<dyn Fn(&str, &[u8], bool) -> Result<(), String>>;

/// Tags document saves in the standalone host; other save requests are exports or copies.
pub const DOCUMENT_SAVE_PURPOSE: &str = "imprint-document:";

/// One outcome, in file-write order. A copy can displace someone else's saved file too.
pub struct CompletedBrowserSave {
    pub ticket: craft::host::PickId,
    pub displaced: Option<u64>,
}

/// Standalone only; an embedding page continues to own its own files and save protocol.
pub struct BrowserSaves {
    pub take: Box<dyn FnMut() -> Vec<CompletedBrowserSave>>,
    pub pending: Box<dyn Fn() -> bool>,
}
