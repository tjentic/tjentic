//! A terminal of a case's own, on every system: it runs one program, shows what the program draws
//! and takes keys.

use std::{
    io::{Read as _, Write},
    num::NonZeroU16,
    process::Command,
    sync::{Arc, Mutex},
    thread,
};

use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use vt100::{Callbacks, Parser, Screen};

const ROWS: NonZeroU16 = NonZeroU16::new(50).unwrap();
const COLUMNS: NonZeroU16 = NonZeroU16::new(160).unwrap();

type Input = Arc<Mutex<Box<dyn Write + Send>>>;

/// The program ends with it.
pub(super) struct Terminal {
    /// Closes the terminal once dropped.
    master: Option<Box<dyn MasterPty + Send>>,
    child: Box<dyn Child + Send + Sync>,
    input: Input,
    shown: Arc<Mutex<Parser<Answers>>>,
}

/// Answers what a program asks its terminal, which clients wait for as they start, and Windows'
/// console before it runs one.
struct Answers(Input);

impl Callbacks for Answers {
    fn unhandled_csi(
        &mut self,
        screen: &mut Screen,
        prefix: Option<u8>,
        _: Option<u8>,
        params: &[&[u16]],
        asked: char,
    ) {
        let answer = match (prefix, params, asked) {
            (None, [[6]], 'n') => {
                let (row, column) = screen.cursor_position();
                format!("\x1b[{};{}R", row + 1, column + 1)
            }
            // What it can do: nothing beyond a VT220.
            (None, _, 'c') => "\x1b[?62c".to_owned(),
            _ => return,
        };
        // The terminal may be closing.
        let _ = self.0.lock().unwrap().write_all(answer.as_bytes());
    }
}

impl Terminal {
    /// Run `command`, whose output and input the terminal takes over.
    pub(super) fn run(command: &Command) -> Self {
        let size = PtySize {
            rows: ROWS.get(),
            cols: COLUMNS.get(),
            pixel_width: 0,
            pixel_height: 0,
        };
        let pair = native_pty_system().openpty(size).unwrap();
        let mut program = CommandBuilder::new(command.get_program());
        program.args(command.get_args());
        for (name, value) in command.get_envs() {
            match value {
                Some(value) => program.env(name, value),
                None => program.env_remove(name),
            }
        }
        program.env("TERM", "xterm-256color");
        if let Some(folder) = command.get_current_dir() {
            program.cwd(folder);
        }
        let mut output = pair.master.try_clone_reader().unwrap();
        let input = Arc::new(Mutex::new(pair.master.take_writer().unwrap()));
        let answers = Answers(Arc::clone(&input));
        let parser = Parser::new_with_callbacks(ROWS, COLUMNS, 0, answers);
        let shown = Arc::new(Mutex::new(parser));
        let drawn = Arc::clone(&shown);
        thread::spawn(move || {
            let mut bytes = [0; 8192];
            // It fails once the program has gone, on Linux.
            while let Ok(read @ 1..) = output.read(&mut bytes) {
                drawn.lock().unwrap().process(&bytes[..read]);
            }
        });
        let child = pair.slave.spawn_command(program).unwrap();
        Self {
            master: Some(pair.master),
            child,
            input,
            shown,
        }
    }

    /// What it shows.
    pub(super) fn screen(&self) -> String {
        self.shown.lock().unwrap().screen().contents()
    }

    /// Press the keys that send `text`.
    pub(super) fn press(&self, text: &str) {
        let mut input = self.input.lock().unwrap();
        input.write_all(text.as_bytes()).unwrap();
        input.flush().unwrap();
    }
}

impl Drop for Terminal {
    /// Close it, as a user closes a tab, and wait for the program, which ends then.
    fn drop(&mut self) {
        let _ = self.child.kill();
        drop(self.master.take());
        let _ = self.child.wait();
    }
}
