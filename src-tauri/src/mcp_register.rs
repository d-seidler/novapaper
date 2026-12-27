//! Self-registration with Claude: makes Novapaper's MCP tools available without setup.
//!
//! On every start of the installed app (a background thread, see [`allowed`]), Novapaper adds
//! `"novapaper": { "command": "<this exe>", "args": ["--mcp-attach"] }` under the top-level
//! `mcpServers` of Claude Code (`~/.claude.json`) and Claude Desktop
//! (`claude_desktop_config.json`), see [`clients`]. The entry starts the stdio bridge
//! ([`crate::mcp_bridge`]), which forwards tool calls to the running app.
//!
//! These files belong to other programs, so they are treated with care: only
//! `mcpServers.novapaper` changes, everything else keeps its text, order and formatting (the
//! edit splices the file's text instead of re-serialising it); a file that does not parse is
//! left alone; nothing is written when the entry is already there; an entry of that name with other
//! arguments, or with a command that is not a Novapaper executable, is the user's and stays;
//! writes are atomic (temp file, rename) and start over if the file changed meanwhile; one
//! backup `<file>.quire-backup` is kept from before the first change. The setting
//! `autoRegister: false` in Novapaper's `settings.json` turns it off, which also removes the
//! entries that match ours exactly. Up to 0.1.2 the app was called Quire and its entry `quire`:
//! an entry of that name that is ours is renamed.
//!
//! Every function takes the home directory (and the settings file) as a parameter, so tests
//! use temp directories.

use std::io::Write;
use std::ops::Range;
use std::path::{Path, PathBuf};

use serde_json::{Value as Json, json};

/// Name of our entry under `mcpServers`.
pub const ENTRY: &str = "novapaper";
/// Its name up to 0.1.2, when the app was called Quire; also the old name of the executable.
const OLD_ENTRY: &str = "quire";
/// The argument that starts the bridge (see [`crate::mcp_bridge`]).
pub const ATTACH_ARG: &str = "--mcp-attach";
/// Key in `settings.json` that turns self-registration off.
pub const SETTING: &str = "autoRegister";
/// How often a write starts over because the file changed while we edited it.
const ATTEMPTS: usize = 3;

/// The user's home directory, if known.
pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// The shape of our entry in a client's configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavor {
    /// Claude Code: `type`, `command`, `args`, `env`.
    ClaudeCode,
    /// Claude Desktop: `command`, `args`.
    ClaudeDesktop,
}

/// A Claude client whose configuration Novapaper registers itself in.
#[derive(Debug, Clone, PartialEq)]
pub struct Client {
    /// Display name, e.g. "Claude Code".
    pub name: &'static str,
    /// The configuration file.
    pub file: PathBuf,
    /// The client counts as installed if this path exists.
    pub marker: PathBuf,
    /// Whether the configuration file may be created when missing.
    pub create: bool,
    /// The shape of our entry.
    pub flavor: Flavor,
}

/// The supported clients, with their configuration files under `home`.
pub fn clients(home: &Path) -> Vec<Client> {
    let claude_code = home.join(".claude.json");
    let desktop_dir = if cfg!(target_os = "macos") {
        home.join("Library/Application Support/Claude")
    } else if cfg!(windows) {
        home.join("AppData").join("Roaming").join("Claude")
    } else {
        home.join(".config/Claude")
    };
    vec![
        Client {
            name: "Claude Code",
            file: claude_code.clone(),
            marker: claude_code,
            create: false,
            flavor: Flavor::ClaudeCode,
        },
        Client {
            name: "Claude Desktop",
            file: desktop_dir.join("claude_desktop_config.json"),
            marker: desktop_dir,
            create: true,
            flavor: Flavor::ClaudeDesktop,
        },
    ]
}

/// What happened to (or is the state of) one client's configuration.
#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    /// The client is not installed.
    NotFound,
    /// The client is installed but has no Novapaper entry.
    NotRegistered,
    /// Our entry is there, unchanged.
    Registered,
    /// Our entry was added now.
    Added,
    /// Our entry pointed to another Novapaper executable and was updated.
    Updated,
    /// Our entry was removed (registration turned off).
    Removed,
    /// There is a `novapaper` entry that is not ours: the user's, left alone.
    Custom,
    /// The file does not parse or has an unexpected shape; left untouched.
    Invalid(String),
    /// The file kept changing while we edited it; try again at the next start.
    Busy,
    /// Reading or writing failed.
    Error(String),
}

/// The outcome for one client.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// The client.
    pub client: Client,
    /// What happened.
    pub status: Status,
}

