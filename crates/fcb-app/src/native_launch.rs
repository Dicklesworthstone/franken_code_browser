#![forbid(unsafe_code)]

//! Binary-only native application handoff. The reusable `fcb_app::run` service
//! remains headless; only an explicit GUI invocation may inspect installations
//! or start Launch Services. No shell, repository executable, PATH lookup,
//! default application, or implicit stdin is involved.

use std::{ffi::{OsStr, OsString}, path::{Path, PathBuf}};
use fcb_app::args::{self, Command, MAX_ARGUMENTS, MAX_ARGUMENT_BYTES, MAX_SINGLE_ARGUMENT};

const PROJECT_MARKER: &str = "Contents/Resources/fcb-launch-project-v1";
const FILE_MARKER: &str = "Contents/Resources/fcb-launch-file-v1";
const LINE_MARKER: &str = "Contents/Resources/fcb-launch-line-v1";
const OFFSET_MARKER: &str = "Contents/Resources/fcb-launch-offset-v1";
const COLUMN_MARKER: &str = "Contents/Resources/fcb-launch-column-v1";
const RELATIVE_FILE_MARKER: &str = "Contents/Resources/fcb-launch-relative-file-v1";
const PICKER_MARKER: &str = "Contents/Resources/fcb-launch-picker-v1";
const DOCUMENT_MARKER: &str = "Contents/Resources/fcb-launch-document-v1";
const NATIVE_EXECUTABLE: &str = "Contents/MacOS/FrankenCodeBrowser";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Failure {
    Options, Path, Source, File, Line, Special, Symlink, Bundle, MissingBundle,
    Column, Offset, RootGrant, OutsideRoot, ScopedBundle, DocumentPath, Canceled, Spawn,
}
impl Failure {
    fn code(self) -> &'static str {
        match self {
            Self::Options => "CLI_NATIVE_LAUNCH_OPTIONS",
            Self::Path => "CLI_NATIVE_LAUNCH_PATH",
            Self::Source => "CLI_SOURCE_IO",
            Self::File => "CLI_NATIVE_FILE_OPEN_UNAVAILABLE",
            Self::Line => "CLI_NATIVE_LINE_OPEN_UNAVAILABLE",
            Self::Offset => "CLI_NATIVE_OFFSET_OPEN_UNAVAILABLE",
            Self::Column => "CLI_NATIVE_COLUMN_OPEN_UNAVAILABLE",
            Self::Special => "CLI_SPECIAL_OBJECT_REFUSED",
            Self::Symlink => "CLI_SYMLINK_REFUSED",
            Self::Bundle => "CLI_NATIVE_APP_INVALID",
            Self::MissingBundle => "CLI_NATIVE_APP_NOT_FOUND",
            Self::OutsideRoot => "CLI_NATIVE_FILE_OUTSIDE_ROOT",
            Self::ScopedBundle => "CLI_NATIVE_SCOPED_FILE_UNAVAILABLE",
            Self::RootGrant => "CLI_NATIVE_ROOT_GRANT_REQUIRED",
            Self::DocumentPath => "CLI_NATIVE_DOCUMENT_PATH",
            Self::Canceled => "CLI_CANCELED",
            Self::Spawn => "CLI_NATIVE_LAUNCH_IO",
        }
    }
    fn message(self) -> &'static str {
        match self {
            Self::Options => "GUI launch accepts a project directory or regular file, with --root DIR and either --offset N or --line N [--column M] on open FILE; use read or open --json for other reader options.",
            Self::Path => "Native launch needs a bounded, NUL-free UTF-8 source path and an absolute .app bundle path.",
            Self::Source => "The selected source or its parent directory could not be inspected.",
            Self::File => "This app does not support native file startup. Rebuild it with scripts/build_macos_app.sh, or use fcb read FILE.",
            Self::Offset => "This app cannot open an original byte offset. Use a current direct-download build or fcb read FILE --offset N.",
            Self::Column => "This app cannot open a file at a requested column. Use a current direct-download build or fcb read FILE --line N --column M.",
            Self::Line => "This app does not support native line startup. Rebuild it with scripts/build_macos_app.sh, or use fcb read FILE --line N.",
            Self::Special => "Native opening accepts directories or regular files, never devices, pipes or sockets.",
            Self::Symlink => "The selected final source or project component is a symbolic link.",
            Self::Bundle => "The selected app lacks a valid launcher contract or executable. Rebuild it with scripts/build_macos_app.sh.",
            Self::MissingBundle => "Install a current FrankenCodeBrowser.app, or set FCB_APP_BUNDLE to its absolute .app path.",
            Self::DocumentPath => "Native document opening needs a local UTF-8 path without control characters.",
            Self::OutsideRoot => "The selected file must be inside the explicitly selected project directory.",
            Self::ScopedBundle => "This app cannot open the selected file with an explicit project root. Use a current direct-download build.",
            Self::RootGrant => "This sandboxed build needs its native folder picker. Launch without a project argument and grant access there.",
            Self::Canceled => "Canceled before launch; no native launch was submitted.",
            Self::Spawn => "The fixed macOS launch helper could not be started; no launch was submitted.",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BundleMode { ProjectArgument, ProjectAndFileArgument, ProjectFileAndLineArgument, ProjectRelativeFileArgument { columns: bool, offsets: bool }, NativePicker, NativeDocuments }

#[derive(Clone, Debug, Eq, PartialEq)]
struct LaunchRequest { path: Option<PathBuf>, root: Option<PathBuf>, line: Option<u64>, column: Option<u64>, offset: Option<u64> }

/// None means the existing headless parser/service owns the request, including
/// all malformed requests and machine-readable output. Never reinterpret them.
fn request(arguments: &[OsString]) -> Option<Result<LaunchRequest, Failure>> {
    // Keep the human-only location option out of the general machine parser.
    // Apply the same admission bounds before allocating the filtered argv, and
    // leave every malformed/JSON request to its existing headless service.
    if arguments.len() > MAX_ARGUMENTS || args::json_requested(arguments) { return None; }
    let mut total = 0usize;
    for argument in arguments {
        if argument.len() > MAX_SINGLE_ARGUMENT { return None; }
        total = total.checked_add(argument.len())?;
        if total > MAX_ARGUMENT_BYTES { return None; }
    }
    let mut filtered = Vec::with_capacity(arguments.len());
    let mut line = None;
    let mut column = None;
    let mut offset = None;
    let mut root = None;
    let mut positional_only = false;
    let mut cursor = 0;
    while cursor < arguments.len() {
        let argument = &arguments[cursor]; cursor += 1;
        if !positional_only && argument == "--" { positional_only = true; }
        let open_option = !positional_only && arguments.first().is_some_and(|a| a == "open");
        if open_option && argument == "--root" {
            let value = arguments.get(cursor)?;
            if root.is_some() || value.is_empty() || value.as_encoded_bytes().starts_with(b"-") { return None; }
            root = Some(PathBuf::from(value)); cursor += 1;
        } else if open_option && argument == "--offset" {
            if offset.is_some() { return None; }
            offset = Some(args::decimal(arguments.get(cursor)?.to_str()?).ok()?);
            cursor += 1;
        } else if open_option && (argument == "--line" || argument == "--column") {
            let field = if argument == "--line" { &mut line } else { &mut column };
            if field.is_some() { return None; }
            let value = args::decimal(arguments.get(cursor)?.to_str()?).ok()?;
            if value == 0 { return None; }
            *field = Some(value); cursor += 1;
        } else {
            filtered.push(argument.clone());
        }
    }
    if (column.is_some() && line.is_none()) || (offset.is_some() && line.is_some()) { return None; }
    let parsed = args::parse(&filtered).ok()?;
    if parsed.json || !matches!(parsed.command, Command::Launch | Command::Open) { return None; }
    // The general reader parser also accepts options on `open`. They cannot be
    // silently ignored by the GUI, even when their values equal reader defaults.
    let start = usize::from(parsed.command == Command::Open);
    let mut positional_only = false;
    for argument in &filtered[start..] {
        if !positional_only && argument == "--" { positional_only = true; continue; }
        if !positional_only && argument.as_encoded_bytes().first() == Some(&b'-') {
            return Some(Err(Failure::Options));
        }
    }
    Some(Ok(LaunchRequest { path: parsed.file, root, line, column, offset }))
}

fn bounded_path(path: &Path) -> bool {
    let bytes = path.as_os_str().as_encoded_bytes();
    !bytes.is_empty() && bytes.len() <= MAX_SINGLE_ARGUMENT && !bytes.contains(&0)
}

fn project_path(path: &Path, cwd: &Path) -> Result<PathBuf, Failure> {
    let result = if path.is_absolute() { path.to_owned() } else { cwd.join(path) };
    if !result.is_absolute() || !bounded_path(&result) || result.to_str().is_none() {
        return Err(Failure::Path);
    }
    // Do not lexically collapse `..` across a symlink or replace native bytes
    // with lossy display text. The native source host still admits the root.
    Ok(result)
}

fn bundle_path(path: &Path) -> bool {
    path.is_absolute() && bounded_path(path) && path.extension().is_some_and(|ext| ext == "app")
}

fn bundled_application(executable: &Path) -> Option<&Path> {
    let macos = executable.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    (macos.file_name()? == "MacOS" && contents.file_name()? == "Contents" && bundle_path(app))
        .then_some(app)
}

/// An explicit override is authoritative: never launch a different installation
/// when it is invalid. A CLI inside an app similarly belongs to that app.
fn choose_bundle(
    explicit: Option<&Path>, executable: Option<&Path>, home: Option<&Path>,
    mut inspect: impl FnMut(&Path) -> Result<BundleMode, Failure>,
) -> Result<(PathBuf, BundleMode), Failure> {
    if let Some(path) = explicit.or_else(|| executable.and_then(bundled_application)) {
        if !bundle_path(path) { return Err(Failure::Path); }
        return inspect(path).map(|mode| (path.to_owned(), mode));
    }
    if let Some(home) = home.filter(|home| home.is_absolute() && bounded_path(home)) {
        let path = home.join("Applications/FrankenCodeBrowser.app");
        if bundle_path(&path) {
            match inspect(&path) {
                Ok(mode) => return Ok((path, mode)),
                Err(Failure::MissingBundle) => {},
                Err(error) => return Err(error),
            }
        }
    }
    let path = PathBuf::from("/Applications/FrankenCodeBrowser.app");
    inspect(&path).map(|mode| (path, mode))
}

fn marker_mode(project: bool, picker: bool, file: bool, line: bool, document: bool, relative_file: bool, columns: bool, offsets: bool) -> Result<BundleMode, Failure> {
    if (columns || offsets) && !relative_file { return Err(Failure::Bundle); }
    if relative_file {
        return if project && file && line && !picker && !document { Ok(BundleMode::ProjectRelativeFileArgument { columns, offsets }) }
            else { Err(Failure::Bundle) };
    }
    match (project, picker, file, line, document) {
        (true, false, false, false, false) => Ok(BundleMode::ProjectArgument),
        (true, false, true, false, false) => Ok(BundleMode::ProjectAndFileArgument),
        (true, false, true, true, false) => Ok(BundleMode::ProjectFileAndLineArgument),
        (false, true, false, false, false) => Ok(BundleMode::NativePicker),
        (false, true, false, false, true) => Ok(BundleMode::NativeDocuments),
        _ => Err(Failure::Bundle),
    }
}

/// Explicit `--root` promises both project membership and a scoped file open.
fn admit_project_root(mode: BundleMode) -> Result<(), Failure> {
    match mode {
        BundleMode::ProjectRelativeFileArgument { .. } => Ok(()),
        BundleMode::NativePicker | BundleMode::NativeDocuments => Err(Failure::RootGrant),
        _ => Err(Failure::ScopedBundle),
    }
}

/// Give Launch Services one document URL. A sandboxed receiver obtains only
/// the selected item through application(_:open:), never a plaintext root
/// override. Reusing the active window is safe because this is an open event.
fn document_arguments(bundle: &Path, path: &Path) -> Result<Vec<OsString>, Failure> {
    if !bundle_path(bundle) { return Err(Failure::Path); }
    let text = path.to_str().ok_or(Failure::DocumentPath)?;
    if !path.is_absolute() || !bounded_path(path) || text.bytes().any(|b| b < 32 || b == 127) {
        return Err(Failure::DocumentPath);
    }
    // The native URL boundary rejects dot components. Resolve '..' through
    // the filesystem (which may include symlink ancestors), never by popping
    // a lexical component. Preserve the inspected final filename.
    let path = if path.components().any(|part| part == std::path::Component::ParentDir) {
        match (path.parent(), path.file_name()) {
            (Some(parent), Some(name)) => std::fs::canonicalize(parent).map_err(|_| Failure::Source)?.join(name),
            _ => std::fs::canonicalize(path).map_err(|_| Failure::Source)?,
        }
    } else {
        path.components().collect::<PathBuf>()
    };
    let text = path.to_str().ok_or(Failure::DocumentPath)?;
    if !bounded_path(&path) || text.bytes().any(|b| b < 32 || b == 127) {
        return Err(Failure::DocumentPath);
    }
    Ok(vec!["-a".into(), bundle.as_os_str().to_owned(), path.into_os_string()])
}

fn open_arguments(bundle: &Path, mode: BundleMode, root: Option<&Path>)
    -> Result<Vec<OsString>, Failure>
{
    if !bundle_path(bundle) { return Err(Failure::Path); }
    let mut arguments = Vec::with_capacity(6);
    if let Some(root) = root {
        if mode == BundleMode::NativeDocuments { return document_arguments(bundle, root); }
        if mode == BundleMode::NativePicker { return Err(Failure::RootGrant); }
        // Existing instances do not receive argv again. Each explicit project
        // gets its own native process rather than silently opening the old root.
        arguments.push("-n".into());
    }
    arguments.push("-a".into()); arguments.push(bundle.as_os_str().to_owned());
    if let Some(root) = root {
        // All native readers must receive the same component-normal root,
        // including for a directory launch from the current working directory.
        arguments.push("--args".into()); arguments.push("-fcb.root".into());
        arguments.push(reader_root(root)?.into_os_string());
    }
    Ok(arguments)
}

/// The native range reader requires a component-normal root. Keep native
/// spelling when removing "." and redundant slashes. A ".." after a symlink
/// must use the filesystem's parent, not the lexical parent of the link.
fn reader_root(root: &Path) -> Result<PathBuf, Failure> {
    if !root.is_absolute() || !bounded_path(root) { return Err(Failure::Path); }
    let root = if root.components().any(|part| part == std::path::Component::ParentDir) {
        std::fs::canonicalize(root).map_err(|_| Failure::Source)?
    } else {
        root.components().collect::<PathBuf>()
    };
    if !bounded_path(&root) || root.to_str().is_none() { return Err(Failure::Path); }
    Ok(root)
}

/// A filename request opens only its immediate parent as the metadata project.
fn file_target(path: &Path) -> Result<(PathBuf, OsString), Failure> {
    if !path.is_absolute() || !bounded_path(path) || path.to_str().is_none() {
        return Err(Failure::Path);
    }
    let root = reader_root(path.parent().ok_or(Failure::Path)?)?;
    let name = path.file_name().ok_or(Failure::Path)?;
    Ok((root, name.to_owned()))
}

/// Both operands are resolved independently relative to the invoking directory.
fn scoped_file_target(file: &Path, root: &Path) -> Result<(PathBuf, OsString), Failure> {
    let (parent, name) = file_target(file)?;
    let info = std::fs::symlink_metadata(root).map_err(|_| Failure::Source)?;
    if info.file_type().is_symlink() { return Err(Failure::Symlink); }
    if !info.is_dir() { return Err(Failure::Options); }
    // Compare resolved directories by components. In particular, neither an
    // escaped symlink nor a common string prefix is directory membership.
    let root = std::fs::canonicalize(root).map_err(|_| Failure::Source)?;
    let parent = std::fs::canonicalize(parent).map_err(|_| Failure::Source)?;
    let directory = parent.strip_prefix(&root).map_err(|_| Failure::OutsideRoot)?;
    let relative = directory.join(name);
    if !bounded_path(&root.join(&relative)) || root.to_str().is_none()
        || relative.components().count() > 256 { return Err(Failure::Path); }
    Ok((root, relative.into_os_string()))
}

/// Hex keeps native punctuation and control bytes out of the argv syntax.
fn relative_path_hex(name: &OsStr) -> Result<String, Failure> {
    let text = name.to_str().ok_or(Failure::Path)?;
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_SINGLE_ARGUMENT || bytes.contains(&0)
        || bytes.split(|byte| *byte == b'/').any(|part| part.is_empty() || part == b"." || part == b"..") {
        return Err(Failure::Path);
    }
    let mut hex = String::new();
    hex.try_reserve_exact(bytes.len() * 2).map_err(|_| Failure::Path)?;
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    for &byte in bytes {
        hex.push(char::from(DIGITS[usize::from(byte >> 4)]));
        hex.push(char::from(DIGITS[usize::from(byte & 15)]));
    }
    Ok(hex)
}

fn open_file_arguments(bundle: &Path, mode: BundleMode, root: &Path, name: &OsStr, observed_bytes: u64, line: Option<u64>, column: Option<u64>, offset: Option<u64>)
    -> Result<Vec<OsString>, Failure>
{
    if offset.is_some() {
        if line.is_some() || column.is_some() { return Err(Failure::Options); }
        if !matches!(mode, BundleMode::ProjectRelativeFileArgument { offsets: true, .. }) {
            return Err(Failure::Offset);
        }
    }
    if let Some(column) = column {
        if column == 0 || line.is_none() { return Err(Failure::Options); }
        if !matches!(mode, BundleMode::ProjectRelativeFileArgument { columns: true, .. }) {
            return Err(Failure::Column);
        }
    }
    if mode == BundleMode::NativeDocuments {
        if line.is_some() { return Err(Failure::Line); }
        if Path::new(name).file_name() != Some(name) { return Err(Failure::Path); }
        return document_arguments(bundle, &root.join(name));
    }
    let mut arguments = open_arguments(bundle, mode, Some(root))?;
    // Project-only older bundles must not silently discard the filename.
    if !matches!(mode, BundleMode::ProjectAndFileArgument | BundleMode::ProjectFileAndLineArgument | BundleMode::ProjectRelativeFileArgument { .. }) {
        return Err(Failure::File);
    }
    let nested = name.as_encoded_bytes().contains(&b'/');
    if nested && !matches!(mode, BundleMode::ProjectRelativeFileArgument { .. }) { return Err(Failure::ScopedBundle); }
    let flag = if nested { "-fcb.relative-file-hex" } else { "-fcb.file-hex" };
    arguments.push(flag.into());
    arguments.push(relative_path_hex(name)?.into());
    // Advisory metadata from the regular-file inspection. The native reader
    // verifies its own opened object, size and identity. Document events
    // carry no arguments and have their own sandboxed admission path above.
    arguments.push("-fcb.file-bytes".into());
    arguments.push(observed_bytes.to_string().into());
    if let Some(line) = line {
        if line == 0 { return Err(Failure::Options); }
        if !matches!(mode, BundleMode::ProjectFileAndLineArgument | BundleMode::ProjectRelativeFileArgument { .. }) { return Err(Failure::Line); }
        arguments.push("-fcb.line".into());
        arguments.push(line.to_string().into());
    }
    if let Some(column) = column {
        arguments.push("-fcb.column".into());
        arguments.push(column.to_string().into());
    }
    if let Some(offset) = offset {
        arguments.push("-fcb.offset".into());
        arguments.push(offset.to_string().into());
    }
    Ok(arguments)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Handoff { Accepted, Rejected, CanceledAfterSubmission, TimedOut, LostStatus }

/// Model the launch helper, NOT native readiness. Once submitted, cancellation
/// or timeout is an uncertain effect, never a claim that the app was rolled back.
fn await_handoff(
    mut poll: impl FnMut() -> Result<Option<bool>, ()>,
    mut canceled: impl FnMut() -> bool, mut expired: impl FnMut() -> bool,
    mut pause: impl FnMut(),
) -> Handoff {
    loop {
        match poll() {
            Ok(Some(true)) => return Handoff::Accepted,
            Ok(Some(false)) => return Handoff::Rejected,
            Err(()) => return Handoff::LostStatus,
            Ok(None) => {},
        }
        if canceled() { return Handoff::CanceledAfterSubmission; }
        if expired() { return Handoff::TimedOut; }
        pause();
    }
}

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use std::{fs, io::Write, os::unix::fs::PermissionsExt,
        process::{Command as Process, Stdio}, time::{Duration, Instant}};

    fn inspect_bundle(path: &Path) -> Result<BundleMode, Failure> {
        let metadata = fs::symlink_metadata(path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound { Failure::MissingBundle } else { Failure::Bundle }
        })?;
        if !metadata.is_dir() { return Err(Failure::Bundle); }
        let executable = fs::symlink_metadata(path.join(NATIVE_EXECUTABLE)).map_err(|_| Failure::Bundle)?;
        if !executable.is_file() || executable.permissions().mode() & 0o111 == 0 { return Err(Failure::Bundle); }
        // Zero-byte regular marker files are inspected, never opened. A replaced
        // marker cannot trick the launcher into blocking on a FIFO or reading a
        // source-sized file. This is a compatibility contract, not code signing.
        let marker = |name: &str| fs::symlink_metadata(path.join(name))
            .is_ok_and(|entry| entry.is_file() && entry.len() == 0);
        marker_mode(marker(PROJECT_MARKER), marker(PICKER_MARKER), marker(FILE_MARKER), marker(LINE_MARKER), marker(DOCUMENT_MARKER), marker(RELATIVE_FILE_MARKER), marker(COLUMN_MARKER), marker(OFFSET_MARKER))
    }

    fn prepare(request: &LaunchRequest) -> Result<Vec<OsString>, Failure> {
        let absolute = |path: &Path| {
            let cwd = if path.is_absolute() { PathBuf::from("/") }
                else { std::env::current_dir().map_err(|_| Failure::Source)? };
            project_path(path, &cwd)
        };
        let target = request.path.as_deref().map(|path| {
            let path = absolute(path)?;
            let metadata = fs::symlink_metadata(&path).map_err(|_| Failure::Source)?;
            if metadata.file_type().is_symlink() { return Err(Failure::Symlink); }
            if metadata.is_file() {
                // Inspect the original final parent before resolving "..".
                let parent = fs::symlink_metadata(path.parent().ok_or(Failure::Path)?)
                    .map_err(|_| Failure::Source)?;
                if parent.file_type().is_symlink() { return Err(Failure::Symlink); }
                if !parent.is_dir() { return Err(Failure::Source); }
                let (root, name) = match request.root.as_deref() {
                    Some(project) => scoped_file_target(&path, &absolute(project)?)?,
                    None => file_target(&path)?,
                };
                return Ok((root, Some((name, metadata.len()))));
            }
            if !metadata.is_dir() { return Err(Failure::Special); }
            if request.line.is_some() || request.offset.is_some() || request.root.is_some() { return Err(Failure::Options); }
            Ok((path, None))
        }).transpose()?;
        let explicit = std::env::var_os("FCB_APP_BUNDLE").map(PathBuf::from);
        let executable = std::env::current_exe().ok();
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let (bundle, mode) = choose_bundle(explicit.as_deref(), executable.as_deref(), home.as_deref(), inspect_bundle)?;
        if request.root.is_some() { admit_project_root(mode)?; }
        match target {
            Some((root, Some((name, bytes)))) => open_file_arguments(&bundle, mode, &root, &name, bytes, request.line, request.column, request.offset),
            Some((root, None)) => open_arguments(&bundle, mode, Some(&root)),
            None => open_arguments(&bundle, mode, None),
        }
    }

    pub(crate) fn run(arguments: &[OsString], stdout: &mut impl Write, stderr: &mut impl Write,
        mut canceled: impl FnMut() -> bool) -> Option<u8>
    {
        let selected = request(arguments)?;
        let ready = selected.and_then(|request| {
            if canceled() { return Err(Failure::Canceled); }
            let argv = prepare(&request)?;
            if canceled() { return Err(Failure::Canceled); }
            Process::new("/usr/bin/open").args(argv)
                .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
                .spawn().map_err(|_| Failure::Spawn)
        });
        let mut child = match ready {
            Ok(child) => child,
            Err(error) => {
                let _ = writeln!(stderr, "{}: {}", error.code(), error.message());
                return Some(if error == Failure::Canceled { fcb_app::EXIT_CANCELED } else { fcb_app::EXIT_ERROR });
            }
        };
        let started = Instant::now();
        let outcome = await_handoff(
            || child.try_wait().map(|status| status.map(|status| status.success())).map_err(|_| ()),
            &mut canceled, || started.elapsed() >= Duration::from_secs(5),
            || std::thread::sleep(Duration::from_millis(10)),
        );
        if !matches!(outcome, Handoff::Accepted | Handoff::Rejected) {
            // Reap only our /usr/bin/open helper, never the GUI it may already
            // have launched. Keeping that distinction is essential on timeout.
            let _ = child.kill();
            let _ = child.wait();
        }
        if outcome == Handoff::Accepted {
            // Do not turn a late cancellation or a broken receipt pipe into a
            // false no-launch claim. Submission is not successful project load.
            let delivered = stdout.write_all(b"CLI_NATIVE_LAUNCH_SUBMITTED: macOS accepted the app launch; project loading and errors are reported in the native window.\n")
                .and_then(|_| stdout.flush());
            if delivered.is_err() {
                let _ = stderr.write_all(b"CLI_OUTPUT_INTERRUPTED: native launch was submitted; its receipt was not delivered.\n");
                return Some(fcb_app::EXIT_ERROR);
            }
            return Some(fcb_app::EXIT_OK);
        }
        let (code, exit) = match outcome {
            Handoff::Rejected => ("CLI_NATIVE_LAUNCH_REJECTED", fcb_app::EXIT_ERROR),
            Handoff::CanceledAfterSubmission => ("CLI_NATIVE_LAUNCH_CANCELED", fcb_app::EXIT_CANCELED),
            Handoff::TimedOut => ("CLI_NATIVE_LAUNCH_TIMEOUT", fcb_app::EXIT_PARTIAL),
            _ => ("CLI_NATIVE_LAUNCH_UNCERTAIN", fcb_app::EXIT_PARTIAL),
        };
        let _ = writeln!(stderr, "{code}: launch was submitted but not confirmed; the native app may already be open. Check before retrying.");
        Some(exit)
    }
}
#[cfg(target_os = "macos")]
pub(crate) use native::run;

