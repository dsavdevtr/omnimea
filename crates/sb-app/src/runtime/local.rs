//! A shell on this computer (desktops): PowerShell on Windows, the user's login shell elsewhere,
//! on a pseudo-terminal (ConPTY, pty). Its output and its end go to the same events as an SSH
//! session's. Reads, writes and waits are blocking, so each has its own thread.

use super::TermEvent;
use crate::{Error, Result};
use base64ct::Encoding;
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::io::{Read, Write};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

type Shared<T> = Arc<Mutex<T>>;

pub(super) struct Local {
    pub(super) writer: Shared<Box<dyn Write + Send>>,
    master: Shared<Option<Box<dyn MasterPty + Send>>>,
    killer: Box<dyn ChildKiller + Send + Sync>,
}

fn failed(e: impl std::fmt::Display) -> Error {
    Error::Invalid(format!("local terminal: {e}"))
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn size(cols: u32, rows: u32) -> PtySize {
    PtySize { rows: rows.clamp(1, 1000) as u16, cols: cols.clamp(1, 1000) as u16, pixel_width: 0, pixel_height: 0 }
}

/// PSReadLine before 2.1 (Windows PowerShell 5.1) turns Ctrl+C into a letter of the layout the
/// console started with ("Ctrl+с"), whatever the terminal sends: those chords get the functions
/// of their Latin keys, or an empty handler where the Latin key has none, as it does not type
/// (2.0 has no Ignore function).
/// A handler of the user's own (a script block) is not copied: its chord stays as it was.
// shortcut: the Russian layout only; other non-Latin layouts would need ToUnicodeEx per layout.
const PSREADLINE_CYRILLIC: &str = "$m = Get-Module PSReadLine; \
if (-not $m) { $m = Import-Module PSReadLine -PassThru -ErrorAction SilentlyContinue }; \
if ($m -and $m.Version -lt [version]'2.1') { $ru = 'фисвуапршолдьтщзйкыегмцчня'; $b = @{}; \
Get-PSReadLineKeyHandler -Bound | Where-Object { $_.Key -cmatch '^Ctrl\\+[a-z]$' } | ForEach-Object { $b[$_.Key] = $_.Function }; \
for ($i = 0; $i -lt 26; $i++) { $f = $b['Ctrl+' + [char](97 + $i)]; $c = 'Ctrl+' + $ru[$i]; \
try { if ($f) { Set-PSReadLineKeyHandler -Chord $c -Function $f -ErrorAction Stop } \
else { Set-PSReadLineKeyHandler -Chord $c -ScriptBlock {} -ErrorAction Stop } } catch {} } }";

/// PowerShell 7 (pwsh) when it is installed (its PSReadLine reads keys right), else Windows PowerShell.
fn powershell() -> CommandBuilder {
    let pwsh = std::env::var_os("PATH")
        .and_then(|p| std::env::split_paths(&p).map(|d| d.join("pwsh.exe")).find(|f| f.is_file()));
    let mut c = CommandBuilder::new(pwsh.as_deref().unwrap_or("powershell.exe".as_ref()));
    c.arg("-NoLogo");
    if pwsh.is_none() {
        let utf16: Vec<u8> = PSREADLINE_CYRILLIC.encode_utf16().flat_map(u16::to_le_bytes).collect();
        c.args(["-NoExit", "-EncodedCommand", &base64ct::Base64::encode_string(&utf16)]);
    }
    c
}

fn shell() -> CommandBuilder {
    let mut c = if cfg!(windows) { powershell() } else { CommandBuilder::new_default_prog() };
    if let Some(home) = std::env::home_dir() {
        c.cwd(home);
    }
    c.env("TERM", "xterm-256color");
    c.env("COLORTERM", "truecolor");
    c
}

pub(super) fn open(cols: u32, rows: u32, events: impl Fn(TermEvent) + Send + 'static) -> Result<Local> {
    let pair = native_pty_system().openpty(size(cols, rows)).map_err(failed)?;
    let mut child = pair.slave.spawn_command(shell()).map_err(failed)?;
    drop(pair.slave); // the shell holds the other end alone: its exit ends the output
    let killer = child.clone_killer();
    let mut reader = pair.master.try_clone_reader().map_err(failed)?;
    let writer = pair.master.take_writer().map_err(failed)?;
    let master = Arc::new(Mutex::new(Some(pair.master)));

    let (exit_tx, exit_rx) = mpsc::channel();
    let m = master.clone();
    std::thread::spawn(move || {
        let code = child.wait().ok().map(|s| s.exit_code());
        let _ = exit_tx.send(code);
        // ConPTY keeps the output open after the shell ends, until the pseudo-console closes:
        // closed once its last output has had time to come through.
        std::thread::sleep(Duration::from_millis(300));
        lock(&m).take();
    });
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => events(TermEvent::Data { bytes: buf[..n].to_vec() }),
            }
        }
        let exit = exit_rx.recv_timeout(Duration::from_secs(2)).ok().flatten();
        events(TermEvent::Closed { exit });
    });
    Ok(Local { writer: Arc::new(Mutex::new(writer)), master, killer })
}

/// Blocking: the caller runs it off the async threads.
pub(super) fn write(writer: &Mutex<Box<dyn Write + Send>>, bytes: &[u8]) -> Result<()> {
    let mut w = lock(writer);
    w.write_all(bytes)?;
    Ok(w.flush()?)
}

impl Local {
    pub(super) fn resize(&self, cols: u32, rows: u32) -> Result<()> {
        match lock(&self.master).as_ref() {
            Some(m) => m.resize(size(cols, rows)).map_err(failed),
            None => Ok(()),
        }
    }

    pub(super) fn close(mut self) {
        let _ = self.killer.kill();
        lock(&self.master).take();
    }
}