impl Report {
    /// One line for the log, if something was written or went wrong.
    pub fn log_line(&self) -> Option<String> {
        let what = match &self.status {
            Status::Added => "added to".to_owned(),
            Status::Updated => "updated in".to_owned(),
            Status::Removed => "removed from".to_owned(),
            Status::Invalid(e) => format!("not registered (file left unchanged: {e}) in"),
            Status::Busy => "not registered (file kept changing) in".to_owned(),
            Status::Error(e) => format!("not registered ({e}) in"),
            _ => return None,
        };
        Some(format!(
            "MCP: Novapaper {what} {} ({}). Restart {} if it is running.",
            self.client.name,
            self.client.file.display(),
            self.client.name
        ))
    }
}

/// Why `exe` must not register, or `None` if it may. Development builds live in a `target`
/// folder and must not overwrite the installed app's entry.
pub fn blocked_reason(exe: &Path) -> Option<&'static str> {
    let s = exe.to_string_lossy().replace('\\', "/");
    if s.contains("/target/") {
        Some("development build (in a target folder)")
    } else if s.starts_with("/Volumes/") {
        Some("running from a disk image or external volume")
    } else if s.contains("AppTranslocation") {
        Some("running from a translocated (quarantined) location; move Novapaper to Applications")
    } else {
        None
    }
}

/// This executable, if it may register (see [`blocked_reason`]).
pub fn allowed() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    match blocked_reason(&exe) {
        Some(r) => Err(r.to_owned()),
        None => Ok(exe),
    }
}

/// Our entry for `exe` in a client of the given flavor.
pub fn entry(exe: &Path, flavor: Flavor) -> Json {
    let command = exe.to_string_lossy();
    match flavor {
        Flavor::ClaudeCode => {
            json!({ "type": "stdio", "command": command, "args": [ATTACH_ARG], "env": {} })
        }
        Flavor::ClaudeDesktop => json!({ "command": command, "args": [ATTACH_ARG] }),
    }
}

/// Whether self-registration is on according to `settings` (on by default, also when the
/// file is missing or does not parse).
pub fn auto_register(settings: &Path) -> bool {
    std::fs::read_to_string(settings)
        .ok()
        .and_then(|s| serde_json::from_str::<Json>(&s).ok())
        .and_then(|v| v.get(SETTING).and_then(Json::as_bool))
        .unwrap_or(true)
}

/// Registers `exe` with every client found under `home`, or removes our entries if
/// registration is turned off in `settings`. Writes only what needs to change.
pub fn sync(home: &Path, settings: &Path, exe: &Path) -> Vec<Report> {
    let on = auto_register(settings);
    clients(home)
        .into_iter()
        .map(|client| {
            let ours = entry(exe, client.flavor);
            let status = if !client.marker.exists() {
                Status::NotFound
            } else if on {
                register_file(&client.file, &ours, client.create, &mut || {})
            } else {
                unregister_file(&client.file, &ours, &mut || {})
            };
            Report { client, status }
        })
        .collect()
}

/// Runs [`sync`] for this process if it may register; logs what changed to stderr.
pub fn sync_on_start(settings: &Path) {
    let exe = match allowed() {
        Ok(exe) => exe,
        Err(reason) => {
            eprintln!("MCP: no self-registration ({reason})");
            return;
        }
    };
    let Some(home) = home_dir() else {
        return;
    };
    for report in sync(&home, settings, &exe) {
        if let Some(line) = report.log_line() {
            eprintln!("{line}");
        }
    }
}

enum Match {
    /// Same command and arguments.
    Same,
    /// Same arguments, another Novapaper executable (the app moved or an older copy).
    Moved,
    /// Anything else: the user's own entry.
    Custom,
}

/// Whether `command` names a Novapaper executable (`…/novapaper` or `…\novapaper.exe`,
/// also under the old name).
fn is_our_exe(command: &str) -> bool {
    let name = command.rsplit(['/', '\\']).next().unwrap_or(command);
    let lower = name.to_ascii_lowercase();
    [ENTRY, OLD_ENTRY].contains(&lower.strip_suffix(".exe").unwrap_or(&lower))
}

fn compare(existing: &Json, ours: &Json) -> Match {
    let command = existing.get("command");
    if existing.get("args") != ours.get("args") {
        Match::Custom
    } else if command == ours.get("command") {
        Match::Same
    } else if command.and_then(Json::as_str).is_some_and(is_our_exe) {
        Match::Moved
    } else {
        Match::Custom
    }
}

// ------------------------------------------------------------------ text editing
//
// serde_json (without `preserve_order`) sorts object keys, so re-serialising a file would
// reorder the other program's keys. Instead the file is validated with serde_json and then
// edited in place: a small scanner finds the members of an object in the (valid) text.

