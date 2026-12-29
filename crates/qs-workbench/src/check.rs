// SPDX-License-Identifier: GPL-3.0-or-later

//! The check after typing, off the frame (P3-35, decided by Justin on 2026-11-09): a thread
//! with its own analysis host mirrors the workbench's (the project, the configuration and each
//! open text) and works out the problems, the symbols and the open file's outline and
//! highlighting, which the frame takes once they arrive. The analysis database is
//! single-threaded (`qc_sema::Db` caches `Rc` syntax trees), so the thread owns a host of its
//! own rather than sharing the workbench's.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread::JoinHandle;

use qc_ide::{AnalysisHost, Config, Symbol};
use qc_project::Loader;
use qc_project::normalize;
use qs_commands::{Command, NoParams, Outcome};

use crate::WorkbenchError;
use crate::commands::HasWorkbench;
use crate::open_files::FileFacts;
use crate::problem::problems;
use crate::{OpenFile, Problem, Workbench};

/// Where the check after an edit from the editor runs (P3-35).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CheckAfterTyping {
    /// On a thread of its own, its results taken by [`Workbench::take_checked`]: the frame
    /// only sets the text. The app's choice.
    #[default]
    OffTheFrame,
    /// In the edit, before it returns: for tests and tools that drive frames by hand.
    OnTheFrame,
}

/// The check after typing, off the frame, when the workbench was made with one (P3-35).
#[derive(Debug, Default)]
pub(crate) struct BackgroundCheck {
    pub(crate) checker: Option<Checker>,
    /// The generation of the last text the checker was sent, whose result is the one to take.
    sent: u64,
    /// The generation of the last result taken from the checker.
    checked: u64,
}

/// What the workbench tells the thread, in the order it happened.
enum Job {
    /// The configuration over the project file changed.
    Config(Config),
    /// The project in this directory was opened.
    Open(PathBuf),
    /// This file's text changed; `generation` is the workbench's count at the change, and
    /// `open` the file open in the editor then.
    Text {
        path: PathBuf,
        text: Vec<u8>,
        generation: u64,
        open: Option<PathBuf>,
    },
}

/// What the thread worked out after the changes up to `generation`.
#[derive(Debug)]
pub(crate) struct Checked {
    /// The workbench's count at the last change taken.
    pub(crate) generation: u64,
    /// Every diagnostic of the project.
    pub(crate) problems: Vec<Problem>,
    /// The project's symbols.
    pub(crate) symbols: Vec<Symbol>,
    /// The file open in the editor and what the analysis says of it, when one was open.
    pub(crate) file: Option<(PathBuf, FileFacts)>,
}

/// The thread and its two channels. Dropping it closes the jobs channel, and the thread ends
/// after the job it is on.
#[derive(Debug)]
pub(crate) struct Checker {
    jobs: Sender<Job>,
    results: Receiver<Checked>,
    /// The jobs sent that the thread is not done with.
    left: Arc<AtomicUsize>,
    _thread: JoinHandle<()>,
}

impl Checker {
    /// Starts the thread, its host reading files through `loader` with `config`.
    pub(crate) fn spawn<L: Loader + Send + 'static>(loader: L, config: Config) -> Self {
        let (jobs, inbox) = channel::<Job>();
        let (outbox, results) = channel::<Checked>();
        let left = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&left);
        let thread = std::thread::spawn(move || {
            run(
                AnalysisHost::new(loader, config),
                &inbox,
                (&outbox, &counted),
            );
        });
        Self {
            jobs,
            results,
            left,
            _thread: thread,
        }
    }

    /// Tells the thread the configuration changed.
    pub(crate) fn config(&self, config: Config) {
        self.send(Job::Config(config));
    }

    /// Tells the thread the project at `root` was opened.
    pub(crate) fn open(&self, root: &Path) {
        self.send(Job::Open(root.to_path_buf()));
    }

    /// Tells the thread `path`'s text changed at `generation`, with `open` the editor's file.
    pub(crate) fn text(&self, path: &Path, text: Vec<u8>, generation: u64, open: Option<&Path>) {
        self.send(Job::Text {
            path: path.to_path_buf(),
            text,
            generation,
            open: open.map(Path::to_path_buf),
        });
    }

    /// Whether the thread is still at a job, or has one waiting.
    pub(crate) fn is_busy(&self) -> bool {
        self.left.load(Ordering::SeqCst) > 0
    }

    fn send(&self, job: Job) {
        self.left.fetch_add(1, Ordering::SeqCst);
        if self.jobs.send(job).is_err() {
            tracing::warn!("the background check has stopped");
        }
    }

    /// The newest result that has arrived, without waiting; `None` when none has.
    pub(crate) fn take(&self) -> Option<Checked> {
        let mut newest = None;
        loop {
            match self.results.try_recv() {
                Ok(checked) => newest = Some(checked),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => return newest,
            }
        }
    }

    /// The next result, waiting for it; `None` when the thread has stopped.
    #[cfg(test)]
    pub(crate) fn wait(&self) -> Option<Checked> {
        self.results.recv().ok()
    }
}

