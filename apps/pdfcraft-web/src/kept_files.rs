//! The standalone page serializes browser writes by physical file. Exporting a copy joins the
//! same queue as a document save, but never takes ownership of the picked destination.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use craft::host::{FileError, FileHandle, Files, PendingPick, PickId, PickRequest, Picked, WriteIntent};
use craft::platform::browser_files::BrowserFiles;
use pdfcraft_ui_egui::{CompletedBrowserSave, DOCUMENT_SAVE_PURPOSE};

use crate::browser_write_queue::{self, Destination, DownloadBaseline, Error, Intent, Outcome, Request, SaveMode};

/// A document's save, from the request until its answer is taken.
struct Save {
    id: PickId,
    request: PickRequest,
    answer: Option<Picked>,
}

/// The browser's files, with the chosen file of each document.
pub struct KeptFiles {
    inner: Arc<BrowserFiles>,
    saves: Arc<Mutex<Vec<Save>>>,
    completed: Arc<Mutex<Vec<CompletedBrowserSave>>>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl KeptFiles {
    /// `wake` runs when a save has ended, for the pass that takes its answer.
    pub fn new(inner: Arc<BrowserFiles>, wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self { inner, saves: Arc::default(), completed: Arc::default(), wake: Arc::new(wake) }
    }

    pub fn take_completed(&self) -> Vec<CompletedBrowserSave> {
        std::mem::take(&mut *lock(&self.completed))
    }

    pub fn has_pending_saves(&self) -> bool {
        !lock(&self.saves).is_empty() || !lock(&self.completed).is_empty()
    }
}

fn lock<T>(saves: &Mutex<T>) -> MutexGuard<'_, T> {
    saves.lock().unwrap_or_else(|e| e.into_inner())
}

impl Files for KeptFiles {
    fn pick(&self, request: PickRequest) -> PickId {
        self.inner.pick(request)
    }

    fn pick_with_read_limit(&self, request: PickRequest, limit: usize) -> PickId {
        self.inner.pick_with_read_limit(request, limit)
    }

    fn take_handles(&self, id: PickId) -> Option<Vec<FileHandle>> {
        self.inner.take_handles(id)
    }

    fn take_answer(&self, id: PickId) -> Option<Picked> {
        let mut saves = lock(&self.saves);
        let Some(at) = saves.iter().position(|save| save.id == id) else {
            return self.inner.take_answer(id);
        };
        let answer = saves.get_mut(at)?.answer.take()?;
        saves.remove(at);
        drop(saves);
        (self.wake)();
        Some(answer)
    }

    fn forget(&self, id: PickId) {
        lock(&self.saves).retain(|save| save.id != id);
        self.inner.forget(id);
    }

    fn pending_pick(&self) -> Option<PendingPick> {
        // Hold leaving the page until the app has applied the outcome and any displacement.
        let open = lock(&self.saves).first().map(|save| save.request.clone());
        open.map(|request| PendingPick { request, sheet: false }).or_else(|| self.inner.pending_pick())
    }

    fn read(&self, path: &Path) -> Result<Vec<u8>, FileError> {
        self.inner.read(path)
    }

    fn write(&self, path: &Path, bytes: &[u8], intent: WriteIntent) -> Result<bool, FileError> {
        self.inner.write(path, bytes, intent)
    }

    fn last_folder(&self, purpose: &str) -> Option<PathBuf> {
        self.inner.last_folder(purpose)
    }

    fn save(&self, request: PickRequest, bytes: Vec<u8>) -> PickId {
        let name = request.file_name.clone().filter(|name| !name.is_empty()).unwrap_or_else(|| "Document.pdf".into());
        let mode = if request.save_as { SaveMode::SaveAs } else { SaveMode::Save };
        let intent = match request.purpose.strip_prefix(DOCUMENT_SAVE_PURPOSE).and_then(|key| key.parse().ok()) {
            Some(document) => Intent::Save { document, mode, download_baseline: DownloadBaseline::Handoff },
            None => Intent::Copy,
        };
        // The inner files own the id space: a Folder pick opens no picker and only yields an id.
        let kind = request.filters.first().map_or_else(|| "File".into(), |f| f.name.clone());
        let id = self.inner.pick(PickRequest::folder("imprint-kept-save"));
        self.inner.forget(id);
        lock(&self.saves).push(Save { id, request, answer: None });
        let (inner, saves, completed, wake) = (self.inner.clone(), self.saves.clone(), self.completed.clone(), self.wake.clone());
        browser_write_queue::submit(
            Request { ticket: id, intent, destination: Destination::Pick, name, kind, bytes },
            move |name, bytes| inner.write(Path::new(name), bytes, WriteIntent::Save).map(|_| ()).map_err(|error| error.to_string()),
            move |ticket, outcome| {
                let mut event = CompletedBrowserSave { ticket, displaced: None };
                let answer = match outcome {
                    Outcome::File { name, displaced, .. } => {
                        event.displaced = displaced;
                        Picked::Saved { path: name.into(), file_type: None }
                    }
                    Outcome::Cancelled => Picked::Cancelled,
                    Outcome::Failed(error) => Picked::Failed(match error {
                        Error::IdentityUnknown => "The browser could not verify which file was chosen.".into(),
                        Error::FileChanged => "The document's file changed. Please save again.".into(),
                        Error::Browser(error) => error,
                    }),
                    Outcome::Downloaded(name) => Picked::Downloaded(name),
                };
                if let Some(save) = lock(&saves).iter_mut().find(|save| save.id == ticket) {
                    save.answer = Some(answer);
                }
                // A caller forgetting the picker doesn't undo a write that displaced a file.
                lock(&completed).push(event);
                wake();
            },
        );
        id
    }

    fn can_pick(&self) -> bool {
        self.inner.can_pick()
    }

    fn browser_saves(&self) -> bool {
        true
    }
}