/// One `"key": value` member of an object in the text.
struct Member {
    key: String,
    key_start: usize,
    value: Range<usize>,
}

/// An object in the text: the positions of `{` and `}` and its members.
struct Object {
    open: usize,
    close: usize,
    members: Vec<Member>,
}

impl Object {
    /// The member `key` (the last one, like serde_json, if a key repeats).
    fn get(&self, key: &str) -> Option<&Member> {
        self.members.iter().rev().find(|m| m.key == key)
    }
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

/// `b[i]` is `"`; returns the index after the closing quote.
fn skip_string(b: &[u8], mut i: usize) -> Option<usize> {
    i += 1;
    loop {
        match *b.get(i)? {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
}

/// Returns the index after the value starting at `b[i]`.
fn skip_value(b: &[u8], mut i: usize) -> Option<usize> {
    match *b.get(i)? {
        b'"' => skip_string(b, i),
        b'{' | b'[' => {
            let mut depth = 0usize;
            loop {
                match *b.get(i)? {
                    b'"' => {
                        i = skip_string(b, i)?;
                        continue;
                    }
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(i + 1);
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
        }
        _ => {
            while i < b.len() && !matches!(b[i], b',' | b'}' | b']') && !b[i].is_ascii_whitespace()
            {
                i += 1;
            }
            Some(i)
        }
    }
}

/// Scans the object whose `{` is at `open`. The text must be valid JSON.
fn scan_object(text: &str, open: usize) -> Option<Object> {
    let b = text.as_bytes();
    if b.get(open) != Some(&b'{') {
        return None;
    }
    let mut members = Vec::new();
    let mut i = skip_ws(b, open + 1);
    if b.get(i) == Some(&b'}') {
        return Some(Object {
            open,
            close: i,
            members,
        });
    }
    loop {
        let key_start = i;
        let key_end = skip_string(b, i)?;
        let key: String = serde_json::from_str(&text[key_start..key_end]).ok()?;
        i = skip_ws(b, key_end);
        if b.get(i) != Some(&b':') {
            return None;
        }
        let start = skip_ws(b, i + 1);
        let end = skip_value(b, start)?;
        members.push(Member {
            key,
            key_start,
            value: start..end,
        });
        i = skip_ws(b, end);
        match b.get(i)? {
            b',' => i = skip_ws(b, i + 1),
            b'}' => {
                return Some(Object {
                    open,
                    close: i,
                    members,
                });
            }
            _ => return None,
        }
    }
}

/// The indentation of the line `pos` is on, if `pos` is the first non-blank of its line.
fn indent_at(text: &str, pos: usize) -> Option<&str> {
    let start = text[..pos].rfind('\n').map_or(0, |n| n + 1);
    let before = &text[start..pos];
    before
        .chars()
        .all(|c| c == ' ' || c == '\t')
        .then_some(before)
}

/// `value` pretty-printed for a member at indentation `indent` (`None`: compact).
fn format_value(value: &Json, indent: Option<&str>) -> String {
    match indent {
        Some(indent) => serde_json::to_string_pretty(value)
            .unwrap_or_default()
            .replace('\n', &format!("\n{indent}")),
        None => serde_json::to_string(value).unwrap_or_default(),
    }
}

fn splice(text: &str, range: Range<usize>, with: &str) -> String {
    format!("{}{with}{}", &text[..range.start], &text[range.end..])
}

/// Appends the member `key: value` to `obj`, in the style of its last member.
fn insert_member(text: &str, obj: &Object, key: &str, value: &Json) -> String {
    let key = serde_json::to_string(key).unwrap_or_default();
    match obj.members.last() {
        Some(last) => {
            let indent = indent_at(text, last.key_start);
            let sep = match indent {
                Some(i) => format!(",\n{i}"),
                None => ",".to_owned(),
            };
            let at = last.value.end;
            let value = format_value(value, indent);
            splice(text, at..at, &format!("{sep}{key}: {value}"))
        }
        None => {
            let outer = text[..obj.open]
                .rfind('\n')
                .map_or(0, |n| n + 1)
                .min(obj.open);
            let outer: String = text[outer..obj.open]
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();
            let inner = format!("{outer}  ");
            let value = format_value(value, Some(&inner));
            splice(
                text,
                obj.open..obj.close + 1,
                &format!("{{\n{inner}{key}: {value}\n{outer}}}"),
            )
        }
    }
}

/// Removes member `k` of `obj` with its separating comma.
fn remove_member(text: &str, obj: &Object, k: usize) -> String {
    let m = &obj.members;
    let range = if k > 0 {
        m[k - 1].value.end..m[k].value.end
    } else if m.len() > 1 {
        m[0].key_start..m[1].key_start
    } else {
        obj.open + 1..obj.close
    };
    splice(text, range, "")
}

/// Parses a configuration file; the root must be an object.
fn validate(text: &str) -> Result<Object, Status> {
    match serde_json::from_str::<Json>(text) {
        Ok(Json::Object(_)) => {}
        Ok(_) => return Err(Status::Invalid("the root is not an object".into())),
        Err(e) => return Err(Status::Invalid(format!("not valid JSON: {e}"))),
    }
    scan_object(text, skip_ws(text.as_bytes(), 0))
        .ok_or_else(|| Status::Invalid("unexpected JSON layout".into()))
}

/// The `mcpServers` object of `root`, if present.
fn servers_of(text: &str, root: &Object) -> Result<Option<Object>, Status> {
    let Some(m) = root.get("mcpServers") else {
        return Ok(None);
    };
    scan_object(text, m.value.start)
        .map(Some)
        .ok_or_else(|| Status::Invalid("'mcpServers' is not an object".into()))
}

/// Gives our entry from before the renaming its new name, or drops it if the new one is there
/// too. `None`: there is no such entry, or it is the user's.
fn rename_old(text: &str, ours: &Json) -> Option<String> {
    let servers = servers_of(text, &validate(text).ok()?).ok()??;
    let k = servers.members.iter().rposition(|m| m.key == OLD_ENTRY)?;
    let old = &servers.members[k];
    let value: Json = serde_json::from_str(&text[old.value.clone()]).ok()?;
    if matches!(compare(&value, ours), Match::Custom) {
        return None;
    }
    if servers.get(ENTRY).is_some() {
        return Some(remove_member(text, &servers, k));
    }
    let key_end = skip_string(text.as_bytes(), old.key_start)?;
    Some(splice(
        text,
        old.key_start..key_end,
        &format!("\"{ENTRY}\""),
    ))
}

/// Adds or updates our entry in the configuration `text`: `Ok` = the new text, `Err` = leave
/// the file and report that status.
fn register_text(text: &str, ours: &Json) -> Result<(String, Status), Status> {
    if let Some(renamed) = rename_old(text, ours) {
        return match register_text(&renamed, ours) {
            Ok((new, _)) => Ok((new, Status::Updated)),
            Err(Status::Registered) => Ok((renamed, Status::Updated)),
            Err(status) => Err(status),
        };
    }
    let root = validate(text)?;
    let Some(servers) = servers_of(text, &root)? else {
        let value = json!({ ENTRY: ours });
        return Ok((
            insert_member(text, &root, "mcpServers", &value),
            Status::Added,
        ));
    };
    let Some(existing) = servers.get(ENTRY) else {
        return Ok((insert_member(text, &servers, ENTRY, ours), Status::Added));
    };
    let value: Json = serde_json::from_str(&text[existing.value.clone()])
        .map_err(|e| Status::Invalid(e.to_string()))?;
    match compare(&value, ours) {
        Match::Same => Err(Status::Registered),
        Match::Custom => Err(Status::Custom),
        Match::Moved => {
            // Only the command changes; other fields of the entry stay.
            let entry = scan_object(text, existing.value.start).ok_or(Status::Custom)?;
            let command = entry.get("command").ok_or(Status::Custom)?;
            let new = serde_json::to_string(&ours["command"]).unwrap_or_default();
            Ok((splice(text, command.value.clone(), &new), Status::Updated))
        }
    }
}

/// Removes our entry from `text` if it matches `ours` exactly (command and arguments).
fn unregister_text(text: &str, ours: &Json) -> Result<(String, Status), Status> {
    if let Some(renamed) = rename_old(text, ours) {
        return unregister_text(&renamed, ours);
    }
    let root = validate(text)?;
    let servers = servers_of(text, &root)?.ok_or(Status::NotRegistered)?;
    let k = servers
        .members
        .iter()
        .rposition(|m| m.key == ENTRY)
        .ok_or(Status::NotRegistered)?;
    let value: Json = serde_json::from_str(&text[servers.members[k].value.clone()])
        .map_err(|e| Status::Invalid(e.to_string()))?;
    match compare(&value, ours) {
        Match::Same => Ok((remove_member(text, &servers, k), Status::Removed)),
        _ => Err(Status::Custom),
    }
}

/// Adds or updates our entry in `file`. `create`: a missing file is created. `before_rename`
/// runs right before the final check and rename (a test hook).
pub fn register_file(
    file: &Path,
    ours: &Json,
    create: bool,
    before_rename: &mut dyn FnMut(),
) -> Status {
    edit(file, create, before_rename, &mut |text| {
        register_text(text, ours)
    })
}

/// Removes our entry from `file` if it matches `ours` exactly (command and arguments).
pub fn unregister_file(file: &Path, ours: &Json, before_rename: &mut dyn FnMut()) -> Status {
    if !file.exists() {
        return Status::NotRegistered;
    }
    edit(file, false, before_rename, &mut |text| {
        unregister_text(text, ours)
    })
}

/// An edit of a configuration file's text: `Ok` = write this text with this status,
/// `Err` = leave the file and report that status.
type Change<'a> = dyn FnMut(&str) -> Result<(String, Status), Status> + 'a;

/// Reads `file`, lets `change` edit its text and writes it back atomically. Starts over if
/// the file changed in the meantime, at most [`ATTEMPTS`] times.
fn edit(
    file: &Path,
    create: bool,
    before_rename: &mut dyn FnMut(),
    change: &mut Change<'_>,
) -> Status {
    // Write through a symlink to its target rather than replacing the link.
    let target = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    for _ in 0..ATTEMPTS {
        let original = match std::fs::read(&target) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && create => None,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Status::NotFound,
            Err(e) => return Status::Error(e.to_string()),
        };
        let text = match &original {
            Some(b) => match std::str::from_utf8(b) {
                Ok(t) => t.to_owned(),
                Err(_) => return Status::Invalid("not UTF-8".into()),
            },
            None => "{}\n".to_owned(),
        };
        let (new, status) = match change(&text) {
            Ok(r) => r,
            Err(s) => return s,
        };
        match write_replacing(&target, original.as_deref(), new.as_bytes(), before_rename) {
            Ok(true) => return status,
            Ok(false) => continue,
            Err(e) => return Status::Error(e.to_string()),
        }
    }
    Status::Busy
}

/// Writes `bytes` to the new file `path` with the permissions of `like`, set before the
/// content is written: these files can be private.
fn write_private(path: &Path, bytes: &[u8], like: &Path) -> std::io::Result<()> {
    let mut file = std::fs::File::create(path)?;
    if let Ok(m) = std::fs::metadata(like) {
        file.set_permissions(m.permissions())?;
    }
    file.write_all(bytes)
}

/// Writes `bytes` to `target` via a temp file and rename, keeping the permissions. Returns
/// `Ok(false)` (and writes nothing) if `target` no longer holds `original`. Keeps a backup of
/// `original` unless one exists.
fn write_replacing(
    target: &Path,
    original: Option<&[u8]>,
    bytes: &[u8],
    before_rename: &mut dyn FnMut(),
) -> std::io::Result<bool> {
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let dir = target.parent().unwrap_or(Path::new("."));
    if let Some(orig) = original {
        let backup = dir.join(format!("{name}.quire-backup"));
        if !backup.exists() {
            write_private(&backup, orig, target)?;
        }
    }
    let tmp = dir.join(format!(".{name}.quire-tmp-{}", std::process::id()));
    write_private(&tmp, bytes, target)?;
    let result = (|| {
        before_rename();
        let now = match std::fs::read(target) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        if now.as_deref() != original {
            return Ok(false);
        }
        std::fs::rename(&tmp, target)?;
        Ok(true)
    })();
    if !matches!(result, Ok(true)) {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Home {
        dir: tempfile::TempDir,
    }

    impl Home {
        fn new() -> Self {
            Self {
                dir: tempfile::tempdir().unwrap(),
            }
        }
        fn path(&self) -> &Path {
            self.dir.path()
        }
        fn claude(&self) -> PathBuf {
            self.path().join(".claude.json")
        }
        fn desktop(&self) -> Client {
            clients(self.path())[1].clone()
        }
        fn settings(&self) -> PathBuf {
            self.path().join("quire-config").join("settings.json")
        }
        fn sync(&self) -> Vec<Report> {
            sync(self.path(), &self.settings(), &exe())
        }
        fn set_auto_register(&self, on: bool) {
            let f = self.settings();
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, json!({ "theme": "dark", SETTING: on }).to_string()).unwrap();
        }
    }

    fn exe() -> PathBuf {
        PathBuf::from("/Applications/Novapaper.app/Contents/MacOS/novapaper")
    }

    fn read(p: &Path) -> String {
        std::fs::read_to_string(p).unwrap()
    }

    fn parsed(p: &Path) -> Json {
        serde_json::from_str(&read(p)).unwrap()
    }

    #[test]
    fn adds_entry_and_keeps_other_keys_in_order() {
        let home = Home::new();
        let f = home.claude();
        std::fs::write(
            &f,
            r#"{"zeta":1,"mcpServers":{"other":{"command":"x"}},"alpha":{"b":2,"a":1}}"#,
        )
        .unwrap();
        let r = home.sync();
        assert_eq!(r[0].status, Status::Added);
        let text = read(&f);
        let pos = |k: &str| text.find(k).unwrap();
        assert!(pos("zeta") < pos("mcpServers") && pos("mcpServers") < pos("alpha"));
        assert!(pos("\"b\"") < pos("\"a\""));
        assert!(pos("other") < pos("\"novapaper\""));
        let v = parsed(&f);
        assert_eq!(
            v["mcpServers"]["novapaper"],
            entry(&exe(), Flavor::ClaudeCode)
        );
        assert_eq!(v["mcpServers"]["novapaper"]["type"], "stdio");
        assert_eq!(
            v["mcpServers"]["novapaper"]["args"],
            json!(["--mcp-attach"])
        );
        assert_eq!(v["mcpServers"]["other"]["command"], "x");
        assert!(r[0].log_line().unwrap().contains("Claude Code"));
    }

    #[test]
    fn pretty_files_keep_their_formatting() {
        let home = Home::new();
        let f = home.claude();
        let original = "{\n  \"numStartups\": 3,\n  \"projects\": {\n    \"/a\": {}\n  }\n}\n";
        std::fs::write(&f, original).unwrap();
        assert_eq!(home.sync()[0].status, Status::Added);
        let text = read(&f);
        assert!(text.starts_with("{\n  \"numStartups\": 3,\n  \"projects\": {\n    \"/a\": {}\n  },\n  \"mcpServers\": {\n    \"novapaper\": {\n"), "{text}");
        assert!(text.ends_with("\n  }\n}\n"), "{text}");
        // Removing it again restores the original text.
        home.set_auto_register(false);
        assert_eq!(home.sync()[0].status, Status::Removed);
        assert_eq!(
            read(&f),
            "{\n  \"numStartups\": 3,\n  \"projects\": {\n    \"/a\": {}\n  },\n  \"mcpServers\": {}\n}\n"
        );
    }

    #[test]
    fn desktop_file_is_created_with_the_short_entry() {
        let home = Home::new();
        let r = home.sync();
        assert!(r.iter().all(|r| r.status == Status::NotFound), "{r:?}");
        assert!(std::fs::read_dir(home.path()).unwrap().next().is_none());
        let c = home.desktop();
        std::fs::create_dir_all(&c.marker).unwrap();
        let r = home.sync();
        assert_eq!(r[1].status, Status::Added);
        assert_eq!(
            parsed(&c.file)["mcpServers"]["novapaper"],
            json!({ "command": exe().to_string_lossy(), "args": ["--mcp-attach"] })
        );
        // Claude Code needs its file to exist.
        assert_eq!(r[0].status, Status::NotFound);
        assert!(!home.claude().exists());
    }

    #[test]
    fn second_run_writes_nothing() {
        let home = Home::new();
        std::fs::write(home.claude(), "{}").unwrap();
        std::fs::create_dir_all(home.desktop().marker).unwrap();
        let first = home.sync();
        assert_eq!(first[0].status, Status::Added);
        assert_eq!(first[1].status, Status::Added);
        let files = [home.claude(), home.desktop().file];
        let before: Vec<_> = files
            .iter()
            .map(|f| (read(f), std::fs::metadata(f).unwrap().modified().unwrap()))
            .collect();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let second = home.sync();
        assert!(
            second.iter().all(|r| r.status == Status::Registered),
            "{second:?}"
        );
        let after: Vec<_> = files
            .iter()
            .map(|f| (read(f), std::fs::metadata(f).unwrap().modified().unwrap()))
            .collect();
        assert_eq!(before, after);
    }

    #[test]
    fn invalid_files_are_left_untouched() {
        let home = Home::new();
        let f = home.claude();
        for text in ["{ not json", "[1,2]", r#"{"mcpServers":[]}"#, ""] {
            std::fs::write(&f, text).unwrap();
            let r = home.sync();
            assert!(matches!(r[0].status, Status::Invalid(_)), "{text}: {r:?}");
            assert_eq!(read(&f), text);
            assert!(!home.path().join(".claude.json.quire-backup").exists());
        }
    }

    #[test]
    fn user_entries_are_kept_and_moved_app_is_updated() {
        let home = Home::new();
        let f = home.claude();
        // Other arguments: the user's.
        let custom = r#"{"mcpServers":{"novapaper":{"command":"/x/novapaper","args":["--mcp"]}}}"#;
        std::fs::write(&f, custom).unwrap();
        assert_eq!(home.sync()[0].status, Status::Custom);
        assert_eq!(read(&f), custom);
        // Same arguments, but another program: the user's.
        let other =
            r#"{"mcpServers":{"novapaper":{"command":"/usr/bin/npx","args":["--mcp-attach"]}}}"#;
        std::fs::write(&f, other).unwrap();
        assert_eq!(home.sync()[0].status, Status::Custom);
        assert_eq!(read(&f), other);
        // An older Novapaper executable: updated, other fields of the entry kept.
        std::fs::write(
            &f,
            r#"{"mcpServers":{"novapaper":{"type":"stdio","command":"/old/Novapaper.app/Contents/MacOS/novapaper","args":["--mcp-attach"],"env":{"A":"1"}}}}"#,
        )
        .unwrap();
        assert_eq!(home.sync()[0].status, Status::Updated);
        let v = parsed(&f);
        assert_eq!(v["mcpServers"]["novapaper"]["command"], json!(exe()));
        assert_eq!(v["mcpServers"]["novapaper"]["env"]["A"], "1");
        assert_eq!(home.sync()[0].status, Status::Registered);
    }

    #[test]
    fn the_entry_from_before_the_renaming_moves_to_the_new_name() {
        let home = Home::new();
        let f = home.claude();
        let old = r#"{"command":"/Applications/Quire.app/Contents/MacOS/quire","args":["--mcp-attach"],"env":{"A":"1"}}"#;
        std::fs::write(
            &f,
            format!(r#"{{"mcpServers":{{"a":{{"command":"x"}},"quire":{old},"z":2}},"b":3}}"#),
        )
        .unwrap();
        assert_eq!(home.sync()[0].status, Status::Updated);
        let v = parsed(&f);
        assert!(v["mcpServers"].get("quire").is_none());
        assert_eq!(v["mcpServers"]["novapaper"]["command"], json!(exe()));
        assert_eq!(v["mcpServers"]["novapaper"]["env"]["A"], "1");
        assert_eq!((&v["mcpServers"]["z"], &v["b"]), (&json!(2), &json!(3)));
        assert_eq!(home.sync()[0].status, Status::Registered);

        // Both names (the old app ran again): only the new one stays.
        let ours = entry(&exe(), Flavor::ClaudeCode);
        std::fs::write(
            &f,
            format!(r#"{{"mcpServers":{{"novapaper":{ours},"quire":{old}}}}}"#),
        )
        .unwrap();
        assert_eq!(home.sync()[0].status, Status::Updated);
        assert_eq!(parsed(&f), json!({ "mcpServers": { "novapaper": ours } }));

        // The user's own entry of the old name stays next to ours.
        let own = r#"{"mcpServers":{"quire":{"command":"/x/quire","args":["--mcp"]}}}"#;
        std::fs::write(&f, own).unwrap();
        assert_eq!(home.sync()[0].status, Status::Added);
        let v = parsed(&f);
        assert_eq!(v["mcpServers"]["quire"]["args"], json!(["--mcp"]));
        assert!(v["mcpServers"]["novapaper"].is_object());
    }

    #[test]
    fn backup_is_kept_from_before_the_first_change() {
        let home = Home::new();
        let f = home.claude();
        std::fs::write(&f, r#"{"a":1}"#).unwrap();
        home.sync();
        let backup = home.path().join(".claude.json.quire-backup");
        assert_eq!(read(&backup), r#"{"a":1}"#);
        std::fs::write(&f, r#"{"a":2}"#).unwrap();
        assert_eq!(home.sync()[0].status, Status::Added);
        assert_eq!(read(&backup), r#"{"a":1}"#);
        let names: Vec<_> = std::fs::read_dir(home.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.iter().all(|n| !n.contains("tmp")), "{names:?}");
    }

    #[test]
    fn file_changed_meanwhile_starts_over() {
        let home = Home::new();
        let f = home.path().join("c.json");
        std::fs::write(&f, r#"{"n":0}"#).unwrap();
        let ours = entry(&exe(), Flavor::ClaudeDesktop);
        let mut n = 0;
        let mut hook = || {
            n += 1;
            if n == 1 {
                std::fs::write(&f, r#"{"n":1}"#).unwrap();
            }
        };
        assert_eq!(register_file(&f, &ours, false, &mut hook), Status::Added);
        let v = parsed(&f);
        assert_eq!(v["n"], 1);
        assert!(v["mcpServers"]["novapaper"].is_object());
        std::fs::write(&f, r#"{"n":0}"#).unwrap();
        let mut k = 0;
        let mut always = || {
            k += 1;
            std::fs::write(&f, format!(r#"{{"n":{}}}"#, k + 10)).unwrap();
        };
        assert_eq!(register_file(&f, &ours, false, &mut always), Status::Busy);
        assert_eq!(k, 3);
        assert_eq!(read(&f), r#"{"n":13}"#);
    }

    #[cfg(unix)]
    #[test]
    fn keeps_permissions_and_writes_through_symlinks() {
        use std::os::unix::fs::PermissionsExt;
        let home = Home::new();
        let real = home.path().join("dotfiles");
        std::fs::create_dir_all(&real).unwrap();
        let target = real.join("claude.json");
        std::fs::write(&target, "{}").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link = home.claude();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert_eq!(home.sync()[0].status, Status::Added);
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(read(&target).contains("--mcp-attach"));
        let mode = std::fs::metadata(&target).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn opt_out_removes_only_exact_entries() {
        let home = Home::new();
        assert!(auto_register(&home.settings()));
        std::fs::write(home.claude(), r#"{"x":1,"mcpServers":{"a":1}}"#).unwrap();
        let c = home.desktop();
        std::fs::create_dir_all(&c.marker).unwrap();
        let custom = r#"{"mcpServers":{"novapaper":{"command":"u","args":["--mcp"]}}}"#;
        std::fs::write(&c.file, custom).unwrap();
        assert_eq!(home.sync()[0].status, Status::Added);
        home.set_auto_register(false);
        assert!(!auto_register(&home.settings()));
        let r = home.sync();
        assert_eq!(r[0].status, Status::Removed);
        assert_eq!(r[1].status, Status::Custom);
        assert_eq!(read(&home.claude()), r#"{"x":1,"mcpServers":{"a":1}}"#);
        assert_eq!(read(&c.file), custom);
        // Off stays off: nothing is added again.
        assert_eq!(home.sync()[0].status, Status::NotRegistered);
        home.set_auto_register(true);
        assert_eq!(home.sync()[0].status, Status::Added);
    }

    #[test]
    fn removal_handles_every_position() {
        let ours = entry(&exe(), Flavor::ClaudeDesktop);
        let e = serde_json::to_string(&ours).unwrap();
        for (before, after) in [
            (
                format!(r#"{{"mcpServers":{{"novapaper":{e}}}}}"#),
                r#"{"mcpServers":{}}"#,
            ),
            (
                format!(r#"{{"mcpServers":{{"novapaper":{e},"b":2}}}}"#),
                r#"{"mcpServers":{"b":2}}"#,
            ),
            (
                format!(r#"{{"mcpServers":{{"a":1, "novapaper":{e}}}}}"#),
                r#"{"mcpServers":{"a":1}}"#,
            ),
        ] {
            let (text, status) = unregister_text(&before, &ours).unwrap();
            assert_eq!(status, Status::Removed);
            assert_eq!(text, after);
        }
    }

    #[test]
    fn scanner_handles_strings_with_brackets_and_escapes() {
        let text = r#" { "a\"}" : "x}]\\" , "b":[1,{"c":"]"}], "c" : -1.5e3 , "d":null } "#;
        let obj = scan_object(text, 1).unwrap();
        let keys: Vec<&str> = obj.members.iter().map(|m| m.key.as_str()).collect();
        assert_eq!(keys, ["a\"}", "b", "c", "d"]);
        assert_eq!(&text[obj.members[2].value.clone()], "-1.5e3");
        assert_eq!(&text[obj.members[1].value.clone()], r#"[1,{"c":"]"}]"#);
    }

    #[test]
    fn blocked_runs() {
        assert_eq!(blocked_reason(&exe()), None);
        assert_eq!(
            blocked_reason(Path::new("C:\\Program Files\\Novapaper\\novapaper.exe")),
            None
        );
        for p in [
            "/Users/a/quire/target/debug/quire",
            "/Users/a/quire/target/release/bundle/macos/Novapaper.app/Contents/MacOS/novapaper",
            "/Volumes/Novapaper/Novapaper.app/Contents/MacOS/novapaper",
            "/private/var/folders/x/AppTranslocation/1/d/Novapaper.app/Contents/MacOS/novapaper",
            "C:\\src\\target\\release\\novapaper.exe",
        ] {
            assert!(blocked_reason(Path::new(p)).is_some(), "{p}");
        }
        assert!(is_our_exe("C:\\Program Files\\Novapaper\\Novapaper.EXE"));
        assert!(!is_our_exe("/usr/bin/novapaperx"));
    }
}