#[cfg(test)]
mod tests {
    use super::*;
    fn args(values: &[&str]) -> Vec<OsString> { values.iter().map(OsString::from).collect() }
    fn launch(path: Option<&str>, line: Option<u64>) -> Option<Result<LaunchRequest, Failure>> {
        Some(Ok(LaunchRequest { path: path.map(PathBuf::from), root: None, line, column: None, offset: None }))
    }
    #[test]
    fn headless_and_invalid_requests_never_enter_native_launch() {
        for values in [&["--json"][..], &["capabilities"], &["doctor"], &["--help"],
            &["read", "source.rs"], &["open", "source.rs", "--json"],
            &["search", "source.rs", "--text", "needle"], &["desk", "--stdio"],
            &["open"], &["open", "a", "b"], &["open", "root", "--unknown"]] {
            assert_eq!(request(&args(values)), None, "{values:?}");
        }
    }
    #[test]
    fn native_requests_preserve_explicit_scope() {
        assert_eq!(request(&[]), launch(None, None));
        assert_eq!(request(&args(&["project"])), launch(Some("project"), None));
        assert_eq!(request(&args(&["open", "project"])), launch(Some("project"), None));
        assert_eq!(request(&args(&["--", "-project"])), launch(Some("-project"), None));
        assert_eq!(request(&args(&["open", "--", "--json"])), launch(Some("--json"), None));
    }
    #[test]
    fn reader_options_are_not_silently_discarded() {
        for values in [&["open", "root", "--bytes", "65536"][..],
            &["open", "--stdin"],
            &["open", "root", "--encoding", "auto"]] {
            assert_eq!(request(&args(values)), Some(Err(Failure::Options)), "{values:?}");
        }
    }
    #[test]
    fn native_offset_opens_original_bytes_without_losing_precision() {
        let offset = 9_007_199_254_740_993u64;
        for number in [0, offset] {
            let value = number.to_string();
            let parsed = request(&args(&["open", "--offset", &value, "--", "-example.bin"])).unwrap().unwrap();
            assert_eq!((parsed.path, parsed.offset), (Some(PathBuf::from("-example.bin")), Some(number)));
        }
        for argv in [&["open", "example.bin", "--offset", "1", "--line", "2"][..],
            &["open", "example.bin", "--column", "1", "--offset", "0"],
            &["open", "example.bin", "--offset", "01"], &["open", "example.bin", "--offset", "0", "--offset", "2"],
            &["open", "example.bin", "--offset", "0", "--json"], &["read", "example.bin", "--offset", "0"]] {
            assert_eq!(request(&args(argv)), None, "{argv:?}");
        }
        let mode = marker_mode(true, false, true, true, false, true, true, true).unwrap();
        let launch = |mode| open_file_arguments(Path::new("/App.app"), mode, Path::new("/repo"),
            OsStr::new("sub/data.bin"), offset + 1, None, None, Some(offset));
        let arguments = launch(mode).unwrap();
        assert_eq!(&arguments[arguments.len() - 2..], &args(&["-fcb.offset", "9007199254740993"]));
        for older in [BundleMode::NativeDocuments, BundleMode::ProjectRelativeFileArgument { columns: true, offsets: false }] {
            assert_eq!(launch(older), Err(Failure::Offset));
        }
        assert_eq!(marker_mode(false, true, false, false, true, false, false, true), Err(Failure::Bundle));
    }
    #[test]
    fn native_line_requests_are_exact_bounded_and_leave_machine_output_headless() {
        for values in [&["open", "main.rs", "--line", "120"][..],
            &["open", "--line", "120", "main.rs"]] {
            assert_eq!(request(&args(values)), launch(Some("main.rs"), Some(120)));
        }
        assert_eq!(request(&args(&["open", "--line", "18446744073709551615", "--", "--json"])),
            launch(Some("--json"), Some(u64::MAX)));
        assert_eq!(request(&args(&["open", "--", "--line"])), launch(Some("--line"), None));
        for values in [&["open", "main.rs", "--line", "120", "--json"][..],
            &["read", "main.rs", "--line", "120"], &["open", "--line", "120"],
            &["open", "main.rs", "--line"], &["open", "main.rs", "--line", "1", "--line", "2"],
            &["open", "--", "main.rs", "--line", "2"]] {
            assert_eq!(request(&args(values)), None, "{values:?}");
        }
        for number in ["0", "01", "+1", "-1", "1.0", " 1", "1 ", "18446744073709551616", "--json"] {
            assert_eq!(request(&args(&["open", "main.rs", "--line", number])), None, "{number}");
        }
        let mut excessive = args(&["open", "main.rs", "--line", "1"]);
        excessive.extend((0..MAX_ARGUMENTS).map(|_| OsString::from("--line")));
        assert_eq!(request(&excessive), None);
        assert_eq!(request(&args(&["open", &"x".repeat(MAX_SINGLE_ARGUMENT + 1), "--line", "1"])), None);
        assert_eq!(request(&args(&["open", "main.rs", "--line", "1", "--bytes", "100"])),
            Some(Err(Failure::Options)));
    }
    #[test]
    fn a_native_column_requires_a_line_and_a_supporting_app() {
        let args_with_column = args(&["open", "src/main.rs", "--column", "9", "--line", "120"]);
        assert_eq!(request(&args_with_column), Some(Ok(LaunchRequest {
            path: Some("src/main.rs".into()), root: None, line: Some(120), column: Some(9), offset: None,
        })));
        for invalid in [
            &["open", "main.rs", "--column", "2"][..],
            &["open", "main.rs", "--line", "1", "--column", "0"],
            &["open", "main.rs", "--line", "1", "--column", "2", "--column", "3"],
            &["open", "main.rs", "--line", "1", "--column", "2", "--json"],
        ] { assert_eq!(request(&args(invalid)), None); }
        let app = Path::new("/Browser.app");
        let root = Path::new("/project");
        let file = OsStr::new("src/main.rs");
        let mode = marker_mode(true, false, true, true, false, true, true, false).unwrap();
        let handoff = open_file_arguments(app, mode, root, file, 123, Some(120), Some(u64::MAX), None).unwrap();
        assert_eq!(&handoff[handoff.len()-4..], &args(&["-fcb.line", "120", "-fcb.column", "18446744073709551615"]));
        for older in [BundleMode::NativeDocuments, BundleMode::ProjectRelativeFileArgument { columns: false, offsets: false }] {
            assert_eq!(open_file_arguments(app, older, root, file, 123, Some(120), Some(9), None), Err(Failure::Column));
        }
        assert_eq!(marker_mode(false, true, false, false, true, false, true, false), Err(Failure::Bundle));
    }
    #[test]
    fn explicit_project_and_line_select_one_file_without_changing_machine_dispatch() {
        for argv in [["open", "sub/a.rs", "--root", ".", "--line", "7"],
            ["open", "--root", ".", "--line", "7", "sub/a.rs"]] {
            assert_eq!(request(&args(&argv)), Some(Ok(LaunchRequest {
                path: Some("sub/a.rs".into()), root: Some(".".into()), line: Some(7), column: None, offset: None,
            })));
        }
        assert_eq!(request(&args(&["open", "--root", ".", "--", "--json"])),
            Some(Ok(LaunchRequest { path: Some("--json".into()), root: Some(".".into()), line: None, column: None, offset: None })));
        for argv in [&["open", "file", "--root"][..], &["open", "--root", "."],
            &["open", "file", "--root", ".", "--root", "/other"], &["open", "file", "--root", ".", "--json"],
            &["open", "file", "--root", "--line", "1"], &["read", "file", "--root", "."]] {
            assert_eq!(request(&args(argv)), None, "{argv:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn scoped_target_checks_resolved_ancestry_by_component() {
        use std::{fs, os::unix::fs::symlink};
        let scratch = std::env::temp_dir().join(format!("fcb-scoped-launch-{}-{}",
            std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let project = scratch.join("project");
        let nested = project.join("sources").join("nested");
        let adjacent = scratch.join("project-old");
        fs::create_dir_all(&nested).unwrap();
        fs::create_dir(&adjacent).unwrap();
        symlink(&adjacent, project.join("link")).unwrap();
        fs::write(nested.join("é.rs"), b"selected").unwrap();
        fs::write(adjacent.join("elsewhere.rs"), b"sibling").unwrap();
        // Reaching ".." through a symlink must resolve the link target's
        // parent. Popping "link" lexically would select the project instead.
        let via_link = project.join("link/..");
        let arguments = open_arguments(Path::new("/Browser.app"), BundleMode::ProjectArgument, Some(&via_link)).unwrap();
        assert_eq!(arguments.last().unwrap(), fs::canonicalize(&scratch).unwrap().as_os_str());
        let target = scoped_file_target(&nested.join("../nested/é.rs"), &project).unwrap();
        assert_eq!(target, (fs::canonicalize(&project).unwrap(), "sources/nested/é.rs".into()));
        assert_eq!(scoped_file_target(&adjacent.join("elsewhere.rs"), &project), Err(Failure::OutsideRoot));
        assert_eq!(scoped_file_target(&project.join("link/elsewhere.rs"), &project), Err(Failure::OutsideRoot));
        assert_eq!(scoped_file_target(&nested.join("é.rs"), &project.join("link")), Err(Failure::Symlink));
        assert_eq!(scoped_file_target(&nested.join("é.rs"), &nested.join("é.rs")), Err(Failure::Options));
    }

    #[test]
    fn explicit_root_requires_scoped_open_even_for_a_direct_child() {
        for mode in [BundleMode::ProjectArgument, BundleMode::ProjectAndFileArgument,
            BundleMode::ProjectFileAndLineArgument] {
            assert_eq!(admit_project_root(mode), Err(Failure::ScopedBundle));
        }
        for mode in [BundleMode::NativePicker, BundleMode::NativeDocuments] {
            assert_eq!(admit_project_root(mode), Err(Failure::RootGrant));
        }
        assert_eq!(admit_project_root(BundleMode::ProjectRelativeFileArgument { columns: false, offsets: false }), Ok(()));
    }

    #[test]
    fn nested_handoff_requires_a_compatible_direct_app() {
        let app = Path::new("/Browser.app");
        let project = Path::new("/repo");
        let file = OsStr::new("src/-a.rs");
        let argv = open_file_arguments(app, BundleMode::ProjectRelativeFileArgument { columns: false, offsets: false }, project, file, 81, Some(7), None, None).unwrap();
        assert_eq!(argv, args(&["-n", "-a", "/Browser.app", "--args", "-fcb.root", "/repo",
            "-fcb.relative-file-hex", "7372632f2d612e7273", "-fcb.file-bytes", "81", "-fcb.line", "7"]));
        assert_eq!(open_file_arguments(app, BundleMode::ProjectFileAndLineArgument, project, file, 81, None, None, None),
            Err(Failure::ScopedBundle));
        for mask in 0..32u8 {
            let [project, picker, file, line, document] = [1, 2, 4, 8, 16].map(|bit| mask & bit != 0);
            let expected = if project && file && line && !picker && !document {
                Ok(BundleMode::ProjectRelativeFileArgument { columns: false, offsets: false })
            } else { Err(Failure::Bundle) };
            assert_eq!(marker_mode(project, picker, file, line, document, true, false, false), expected);
        }
    }

    #[test]
    fn relative_paths_use_the_invoking_directory_without_shell_expansion() {
        assert_eq!(project_path(Path::new("./my project/../資料"), Path::new("/work")).unwrap().as_os_str(),
            std::ffi::OsStr::new("/work/./my project/../資料"));
        assert_eq!(project_path(Path::new("~/code"), Path::new("/work")).unwrap(), Path::new("/work/~/code"));
        assert_eq!(project_path(Path::new("x\0y"), Path::new("/work")), Err(Failure::Path));
        assert_eq!(project_path(Path::new(&"x".repeat(MAX_SINGLE_ARGUMENT)), Path::new("/work")), Err(Failure::Path));
    }
    #[cfg(unix)]
    #[test]
    fn non_utf8_projects_are_refused_instead_of_lossily_retargeted() {
        use std::os::unix::ffi::OsStringExt;
        let path = PathBuf::from(OsString::from_vec(b"/source/\xff".to_vec()));
        assert_eq!(project_path(&path, Path::new("/")), Err(Failure::Path));
    }
    #[test]
    fn explicit_bundle_failure_never_falls_back_to_another_installation() {
        let mut visited = Vec::new();
        let result = choose_bundle(Some(Path::new("/chosen/FCB.app")), None, Some(Path::new("/home/user")), |path| {
            visited.push(path.to_owned()); Err(Failure::Bundle)
        });
        assert_eq!(result, Err(Failure::Bundle));
        assert_eq!(visited, [PathBuf::from("/chosen/FCB.app")]);
    }
    #[test]
    fn bundled_cli_uses_its_own_application_not_cwd_or_an_unrelated_app() {
        let result = choose_bundle(None, Some(Path::new("/local/FCB.app/Contents/MacOS/fcb")),
            Some(Path::new("/home/user")), |path| {
                assert_eq!(path, Path::new("/local/FCB.app")); Ok(BundleMode::ProjectArgument)
            }).unwrap();
        assert_eq!(result.0, Path::new("/local/FCB.app"));
        assert_eq!(bundled_application(Path::new("/repository/Contents/MacOS/fcb")), None);
    }
    #[test]
    fn conventional_installations_are_checked_in_a_fixed_order() {
        let mut visited = Vec::new();
        let result = choose_bundle(None, None, Some(Path::new("/Users/test")), |path| {
            visited.push(path.to_owned());
            if visited.len() == 1 { Err(Failure::MissingBundle) } else { Ok(BundleMode::ProjectArgument) }
        }).unwrap();
        assert_eq!(visited, [PathBuf::from("/Users/test/Applications/FrankenCodeBrowser.app"),
            PathBuf::from("/Applications/FrankenCodeBrowser.app")]);
        assert_eq!(result.0, visited[1]);
    }
    #[test]
    fn bundle_markers_distinguish_direct_access_from_sandbox_grants() {
        assert_eq!(marker_mode(true, false, false, false, false, false, false, false), Ok(BundleMode::ProjectArgument));
        assert_eq!(marker_mode(false, true, false, false, false, false, false, false), Ok(BundleMode::NativePicker));
        assert_eq!(marker_mode(false, false, false, false, false, false, false, false), Err(Failure::Bundle));
        assert_eq!(marker_mode(true, true, false, false, false, false, false, false), Err(Failure::Bundle));
        assert_eq!(open_arguments(Path::new("/App.app"), BundleMode::NativePicker, Some(Path::new("/repo"))),
            Err(Failure::RootGrant));
        assert!(open_arguments(Path::new("/App.app"), BundleMode::NativePicker, None).is_ok());
    }
    #[test]
    fn launch_arguments_are_exact_and_root_requests_force_a_new_instance() {
        let root = Path::new("/work/quotes\" $(touch nope)\n資料");
        let arguments = open_arguments(Path::new("/My App.app"), BundleMode::ProjectArgument, Some(root)).unwrap();
        assert_eq!(arguments, args(&["-n", "-a", "/My App.app", "--args", "-fcb.root", root.to_str().unwrap()]));
        assert_eq!(open_arguments(Path::new("/My App.app"), BundleMode::ProjectArgument, None).unwrap(),
            args(&["-a", "/My App.app"]));
        assert_eq!(open_arguments(Path::new("relative.app"), BundleMode::ProjectArgument, None), Err(Failure::Path));
    }
    #[test]
    fn directory_launches_use_the_same_component_normal_root_as_file_readers() {
        let app = Path::new("/Browser.app");
        for (input, expected) in [
            ("/work/project/.", "/work/project"),
            ("/work//./資料///", "/work/資料"),
            ("/./", "/"),
        ] {
            let arguments = open_arguments(app, BundleMode::ProjectRelativeFileArgument { columns: false, offsets: false }, Some(Path::new(input))).unwrap();
            assert_eq!(arguments, args(&["-n", "-a", "/Browser.app", "--args", "-fcb.root", expected]));
        }
    }

    #[test]
    fn accepted_and_rejected_helper_statuses_are_not_readiness_claims() {
        assert_eq!(await_handoff(|| Ok(Some(true)), || true, || true, || panic!("no pause")), Handoff::Accepted);
        assert_eq!(await_handoff(|| Ok(Some(false)), || false, || false, || panic!("no pause")), Handoff::Rejected);
    }
    #[test]
    fn cancellation_timeout_and_lost_status_preserve_uncertain_launch_effects() {
        assert_eq!(await_handoff(|| Ok(None), || true, || false, || panic!("no pause")), Handoff::CanceledAfterSubmission);
        assert_eq!(await_handoff(|| Ok(None), || false, || true, || panic!("no pause")), Handoff::TimedOut);
        assert_eq!(await_handoff(|| Err(()), || false, || false, || panic!("no pause")), Handoff::LostStatus);
        let mut count = 0;
        assert_eq!(await_handoff(|| { count += 1; Ok((count == 3).then_some(true)) },
            || false, || false, || {}), Handoff::Accepted);
        assert_eq!(count, 3);
    }
    #[test]
    fn file_opening_uses_the_immediate_parent_not_a_guessed_repository_root() {
        let path = project_path(Path::new("src/main.rs"), Path::new("/work/project")).unwrap();
        assert_eq!(file_target(&path).unwrap(), (PathBuf::from("/work/project/src"), OsString::from("main.rs")));
        assert_eq!(file_target(Path::new("/work/./src//main.rs")).unwrap(),
            (PathBuf::from("/work/src"), OsString::from("main.rs")));
        assert_eq!(file_target(Path::new("/main.rs")).unwrap(), (PathBuf::from("/"), OsString::from("main.rs")));
        assert_eq!(file_target(Path::new("relative.rs")), Err(Failure::Path));
        assert_eq!(file_target(Path::new("/")), Err(Failure::Path));
        assert_eq!(file_target(Path::new("/work/..")), Err(Failure::Path));
    }
    #[test]
    fn file_launch_preserves_the_exact_native_name_as_one_hex_argument() {
        let (root, name) = file_target(Path::new("/work/My Project/é.rs")).unwrap();
        let arguments = open_file_arguments(Path::new("/My App.app"), BundleMode::ProjectAndFileArgument, &root, &name, 123, None, None, None).unwrap();
        assert_eq!(arguments, args(&["-n", "-a", "/My App.app", "--args", "-fcb.root",
            "/work/My Project", "-fcb.file-hex", "c3a92e7273", "-fcb.file-bytes", "123"]));
        assert_ne!(relative_path_hex(OsStr::new("é.rs")).unwrap(), relative_path_hex(OsStr::new("e\u{301}.rs")).unwrap());
    }
    #[test]
    fn quoted_control_and_flag_shaped_filenames_never_become_arguments() {
        for (name, expected) in [("-fcb.root", "2d6663622e726f6f74"), ("a b", "612062"),
            ("a\nb", "610a62"), ("a\tb", "610962"), ("a\\b", "615c62"), ("a\"b", "612262")] {
            assert_eq!(relative_path_hex(OsStr::new(name)).unwrap(), expected);
            let arguments = open_file_arguments(Path::new("/App.app"), BundleMode::ProjectAndFileArgument,
                Path::new("/repo"), OsStr::new(name), 123, None, None, None).unwrap();
            assert_eq!(arguments.len(), 10);
            assert_eq!(arguments[7], OsStr::new(expected));
        }
    }
    #[test]
    fn file_markers_are_additive_but_cannot_cross_the_sandbox_boundary() {
        // A document marker is valid only alongside the sandbox picker marker.
        for mask in 0u8..16 {
            let [project, picker, file, line] = [1u8, 2, 4, 8].map(|bit| mask & bit != 0);
            let legacy = match (project, picker, file, line) {
                (true, false, false, false) => Ok(BundleMode::ProjectArgument),
                (true, false, true, false) => Ok(BundleMode::ProjectAndFileArgument),
                (true, false, true, true) => Ok(BundleMode::ProjectFileAndLineArgument),
                (false, true, false, false) => Ok(BundleMode::NativePicker),
                _ => Err(Failure::Bundle),
            };
            assert_eq!(marker_mode(project, picker, file, line, false, false, false, false), legacy);
            let with_document = if legacy == Ok(BundleMode::NativePicker) { Ok(BundleMode::NativeDocuments) }
                else { Err(Failure::Bundle) };
            assert_eq!(marker_mode(project, picker, file, line, true, false, false, false), with_document);
        }
        assert!(open_arguments(Path::new("/App.app"), BundleMode::ProjectAndFileArgument, None).is_ok());
        assert!(open_arguments(Path::new("/App.app"), BundleMode::ProjectAndFileArgument, Some(Path::new("/repo"))).is_ok());
    }
    #[test]
    fn sandbox_document_events_send_only_the_chosen_item() {
        let app = Path::new("/My Browser.app");
        let mode = BundleMode::NativeDocuments;
        assert_eq!(open_arguments(app, mode, None).unwrap(), args(&["-a", "/My Browser.app"]));
        assert_eq!(open_arguments(app, mode, Some(Path::new("/My Project/."))).unwrap(),
            args(&["-a", "/My Browser.app", "/My Project"]));
        let folder = Path::new("/My Project");
        assert_eq!(open_file_arguments(app, mode, folder, OsStr::new("-notes 資料.rs"), 123, None, None, None).unwrap(),
            args(&["-a", "/My Browser.app", "/My Project/-notes 資料.rs"]));
        assert_eq!(open_file_arguments(app, mode, folder, OsStr::new("notes.rs"), 123, Some(7), None, None), Err(Failure::Line));
        assert_eq!(open_file_arguments(app, mode, folder, OsStr::new("../sibling"), 123, None, None, None), Err(Failure::Path));
        assert_eq!(open_file_arguments(app, mode, folder, OsStr::new("a\nb"), 123, None, None, None), Err(Failure::DocumentPath));
    }
    #[test]
    fn old_bundles_and_sandboxed_bundles_do_not_silently_drop_file_selection() {
        assert_eq!(open_file_arguments(Path::new("/App.app"), BundleMode::ProjectArgument,
            Path::new("/repo"), OsStr::new("main.rs"), 123, None, None, None), Err(Failure::File));
        assert_eq!(open_file_arguments(Path::new("/App.app"), BundleMode::NativePicker,
            Path::new("/repo"), OsStr::new("main.rs"), 123, None, None, None), Err(Failure::RootGrant));
    }
    #[test]
    fn line_handoff_requires_a_matching_bundle_and_preserves_full_width_values() {
        let arguments = open_file_arguments(Path::new("/App.app"), BundleMode::ProjectFileAndLineArgument,
            Path::new("/repo"), OsStr::new("-fcb.line"), 123, Some(u64::MAX), None, None).unwrap();
        assert_eq!(arguments, args(&["-n", "-a", "/App.app", "--args", "-fcb.root", "/repo",
            "-fcb.file-hex", "2d6663622e6c696e65", "-fcb.file-bytes", "123", "-fcb.line", "18446744073709551615"]));
        assert_eq!(open_file_arguments(Path::new("/App.app"), BundleMode::ProjectAndFileArgument,
            Path::new("/repo"), OsStr::new("main.rs"), 123, Some(120), None, None), Err(Failure::Line));
        assert_eq!(open_file_arguments(Path::new("/App.app"), BundleMode::ProjectFileAndLineArgument,
            Path::new("/repo"), OsStr::new("main.rs"), 123, Some(0), None, None), Err(Failure::Options));
        assert_eq!(open_file_arguments(Path::new("/App.app"), BundleMode::NativePicker,
            Path::new("/repo"), OsStr::new("main.rs"), 123, Some(120), None, None), Err(Failure::RootGrant));
    }
    #[test]
    fn file_argument_validation_rejects_traversal_and_preserves_size_limits() {
        for name in ["", ".", "..", "a/../b", "a//b", "a/./b", "a/b/", "/absolute", "a\0b"] {
            assert_eq!(relative_path_hex(OsStr::new(name)), Err(Failure::Path));
        }
        assert_eq!(relative_path_hex(OsStr::new(&"x".repeat(MAX_SINGLE_ARGUMENT))).unwrap().len(), MAX_SINGLE_ARGUMENT * 2);
        assert_eq!(relative_path_hex(OsStr::new(&"x".repeat(MAX_SINGLE_ARGUMENT + 1))), Err(Failure::Path));
    }
    #[cfg(unix)]
    #[test]
    fn non_utf8_file_names_are_never_lossily_retargeted() {
        use std::os::unix::ffi::OsStringExt;
        let name = OsString::from_vec(vec![0xff]);
        assert_eq!(relative_path_hex(&name), Err(Failure::Path));
        assert_eq!(file_target(&Path::new("/repo").join(name)), Err(Failure::Path));
    }

}
