use crate::{app::App, vcs};
use anyhow::{Context, Result, ensure};
use std::{
    cell::Cell,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::SystemTime,
};

pub struct FileView {
    pub title: String,
    pub lines: Vec<String>,
    pub line: usize,
    pub(crate) program: Option<Program>,
}

// Keep the exact task path that was shown to the user, even if the board
// changes while the confirmation is open.
pub(crate) struct Program {
    root: PathBuf,
    file: PathBuf,
    size: u64,
    modified: SystemTime,
    pub(crate) scroll_max: Cell<usize>,
}

impl Program {
    fn new(root: PathBuf, file: PathBuf) -> Result<Self> {
        use std::path::{Component, Prefix};
        let Some(Component::Prefix(prefix)) = file.components().next() else {
            anyhow::bail!("Choose a local Windows program");
        };
        ensure!(
            matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
                && file.canonicalize()? == file,
            "Choose a local Windows program"
        );
        let metadata = file.metadata()?;
        Ok(Self {
            root,
            file,
            size: metadata.len(),
            modified: metadata.modified()?,
            scroll_max: Cell::new(0),
        })
    }
    pub(crate) fn name(&self) -> &str {
        self.file
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("Program")
    }

    fn check(&self) -> Result<()> {
        let root = self.root.canonicalize()?;
        let rel = self
            .file
            .strip_prefix(&self.root)?
            .to_str()
            .context("Invalid program path")?;
        let checked = vcs::safe_child(&root, rel)?;
        let metadata = checked.metadata()?;
        ensure!(
            root == self.root
                && checked.canonicalize()? == self.file
                && metadata.is_file()
                && metadata.len() == self.size
                && metadata.modified()? == self.modified,
            "Program changed. Ctrl+click the link again."
        );
        Ok(())
    }

    pub(crate) fn run(&self) -> Result<()> {
        self.check()?;
        ensure!(
            cfg!(windows) && extension(&self.file, "exe"),
            "Unsupported executable"
        );
        let mut cmd = Command::new(&self.file);
        cmd.current_dir(self.file.parent().context("Missing program folder")?);
        launch(cmd).context("Could not start the program")
    }

    pub(crate) fn reveal(&self) -> Result<()> {
        self.check()?;
        reveal(&self.file)
    }
}

fn extension(path: &Path, ext: &str) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case(ext))
}

// Only hand known display formats to file associations. Unknown binaries,
// scripts and programs must never fall through to a general-purpose opener.
pub(crate) fn viewer_extension(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?;
    [
        "html", "htm", "xhtml", "pdf", "png", "apng", "jpg", "jpeg", "jfif", "gif", "webp", "svg",
        "svgz", "avif", "bmp", "ico", "tif", "tiff", "heic", "heif",
    ]
    .into_iter()
    .find(|s| ext.eq_ignore_ascii_case(s))
}

fn display_path(path: &Path) -> String {
    let s = path.to_string_lossy();
    s.strip_prefix(r"\\?\").unwrap_or(&s).to_owned()
}

fn launch(mut cmd: Command) -> Result<()> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn reveal(file: &Path) -> Result<()> {
    #[cfg(windows)]
    let cmd = {
        let windows = std::env::var_os("SystemRoot").context("Windows folder not found")?;
        let mut cmd = Command::new(PathBuf::from(windows).join("explorer.exe"));
        cmd.arg("/select,").arg(display_path(file));
        cmd
    };
    #[cfg(not(windows))]
    let cmd = {
        let mut cmd = Command::new("xdg-open");
        cmd.arg(file.parent().context("Missing file folder")?);
        cmd
    };
    launch(cmd).context("Could not open the file folder")
}

impl FileView {
    pub fn step(&mut self, delta: isize) {
        let last = self.program.as_ref().map_or_else(
            || self.lines.len().saturating_sub(1),
            |p| p.scroll_max.get(),
        );
        self.line = self.line.saturating_add_signed(delta).min(last);
    }

    // Resolve only on click. Prefer this task's edits over the base checkout.
    pub(crate) fn open_source(
        app: &mut App,
        path: &Path,
        line: usize,
        open: impl FnOnce(&std::ffi::OsStr) -> Result<()>,
    ) -> Result<()> {
        let task = app
            .b
            .task()
            .map(|task| app.ws.task_dir(&task.uid).join("work"));
        let (root, file) = task
            .into_iter()
            .chain([app.ws.root.clone()])
            .find_map(|root| child(&root, path))
            .context("File not found in this task or workspace")?;
        if viewer_extension(&file).is_some() {
            return open(file.as_os_str());
        }
        let exe = extension(&file, "exe");
        let archive = ["zip", "gz", "tgz", "tar", "xz", "7z", "bz2", "zst"]
            .iter()
            .any(|ext| extension(&file, ext));
        app.dirty = true;
        if exe || archive {
            #[cfg(any(test, feature = "fixtures"))]
            ensure!(
                !app.ws.is_fixture(),
                "Opening local builds is disabled in tests"
            );
            if archive || !cfg!(windows) {
                return reveal(&file);
            }
            app.file_view = Some(Self {
                title: display_path(&file),
                lines: Vec::new(),
                line: 0,
                program: Some(Program::new(root, file)?),
            });
        } else {
            app.file_view = Some(Self::read(&file, path.display().to_string(), line)?);
        }
        Ok(())
    }

    pub fn read(file: &Path, title: String, line: usize) -> Result<Self> {
        ensure!(file.is_file() && !vcs::linked(file), "File unavailable");
        const LIMIT: u64 = 2 * 1024 * 1024;
        let mut data = Vec::new();
        File::open(file)?.take(LIMIT + 1).read_to_end(&mut data)?;
        ensure!(
            data.len() <= LIMIT as usize,
            "Preview supports files up to 2 MiB"
        );
        ensure!(!data.contains(&0), "Binary file has no text preview");
        let text = String::from_utf8(data).context("Preview requires UTF-8 text")?;
        let lines = text.lines().map(String::from).collect::<Vec<_>>();
        let line = line.saturating_sub(1).min(lines.len().saturating_sub(1));
        Ok(Self {
            title,
            lines,
            line,
            program: None,
        })
    }
}

fn child(root: &Path, path: &Path) -> Option<(PathBuf, PathBuf)> {
    let root = root.canonicalize().ok()?;
    let rel = if path.is_absolute() {
        let s = path.to_str()?;
        if s.starts_with("\\\\") || s.starts_with("//") {
            return None;
        }
        let full = path.canonicalize().ok()?;
        full.strip_prefix(&root).ok()?.to_owned()
    } else {
        path.strip_prefix(".").unwrap_or(path).to_owned()
    };
    let rel = rel.to_str()?;
    if rel.contains(':')
        || rel
            .split(['/', '\\'])
            .any(|s| s == ".git" || s == ".cdesk-rust")
    {
        return None;
    }
    let file = vcs::safe_child(&root, rel).ok()?;
    (file.is_file() && file.canonicalize().ok()?.starts_with(&root)).then_some((root, file))
}
