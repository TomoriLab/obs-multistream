//! A picker can outlive a profile change. Each operation owns a read-only snapshot and a
//! cancellation gate shared with the worker. Only an explicit preview acceptance edits a draft.
use crate::editor::Editor;
use obs_multistream_destinations::{
    Config, Preset, Target,
    domain::transfer::{self, TransferError},
};
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};

const OPEN: u8 = 0;
const CANCELLED: u8 = 1;
const COMMITTING: u8 = 2;

struct Ticket {
    epoch: u64,
    serial: u64,
    base: Config,
    state: AtomicU8,
}

#[derive(Clone)]
pub struct Transfer(Arc<Ticket>);

impl Transfer {
    #[must_use]
    pub fn begin(editor: &Editor) -> Option<Self> {
        if editor.pending() || editor.dirty() || editor.snapshot.config.validate().is_err() {
            return None;
        }
        Some(Self(Arc::new(Ticket {
            epoch: editor.snapshot.epoch,
            serial: editor.snapshot.serial,
            base: editor.snapshot.config.clone(),
            state: AtomicU8::new(OPEN),
        })))
    }

    #[must_use]
    pub fn base(&self) -> &Config {
        &self.0.base
    }

    #[must_use]
    pub fn same_request(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    #[must_use]
    pub fn current(&self, editor: &Editor) -> bool {
        self.open() && self.matches_profile(editor)
    }

    /// The picker result must belong to the same clean editor even during final publication.
    #[must_use]
    pub fn matches_profile(&self, editor: &Editor) -> bool {
        self.0.epoch == editor.snapshot.epoch
            && self.0.serial == editor.snapshot.serial
            && self.0.base == editor.snapshot.config
            && !editor.pending()
            && !editor.dirty()
    }

    /// Once the worker claims its single atomic publication, cancellation cannot undo it.
    pub fn cancel(&self) -> bool {
        self.0
            .state
            .compare_exchange(OPEN, CANCELLED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    pub(crate) fn open(&self) -> bool {
        self.0.state.load(Ordering::Acquire) == OPEN
    }

    pub(crate) fn commit(&self) -> bool {
        self.0
            .state
            .compare_exchange(OPEN, COMMITTING, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    pub(crate) fn preview(
        &self,
        bytes: &[u8],
        fresh: impl FnMut() -> Option<String>,
    ) -> Result<Preview, TransferError> {
        Ok(Preview {
            draft: transfer::import(self.base(), bytes, fresh)?,
            request: self.clone(),
        })
    }
}

pub struct Preview {
    request: Transfer,
    draft: Config,
}

impl Preview {
    #[must_use]
    pub fn request(&self) -> &Transfer {
        &self.request
    }

    #[must_use]
    pub fn targets(&self) -> &[Target] {
        self.draft
            .targets
            .get(self.request.base().targets.len()..)
            .unwrap_or_default()
    }

    #[must_use]
    pub fn presets(&self) -> &[Preset] {
        self.draft
            .presets
            .get(self.request.base().presets.len()..)
            .unwrap_or_default()
    }

    #[must_use]
    pub fn plaintext(&self) -> usize {
        self.targets()
            .iter()
            .filter(|target| target.is_plaintext())
            .count()
    }

    /// New targets receive editing focus, never a checked start selection.
    #[must_use]
    pub fn append(self, editor: &mut Editor) -> bool {
        if !self.request.current(editor) || !self.request.commit() {
            return false;
        }
        if let Some(first) = self.targets().first() {
            editor.selected = Some(first.id.clone());
        }
        for target in self.targets() {
            editor.checked.remove(&target.id);
        }
        editor.draft = self.draft;
        true
    }
}