/// The thread: each time a job comes, it takes every job waiting, so a burst of typing is
/// checked once, then sends what the changes left.
fn run<L: Loader>(
    mut host: AnalysisHost<L>,
    inbox: &Receiver<Job>,
    (outbox, left): (&Sender<Checked>, &AtomicUsize),
) {
    let mut generation = 0;
    let mut open: Option<PathBuf> = None;
    while let Ok(first) = inbox.recv() {
        let mut job = Some(first);
        let mut done = 0_usize;
        let mut changed_text = false;
        while let Some(next) = job.take() {
            match next {
                Job::Config(config) => host.set_config(config),
                Job::Open(root) => {
                    if let Err(error) = host.open(&root) {
                        tracing::warn!(%error, "the background check could not open the project");
                    }
                    open = None;
                }
                Job::Text {
                    path,
                    text,
                    generation: at,
                    open: editor,
                } => {
                    if let Err(error) = host.set_overlay(&path, &text) {
                        tracing::debug!(%error, "the background check kept the project as it was");
                    }
                    generation = at;
                    open = editor.map(|path| normalize(&path));
                    changed_text = true;
                }
            }
            done = done.saturating_add(1);
            job = inbox.try_recv().ok();
        }
        if !changed_text {
            left.fetch_sub(done, Ordering::SeqCst);
            continue;
        }
        let file = open
            .as_ref()
            .map(|path| (path.clone(), FileFacts::of(&mut host, path)));
        let checked = Checked {
            generation,
            problems: problems(&mut host),
            symbols: host.workspace_symbols(),
            file,
        };
        let sent = outbox.send(checked);
        left.fetch_sub(done, Ordering::SeqCst);
        if sent.is_err() {
            return;
        }
    }
}

impl<L: Loader> Workbench<L> {
    /// A workbench that checks an edit from the editor as `check` says (P3-35).
    pub fn with_check(loader: L, config: Config, check: CheckAfterTyping) -> Self
    where
        L: Clone + Send + 'static,
    {
        match check {
            CheckAfterTyping::OffTheFrame => Self::checked_in_background(loader, config),
            CheckAfterTyping::OnTheFrame => Self::new(loader, config),
        }
    }

    /// A workbench whose check after typing runs off the frame (P3-35): an edit from the
    /// editor sets the text at once, and the problems, symbols and the open file's outline and
    /// highlighting follow when [`Workbench::take_checked`] finds them worked out on another
    /// thread, which reads files through its own copy of `loader`.
    pub(crate) fn checked_in_background(loader: L, config: Config) -> Self
    where
        L: Clone + Send + 'static,
    {
        let checker = Checker::spawn(loader.clone(), config.clone());
        let mut workbench = Self::new(loader, config);
        workbench.background.checker = Some(checker);
        workbench
    }

    /// Takes the background check's newest result, if one has arrived for the latest edit:
    /// the problems, the symbols and the open file's outline and highlighting it worked out.
    /// Returns whether anything changed. A result for an older edit is dropped, a newer one
    /// being on its way.
    pub fn take_checked(&mut self) -> bool {
        let Some(checked) = self.background.checker.as_ref().and_then(Checker::take) else {
            return false;
        };
        self.apply(checked)
    }

    /// Whether the background check is at work, on a project just opened or an edit, or has a result
    /// of the latest edit that is not taken.
    #[must_use]
    pub fn is_checking(&self) -> bool {
        self.background.checker.as_ref().is_some_and(|checker| {
            checker.is_busy() || self.background.checked != self.background.sent
        })
    }

    /// Waits for the background check to finish the latest edit and takes its result, as
    /// [`Workbench::take_checked`] does; for tests and benchmarks, never the frame. `false`
    /// with no background check.
    #[cfg(test)]
    pub(crate) fn wait_checked(&mut self) -> bool {
        let Some(checker) = &self.background.checker else {
            return false;
        };
        while let Some(checked) = checker.wait() {
            if checked.generation == self.background.sent {
                return self.apply(checked);
            }
        }
        false
    }

    fn apply(&mut self, checked: Checked) -> bool {
        if checked.generation != self.background.sent {
            return false;
        }
        self.background.checked = checked.generation;
        let mut problems = checked.problems;
        self.add_missing_files(&mut problems);
        self.problems = problems;
        self.symbols = checked.symbols;
        // The edit has been checked: the typing has paused long enough to ask the rename.
        self.settle_next_edit();
        if let Some((path, facts)) = checked.file {
            self.open_files.set_facts(&path, facts);
        }
        true
    }

    /// Sends `text`, now the text of `path`, to the background check, when there is one.
    pub(crate) fn check_in_background(&mut self, path: &Path, text: &[u8]) {
        let Some(checker) = &self.background.checker else {
            return;
        };
        self.background.sent = self.open_files.next_generation();
        let open = self.open_files.open.as_ref().map(OpenFile::path);
        checker.text(path, text.to_vec(), self.background.sent, open);
    }
}

/// The id of the command that takes the background check's results (P3-35).
pub const TAKE_CHECKED: &str = "project.take_checked";

/// `project.take_checked`: takes what the background check worked out for the latest edit,
/// if it has finished (P3-35); the window runs it each frame.
pub(crate) struct TakeChecked;

impl<C: HasWorkbench + 'static> Command<C> for TakeChecked {
    const ID: &'static str = TAKE_CHECKED;
    const SUMMARY: &'static str = "Takes the problems, symbols and highlighting the background \
        check worked out for the latest edit, if it has finished; says whether anything changed.";
    type Params = NoParams;
    type Output = bool;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        NoParams {}: NoParams,
    ) -> Result<Outcome<bool, C>, WorkbenchError> {
        Ok(Outcome::outside_history(context.workbench().take_checked()))
    }
}

#[cfg(test)]
mod tests;
