//! A Bash command, read without running it: the files it writes and the commands it runs.
//!
//! What only the running shell could tell, such as a path from a command's output, is left out
//! rather than guessed.

use std::{
    collections::{HashMap, HashSet},
    mem,
    path::{Component, Path, PathBuf},
};

use brush_parser::{
    Parser, ParserOptions,
    ast::{
        AndOr, AndOrList, Assignment, AssignmentName, AssignmentValue, Command,
        CommandPrefixOrSuffixItem, CompoundCommand, CompoundList, CompoundListItem, FunctionBody,
        IoFileRedirectKind, IoFileRedirectTarget, IoRedirect, Pipeline, SeparatorOperator,
        SimpleCommand,
    },
    word::{self, Parameter, ParameterExpr, TildeExpr, WordPiece, WordPieceWithSource},
};

use crate::{domain::standards::step::StrExt as _, worktree::PathExt as _};

/// A word of a command, or `None` where only the shell could tell it.
pub type Word = Option<String>;

/// The most commands read in one text, so that nested loops over long lists end.
const LIMIT: usize = 10_000;

/// What a command does, as far as its text tells.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reading {
    /// Each path it writes, in order. One with a wildcard, such as `src/*.rs`, stays as written.
    pub writes: Vec<PathBuf>,
    /// Each command it runs, in order.
    pub runs: Vec<Run>,
    /// Each folder it runs `git commit` in, or the one it starts in where only the shell could
    /// tell.
    pub commits: Vec<PathBuf>,
    /// Whether any of its text is not Bash that TJ can read, so what that does is not here.
    pub unread: bool,
}

/// A command that is run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// The folder it runs in, or `None` where only the shell could tell.
    pub folder: Option<PathBuf>,
    /// Its words, the program first.
    pub words: Vec<Word>,
}

impl Run {
    /// The path `word` names from the folder it runs in.
    pub fn path(&self, word: &str) -> Option<PathBuf> {
        resolved(self.folder.as_deref(), word)
    }
}

/// The path `word` names from `folder`, where Git Bash on Windows writes `C:\work` as `/c/work`.
fn resolved(folder: Option<&Path>, word: &str) -> Option<PathBuf> {
    if cfg!(windows)
        && let Some(path) = word.strip_prefix('/')
        && let (drive, rest) = path.split_once('/').unwrap_or((path, ""))
        && drive.len() == 1
        && drive.starts_with(|drive: char| drive.is_ascii_alphabetic())
    {
        return Some(PathBuf::from(format!("{drive}:/{rest}")));
    }
    if word.is_empty() {
        return None;
    }
    let mut path = PathBuf::new();
    for part in folder.unwrap_or(Path::new("")).join(word).components() {
        // The folder may not exist yet, and leads back all the same. A link leads elsewhere.
        if part == Component::ParentDir && path.file_name().is_some() && !path.is_symlink() {
            path.pop();
        } else {
            path.push(part);
        }
    }
    path.is_absolute().then_some(path)
}

impl Reading {
    /// Read `command` as Bash would run it in `folder`, for the user whose home is `home`. A
    /// command that isn't Bash is only [`Self::unread`].
    pub fn of(command: &str, folder: &Path, home: Option<&Path>) -> Self {
        let mut reader = Reader {
            home,
            started: folder,
            made: HashSet::new(),
            options: ParserOptions::default(),
            scope: Scope {
                folder: Some(folder.to_path_buf()),
                ..Scope::default()
            },
            left: LIMIT,
            reading: Self::default(),
        };
        reader.text(command);
        reader.reading
    }

    /// The writes of an `apply_patch` patch applied in `folder`: each file it adds, updates,
    /// deletes or moves to.
    pub fn of_patch(patch: &str, folder: &Path) -> Self {
        Self {
            writes: patched(patch).map(|file| folder.join(file)).collect(),
            ..Self::default()
        }
    }
}

/// What the shell holds at one point of the text.
#[derive(Clone, Default)]
struct Scope {
    folder: Option<PathBuf>,
    /// The variables the text set; `None` for a value only the shell could tell.
    variables: HashMap<String, Word>,
    functions: HashMap<String, FunctionBody>,
    /// A function's arguments, `$1` first.
    arguments: Vec<Word>,
    /// The variables the function made its own with `local`.
    locals: HashSet<String>,
}

impl Scope {
    /// What holds after this scope or `other`, whichever the shell went through: what differs
    /// between them is only the shell's to tell.
    fn or(mut self, other: &Self) -> Self {
        if self.folder != other.folder {
            self.folder = None;
        }
        if self.arguments != other.arguments {
            self.arguments.clear();
        }
        self.locals.extend(other.locals.iter().cloned());
        let names: HashSet<String> = self
            .variables
            .keys()
            .chain(other.variables.keys())
            .cloned()
            .collect();
        for name in names {
            if self.variables.get(&name) != other.variables.get(&name) {
                self.variables.insert(name, None);
            }
        }
        self
    }

    /// The path `word` names from the folder the shell is in.
    fn path(&self, word: &str) -> Option<PathBuf> {
        resolved(self.folder.as_deref(), word)
    }
}

struct Reader<'a> {
    home: Option<&'a Path>,
    /// The folder the text starts in.
    started: &'a Path,
    /// The folders the text makes.
    made: HashSet<PathBuf>,
    options: ParserOptions,
    scope: Scope,
    /// How many more commands are read.
    left: usize,
    reading: Reading,
}

impl Reader<'_> {
    /// Read `text` as commands of the current shell.
    fn text(&mut self, text: &str) {
        match Parser::new(text.as_bytes(), &self.options).parse_program() {
            Ok(program) => program
                .complete_commands
                .iter()
                .for_each(|list| self.list(list)),
            Err(_) => self.reading.unread = true,
        }
    }

    /// Do `read` in a shell of its own, whose folder and variables end with it, and return them.
    fn apart(&mut self, read: impl FnOnce(&mut Self)) -> Scope {
        let scope = self.scope.clone();
        read(self);
        mem::replace(&mut self.scope, scope)
    }

    /// Do `read`, which the shell may skip.
    fn perhaps(&mut self, read: impl FnOnce(&mut Self)) {
        let after = self.apart(read);
        self.scope = mem::take(&mut self.scope).or(&after);
    }

    fn list(&mut self, list: &CompoundList) {
        for CompoundListItem(chain, separator) in &list.0 {
            if self.left == 0 {
                return;
            }
            match separator {
                SeparatorOperator::Sequence => self.chain(chain),
                SeparatorOperator::Async => {
                    self.apart(|reader| reader.chain(chain));
                }
            }
        }
    }

    fn chain(&mut self, chain: &AndOrList) {
        self.pipeline(&chain.first);
        let arguments = self.scope.arguments.clone();
        for next in &chain.additional {
            match next {
                // What follows `cd folder &&` runs in it.
                AndOr::And(pipeline) => self.pipeline(pipeline),
                AndOr::Or(pipeline) => self.perhaps(|reader| reader.pipeline(pipeline)),
            }
        }
        // `[ "$1" = -v ] && shift` may have left them.
        if self.scope.arguments != arguments {
            self.scope.arguments.clear();
        }
    }

    fn pipeline(&mut self, pipeline: &Pipeline) {
        if let [command] = pipeline.seq.as_slice() {
            self.command(command);
        } else {
            for command in &pipeline.seq {
                self.apart(|reader| reader.command(command));
            }
        }
    }

    fn command(&mut self, command: &Command) {
        match command {
            Command::Simple(simple) => self.simple(simple),
            Command::Compound(compound, redirects) => {
                for redirect in redirects.iter().flat_map(|list| &list.0) {
                    self.redirect(redirect);
                }
                self.compound(compound);
            }
            Command::Function(function) => {
                self.scope
                    .functions
                    .insert(function.fname.value.clone(), function.body.clone());
            }
        }
    }

    fn compound(&mut self, compound: &CompoundCommand) {
        match compound {
            CompoundCommand::BraceGroup(group) => self.list(&group.list),
            CompoundCommand::Subshell(subshell) => {
                self.apart(|reader| reader.list(&subshell.list));
            }
            CompoundCommand::ForClause(clause) => {
                let values: Vec<Word> = clause
                    .values
                    .iter()
                    .flatten()
                    .map(|value| self.expand(&value.value))
                    .collect();
                let name = &clause.variable_name;
                for value in values.iter().flatten() {
                    if self.left == 0 {
                        return;
                    }
                    let value = Some(value.clone());
                    self.scope.variables.insert(name.clone(), value);
                    self.list(&clause.body.list);
                }
                if values.is_empty() || values.contains(&None) {
                    self.perhaps(|reader| {
                        reader.scope.variables.insert(name.clone(), None);
                        reader.list(&clause.body.list);
                    });
                }
            }
            CompoundCommand::ArithmeticForClause(clause) => {
                self.perhaps(|reader| reader.list(&clause.body.list));
            }
            CompoundCommand::CaseClause(clause) => {
                self.expand(&clause.value.value);
                let branches = clause.cases.iter().filter_map(|case| case.cmd.as_ref());
                self.branches(branches, false);
            }
            CompoundCommand::IfClause(clause) => {
                self.list(&clause.condition);
                let elses = clause.elses.as_deref().unwrap_or_default();
                for condition in elses.iter().filter_map(|branch| branch.condition.as_ref()) {
                    self.perhaps(|reader| reader.list(condition));
                }
                let whole = elses.iter().any(|branch| branch.condition.is_none());
                let bodies = std::iter::once(&clause.then).chain(elses.iter().map(|e| &e.body));
                self.branches(bodies, whole);
            }
            CompoundCommand::WhileClause(clause) | CompoundCommand::UntilClause(clause) => {
                self.list(&clause.0);
                self.perhaps(|reader| reader.list(&clause.1.list));
            }
            CompoundCommand::Coprocess(coprocess) => {
                self.apart(|reader| reader.command(&coprocess.body));
            }
            CompoundCommand::Arithmetic(_) | CompoundCommand::ExtendedTest(_) => {}
        }
    }

    /// Read `branches`, of which the shell takes one, or perhaps none unless they are the
    /// `whole` choice.
    fn branches<'b>(&mut self, branches: impl Iterator<Item = &'b CompoundList>, whole: bool) {
        let mut after = (!whole).then(|| self.scope.clone());
        for branch in branches {
            let scope = self.apart(|reader| reader.list(branch));
            after = Some(match after {
                Some(after) => after.or(&scope),
                None => scope,
            });
        }
        if let Some(after) = after {
            self.scope = after;
        }
    }

    /// Read a redirection, and return the text it gives the command as its input, if any.
    fn redirect(&mut self, redirect: &IoRedirect) -> Option<String> {
        match redirect {
            IoRedirect::File(_, kind, target) => {
                match (kind, target) {
                    (
                        IoFileRedirectKind::Write
                        | IoFileRedirectKind::Append
                        | IoFileRedirectKind::Clobber,
                        IoFileRedirectTarget::Filename(file),
                    ) => {
                        let file = self.expand(&file.value);
                        self.write(file.as_deref());
                    }
                    (_, IoFileRedirectTarget::ProcessSubstitution(_, subshell)) => {
                        self.apart(|reader| reader.list(&subshell.list));
                    }
                    _ => {}
                }
                None
            }
            IoRedirect::OutputAndError(file, _) => {
                let file = self.expand(&file.value);
                self.write(file.as_deref());
                None
            }
            IoRedirect::HereDocument(_, document) => Some(document.doc.value.clone()),
            IoRedirect::HereString(_, word) => self.expand(&word.value),
        }
    }

    fn write(&mut self, file: Option<&str>) {
        self.reading
            .writes
            .extend(file.and_then(|file| self.scope.path(file)));
    }

    fn simple(&mut self, command: &SimpleCommand) {
        self.left = self.left.saturating_sub(1);
        let mut input = None;
        let mut words = Vec::new();
        let mut assigned = Vec::new();
        let alone = command.word_or_name.is_none();
        let mut item =
            |reader: &mut Self, item: &CommandPrefixOrSuffixItem, before: bool| match item {
                CommandPrefixOrSuffixItem::IoRedirect(redirect) => {
                    if let Some(text) = reader.redirect(redirect) {
                        input = Some(text);
                    }
                }
                CommandPrefixOrSuffixItem::Word(word) => words.push(reader.expand(&word.value)),
                CommandPrefixOrSuffixItem::AssignmentWord(assignment, word) => {
                    let (name, value) = reader.assignment(assignment);
                    if alone {
                        // The next assignment sees it. One before a command is that command's.
                        reader.scope.variables.insert(name, value);
                    } else {
                        assigned.push((name, value));
                    }
                    if !before {
                        words.push(reader.expand(&word.value));
                    }
                }
                CommandPrefixOrSuffixItem::ProcessSubstitution(_, subshell) => {
                    reader.apart(|reader| reader.list(&subshell.list));
                    words.push(None);
                }
            };
        for prefix in command.prefix.iter().flat_map(|prefix| &prefix.0) {
            item(self, prefix, true);
        }
        if let Some(name) = &command.word_or_name {
            item(self, &CommandPrefixOrSuffixItem::Word(name.clone()), false);
        }
        for suffix in command.suffix.iter().flat_map(|suffix| &suffix.0) {
            item(self, suffix, false);
        }
        let program = words.first().and_then(Option::as_deref);
        if program == Some("local") {
            let names = words[1..].iter().flatten();
            let unset = names.filter(|name| !name.contains('='));
            assigned.extend(unset.map(|name| (name.clone(), None)));
            let names = assigned.iter().map(|(name, _)| name.clone());
            self.scope.locals.extend(names);
        }
        if program.is_some_and(|program| {
            ["export", "declare", "typeset", "local", "readonly"].contains(&program)
        }) {
            self.scope.variables.extend(assigned);
        }
        self.run(&words, input.as_deref());
    }

    /// The variable an assignment sets, and its value.
    fn assignment(&mut self, assignment: &Assignment) -> (String, Word) {
        let value = match &assignment.value {
            AssignmentValue::Scalar(word) => self.pieces_of(&word.value, true),
            AssignmentValue::Array(items) => {
                for (_, item) in items {
                    self.expand(&item.value);
                }
                None
            }
        };
        let AssignmentName::VariableName(name) = &assignment.name else {
            return (assignment.name.base_name().to_owned(), None);
        };
        let value = if assignment.append {
            let before = self.variable(name);
            before.zip(value).map(|(before, value)| before + &value)
        } else {
            value
        };
        (name.clone(), value)
    }

    fn variable(&self, name: &str) -> Word {
        let folder = |path: Option<&Path>| path.and_then(Path::to_str).map(str::to_owned);
        match (self.scope.variables.get(name), name) {
            (Some(value), _) => value.clone(),
            (None, "HOME") => folder(self.home),
            (None, "PWD") => folder(self.scope.folder.as_deref()),
            (None, _) => None,
        }
    }

    /// The text the shell makes of a word, reading the commands substituted in it.
    fn expand(&mut self, word: &str) -> Word {
        self.pieces_of(word, false)
    }

    /// As [`Self::expand`], for a word whose values the shell doesn't split when `whole`.
    fn pieces_of(&mut self, word: &str, whole: bool) -> Word {
        let pieces = word::parse(word, &self.options).ok()?;
        self.pieces(&pieces, whole)
    }

    fn pieces(&mut self, pieces: &[WordPieceWithSource], whole: bool) -> Word {
        let mut text = Some(String::new());
        for piece in pieces {
            // Each piece is read even after one is unknown, for the commands in it.
            let piece = self.piece(&piece.piece, whole);
            text = text.zip(piece).map(|(text, piece)| text + &piece);
        }
        text
    }

    fn piece(&mut self, piece: &WordPiece, whole: bool) -> Word {
        match piece {
            WordPiece::Text(text) | WordPiece::SingleQuotedText(text) => Some(text.clone()),
            WordPiece::AnsiCQuotedText(text) => (!text.contains('\\')).then(|| text.clone()),
            WordPiece::DoubleQuotedSequence(pieces)
            | WordPiece::GettextDoubleQuotedSequence(pieces) => self.pieces(pieces, true),
            WordPiece::EscapeSequence(escape) => {
                let escaped = escape.strip_prefix('\\').unwrap_or(escape);
                Some(escaped.trim_start_matches('\n').to_owned())
            }
            WordPiece::TildeExpansion(TildeExpr::Home) => self.variable("HOME"),
            WordPiece::ParameterExpansion(ParameterExpr::Parameter {
                parameter,
                indirect: false,
            }) => {
                let value = match parameter {
                    Parameter::Named(name) => self.variable(name),
                    Parameter::Positional(number) => usize::try_from(*number)
                        .ok()
                        .and_then(|number| self.scope.arguments.get(number.checked_sub(1)?))
                        .cloned()
                        .flatten(),
                    _ => None,
                };
                // Bash splits an unquoted value at its spaces, and zsh doesn't.
                value.filter(|value| whole || !value.contains(char::is_whitespace))
            }
            WordPiece::CommandSubstitution(text)
            | WordPiece::BackquotedCommandSubstitution(text) => {
                self.apart(|reader| reader.text(text));
                None
            }
            WordPiece::TildeExpansion(_)
            | WordPiece::ParameterExpansion(_)
            | WordPiece::ArithmeticExpression(_) => None,
        }
    }

    /// Call the function `name` with `arguments`, if the text defined it.
    fn call(&mut self, name: &str, arguments: &[Word]) -> bool {
        // Out of reach of its own body, so one that calls itself is read once.
        let Some(body) = self.scope.functions.remove(name) else {
            return false;
        };
        let outer = self.scope.clone();
        self.scope.arguments = arguments.to_vec();
        self.scope.locals.clear();
        for redirect in body.1.iter().flat_map(|list| &list.0) {
            self.redirect(redirect);
        }
        self.compound(&body.0);
        self.scope.arguments = outer.arguments;
        for name in mem::replace(&mut self.scope.locals, outer.locals) {
            match outer.variables.get(&name) {
                Some(value) => self.scope.variables.insert(name, value.clone()),
                None => self.scope.variables.remove(&name),
            };
        }
        self.scope.functions.insert(name.to_owned(), body);
        true
    }
}

/// A program that runs the command its arguments hold.
struct Wrapper {
    program: &'static str,
    /// Its options that take the next word.
    valued: &'static [&'static str],
    /// How many words of its own come before the command.
    operands: usize,
}

const WRAPPERS: [Wrapper; 12] = [
    Wrapper::new("builtin", &[], 0),
    Wrapper::new("caffeinate", &["-t", "-w"], 0),
    Wrapper::new("command", &[], 0),
    Wrapper::new("env", &["-u", "--unset", "-C", "--chdir"], 0),
    Wrapper::new("exec", &["-a"], 0),
    Wrapper::new("nice", &["-n", "--adjustment"], 0),
    Wrapper::new("nohup", &[], 0),
    Wrapper::new("stdbuf", &["-i", "-o", "-e"], 0),
    Wrapper::new("sudo", &["-u", "-g", "-h", "-p", "-C", "-D"], 0),
    Wrapper::new("time", &["-f", "-o"], 0),
    Wrapper::new("timeout", &["-s", "--signal", "-k", "--kill-after"], 1),
    Wrapper::new(
        "xargs",
        &["-E", "-I", "-J", "-L", "-P", "-R", "-a", "-d", "-n", "-s"],
        0,
    ),
];

impl Wrapper {
    const fn new(program: &'static str, valued: &'static [&'static str], operands: usize) -> Self {
        Self {
            program,
            valued,
            operands,
        }
    }

    /// The command in `arguments`, if they hold one it runs.
    fn command<'a>(&self, arguments: &'a [Word]) -> Option<&'a [Word]> {
        // `command -v git` only says where it is.
        let asks = |word: &Word| matches!(word.as_deref(), Some("-v" | "-V"));
        if self.program == "command" && arguments.first().is_some_and(asks) {
            return None;
        }
        let mut own = self.operands;
        let mut index = 0;
        while let Some(word) = arguments.get(index) {
            let word = word.as_deref().unwrap_or_default();
            if word.starts_with('-') {
                index += usize::from(self.valued.contains(&word));
            } else if word.contains('=') && self.program == "env" {
                // A variable for the command.
            } else if own > 0 {
                own -= 1;
            } else {
                return Some(&arguments[index..]);
            }
            index += 1;
        }
        None
    }
}

/// The words of `arguments` that are neither an option nor the value of one that `takes` the
/// next word.
fn operands(arguments: &[Word], takes: impl Fn(&str) -> bool) -> Vec<Option<&str>> {
    let mut found = Vec::new();
    let mut words = arguments.iter().map(Option::as_deref);
    while let Some(word) = words.next() {
        match word {
            Some("--") => {
                found.extend(words);
                break;
            }
            Some(option) if option.len() > 1 && option.starts_with('-') => {
                if takes(option) {
                    words.next();
                }
            }
            _ => found.push(word),
        }
    }
    found
}

/// The letters of a group of short options, such as `pi` of `-pi`, or `None` for another word.
fn letters(word: &str) -> Option<&str> {
    let letters = word.strip_prefix('-')?;
    (!letters.is_empty() && !letters.starts_with('-')).then_some(letters)
}

/// Whether `word` is `program`'s option to edit files in place, as `-i`, `-pi` and `-i.bak` are.
fn edits_in_place(program: &str, word: &str) -> bool {
    if word == "--in-place" || word.starts_with("--in-place=") {
        return true;
    }
    letters(word).is_some_and(|letters| {
        // A module or folder is written with its option, and may hold an `i`.
        let named =
            letters.starts_with(['M', 'I']) || program == "ruby" && letters.starts_with('r');
        letters.contains('i') && !named
    })
}

/// Whether `word` is an option of an in-place editor followed by code, as `-e` and `-pe` are.
fn takes_code(word: &str) -> bool {
    matches!(word, "--expression" | "--file")
        || letters(word).is_some_and(|letters| {
            letters.ends_with(['e', 'E', 'f']) && !letters.contains(['i', 'M', 'I'])
        })
}

/// Whether `word` is `program`'s option before inline code, as `-c`, `-e` and `-ne` are.
fn precedes_code(program: &str, word: &str) -> bool {
    // The letters it follows, and those that hold their value, which may end in the same letter.
    let (code, valued): (&[char], &[char]) = match program {
        "perl" => (&['e', 'E'], &['I', 'M', 'm']),
        "ruby" => (&['e'], &['I', 'W', 'r']),
        "node" => (&['e'], &[]),
        _ => (&['c'], &['W', 'X', 'm']),
    };
    word == "--eval"
        || letters(word)
            .is_some_and(|letters| letters.ends_with(code) && !letters.starts_with(valued))
}

/// The files an `apply_patch` patch adds, updates, deletes or moves to.
fn patched(patch: &str) -> impl Iterator<Item = &str> {
    const HEADERS: [&str; 4] = [
        "*** Add File: ",
        "*** Update File: ",
        "*** Delete File: ",
        "*** Move to: ",
    ];
    patch.lines().filter_map(|line| {
        HEADERS
            .iter()
            .find_map(|header| line.strip_prefix(header))
            .map(str::trim)
    })
}

/// The files a unified diff changes, as it names them: the new one's, or a deleted one's old name.
fn changed(diff: &str) -> impl Iterator<Item = &str> {
    let lines: Vec<&str> = diff.lines().collect();
    // A changed line can look like a header, so a file's is known by the hunk after it.
    let headers = (0..lines.len()).filter_map(move |at| match lines[at..] {
        [old, new, hunk, ..] if hunk.starts_with("@@ ") => {
            Some((old.strip_prefix("--- ")?, new.strip_prefix("+++ ")?))
        }
        _ => None,
    });
    headers.map(|(old, new)| {
        // A time may follow the name, after a tab.
        let name = |text: &'_ str| text.find('\t').unwrap_or(text.len());
        match &new[..name(new)] {
            "/dev/null" => &old[..name(old)],
            new => new,
        }
    })
}

/// The paths in quotes in `code`, when it writes a file: what a script writes is told from one it
/// reads only by running it, so a script that writes counts as writing each.
fn scripted<'c>(program: &str, code: &'c str) -> Vec<&'c str> {
    const MODES: [&str; 10] = ["w", "wb", "wt", "w+", "a", "ab", "a+", "x", ">", ">>"];
    // As calls, since text is copied and replaced too.
    const CALLS: [&str; 14] = [
        "write",
        "appendFile",
        "copyFile",
        "cpSync(",
        "shutil.copy",
        "shutil.move(",
        "FileUtils.cp",
        "FileUtils.mv(",
        "os.rename(",
        "fs.rename(",
        "promises.rename(",
        "File.rename(",
        "renameSync(",
        "os.replace(",
    ];
    let quotes: Vec<(usize, char)> = code
        .char_indices()
        .filter(|(_, char)| matches!(char, '\'' | '"') || *char == '`' && program == "node")
        .collect();
    // Each two neighbouring quotes, so an apostrophe in a comment doesn't hide what follows it.
    let quoted: Vec<&str> = quotes
        .windows(2)
        .filter(|pair| pair[0].1 == pair[1].1)
        .map(|pair| &code[pair[0].0 + 1..pair[1].0])
        .collect();
    let prints = ["stdout.write", "stderr.write"];
    let written = prints
        .iter()
        .fold(code.to_owned(), |code, print| code.replace(print, ""));
    if !CALLS.iter().any(|call| written.contains(call))
        && !quoted.iter().any(|text| MODES.contains(text))
    {
        return Vec::new();
    }
    quoted
        .into_iter()
        .filter(|text| {
            let plain = |char: char| char.is_alphanumeric() || "/._-~@+".contains(char);
            let name = text.rsplit('/').next().unwrap_or_default();
            text.contains(['.', '/'])
                && text.chars().all(plain)
                && name.contains(char::is_alphanumeric)
        })
        .collect()
}

impl Reader<'_> {
    /// Read the command `words`, given `input`, in the folder the shell is in.
    fn run(&mut self, words: &[Word], input: Option<&str>) {
        let Some((Some(program), arguments)) = words.split_first() else {
            return;
        };
        if self.call(program, arguments) {
            return;
        }
        let name = program.program();
        self.reading.runs.push(Run {
            folder: self.scope.folder.clone(),
            words: words.to_vec(),
        });
        match name {
            "cd" | "pushd" => self.enter(arguments),
            "popd" => self.scope.folder = None,
            "mkdir" => {
                let folders = operands(arguments, |option| option == "-m");
                let folders = folders.into_iter().flatten();
                self.made
                    .extend(folders.filter_map(|folder| self.scope.path(folder)));
            }
            "set" => {
                if let Some(at) = arguments
                    .iter()
                    .position(|word| word.as_deref() == Some("--"))
                {
                    // An unknown word may be several. zsh's `${=words}` comes as text.
                    let known = |word: &Word| word.clone().filter(|word| !word.starts_with('$'));
                    let words = arguments[at + 1..].iter().map_while(known);
                    self.scope.arguments = words.map(Some).collect();
                }
            }
            "shift" => {
                let count = arguments.first().map_or(Some(1), |count| {
                    count.as_deref().and_then(|count| count.parse().ok())
                });
                let held = &mut self.scope.arguments;
                held.drain(..count.unwrap_or(held.len()).min(held.len()));
            }
            "read" | "unset" | "mapfile" | "readarray" => {
                for variable in operands(arguments, |_| false).into_iter().flatten() {
                    self.scope.variables.insert(variable.to_owned(), None);
                }
            }
            "bash" | "sh" | "zsh" | "dash" => self.shell(arguments, input),
            "tee" => self.write_each(operands(arguments, |_| false)),
            "touch" => self.write_each(operands(arguments, |option| {
                matches!(option, "-d" | "-r" | "-t")
            })),
            "cp" | "mv" => self.put(arguments),
            "git" => self.git(arguments, input),
            "patch" => match operands(arguments, |option| {
                matches!(option, "-i" | "-d" | "-p" | "-o" | "-r")
            })
            .first()
            {
                Some(file) => self.write(*file),
                None => self.diff(input),
            },
            "apply_patch" => {
                let patch = arguments.first().and_then(Option::as_deref).or(input);
                for file in patch.into_iter().flat_map(patched) {
                    self.write(Some(file));
                }
            }
            "sed" | "perl" | "ruby"
                if arguments
                    .iter()
                    .flatten()
                    .any(|word| edits_in_place(name, word)) =>
            {
                let code = arguments.iter().flatten().any(|word| {
                    takes_code(word)
                        || word.starts_with("--expression=")
                        || word.starts_with("--file=")
                });
                // BSD's `-i ''` gives the backup's ending as a word of its own.
                let files = operands(arguments, takes_code)
                    .into_iter()
                    .filter(|file| *file != Some(""));
                self.write_each(files.skip(usize::from(!code)));
            }
            "node" | "perl" | "ruby" => self.script(name, arguments, input),
            _ if name.starts_with("python") => self.script(name, arguments, input),
            _ => {
                let wrapper = WRAPPERS.iter().find(|wrapper| wrapper.program == name);
                if let Some(command) = wrapper.and_then(|wrapper| wrapper.command(arguments)) {
                    self.run(command, input);
                }
            }
        }
    }

    fn write_each<'w>(&mut self, files: impl IntoIterator<Item = Option<&'w str>>) {
        for file in files {
            self.write(file);
        }
    }

    /// `cd`, whose operand names the folder, or the home without one.
    fn enter(&mut self, arguments: &[Word]) {
        self.scope.folder = match operands(arguments, |_| false).first() {
            None => self.home.map(Path::to_path_buf),
            Some(Some("-") | None) => None,
            Some(Some(folder)) => self.scope.path(folder),
        };
    }

    /// A shell of its own, whose commands are the word after `-c`, or its input without a script.
    fn shell(&mut self, arguments: &[Word], input: Option<&str>) {
        let given = arguments.iter().position(|word| {
            word.as_deref()
                .and_then(letters)
                .is_some_and(|letters| letters.contains('c'))
        });
        let text = match given {
            Some(at) => operands(&arguments[at + 1..], |option| option == "-o")
                .first()
                .copied()
                .flatten(),
            None => input.filter(|_| operands(arguments, |option| option == "-o").is_empty()),
        };
        if let Some(text) = text {
            self.apart(|reader| {
                reader.scope.functions.clear();
                reader.scope.arguments.clear();
                reader.text(text);
            });
        }
    }

    /// `cp`, `mv` and `git mv`: the file made, or one for each source put in a folder.
    fn put(&mut self, arguments: &[Word]) {
        let mut named = operands(arguments, |option| {
            matches!(option, "-t" | "--target-directory" | "-S" | "--suffix")
        });
        let folder = arguments.iter().enumerate().find_map(|(at, word)| {
            let word = word.as_deref()?;
            match word.strip_prefix("--target-directory=") {
                Some(folder) => Some(Some(folder)),
                None if matches!(word, "-t" | "--target-directory") => {
                    Some(arguments.get(at + 1).and_then(Option::as_deref))
                }
                None => None,
            }
        });
        let into = folder.is_some();
        let Some(target) = folder.or_else(|| named.pop()).flatten() else {
            return;
        };
        let Some(path) = self.scope.path(target) else {
            return;
        };
        if into
            || named.len() > 1
            || target.ends_with('/')
            || path.is_dir()
            || self.made.contains(&path)
        {
            let files = named.iter().flatten().filter_map(|source| {
                let name = Path::new(source).file_name()?;
                Some(path.join(name))
            });
            self.reading.writes.extend(files);
        } else {
            self.reading.writes.push(path);
        }
    }

    fn git(&mut self, arguments: &[Word], input: Option<&str>) {
        let started = self.scope.folder.clone();
        let mut words = arguments.iter();
        while let Some(word) = words.next() {
            match word.as_deref() {
                Some("-C") => {
                    let folder = words.next().and_then(Option::as_deref);
                    self.scope.folder = folder.and_then(|folder| self.scope.path(folder));
                }
                Some("-c" | "--git-dir" | "--work-tree" | "--namespace") => {
                    words.next();
                }
                Some(option) if option.starts_with('-') => {}
                Some("commit") => {
                    let mut folder = self.scope.folder.as_deref().unwrap_or(self.started);
                    if self.made.contains(folder) {
                        // One the text makes is in the repository of the folder it is made in.
                        let there = folder.ancestors().find(|above| above.exists());
                        folder = there.unwrap_or(folder);
                    }
                    self.reading.commits.push(folder.to_path_buf());
                    break;
                }
                Some("mv") => {
                    self.put(words.as_slice());
                    break;
                }
                Some("apply") => {
                    // A patch names its files from the repository's root, wherever Git runs.
                    if let Some(folder) = &self.scope.folder {
                        let root = folder.repository().unwrap_or(folder).to_path_buf();
                        self.scope.folder = Some(root);
                    }
                    self.diff(input);
                    break;
                }
                _ => break,
            }
        }
        self.scope.folder = started;
    }

    /// Write the files the unified diff `input` changes, named without Git's `a/` or `b/`.
    fn diff(&mut self, input: Option<&str>) {
        for file in input.into_iter().flat_map(changed) {
            let file = ["a/", "b/"]
                .iter()
                .find_map(|prefix| file.strip_prefix(prefix))
                .unwrap_or(file);
            self.write(Some(file));
        }
    }

    /// Python, Node, Ruby or Perl: the code after `-c` or `-e`, or its input without a script.
    fn script(&mut self, program: &str, arguments: &[Word], input: Option<&str>) {
        let given = arguments.iter().position(|word| {
            word.as_deref()
                .is_some_and(|word| precedes_code(program, word))
        });
        let code = match given {
            Some(at) => arguments.get(at + 1).and_then(Option::as_deref),
            None => input.filter(|_| {
                let script = operands(arguments, |option| matches!(option, "-W" | "-X" | "-r"));
                // The code's own arguments follow a `-`.
                script.first().is_none_or(|word| *word == Some("-"))
            }),
        };
        for file in code.into_iter().flat_map(|code| scripted(program, code)) {
            self.write(Some(file));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = if cfg!(windows) { "C:\\home" } else { "/home" };
    const WORK: &str = if cfg!(windows) { "C:\\work" } else { "/work" };

    fn read(command: &str) -> Reading {
        Reading::of(command, Path::new(WORK), Some(Path::new(HOME)))
    }

    /// The paths `command` writes, those in the folder it starts in shown from there.
    fn writes(command: &str) -> Vec<String> {
        read(command)
            .writes
            .iter()
            .map(|path| {
                let path = path.strip_prefix(WORK).unwrap_or(path);
                path.to_str().unwrap().replace('\\', "/")
            })
            .collect()
    }

    fn check(cases: &[(&str, &[&str])]) {
        for (command, expected) in cases {
            assert_eq!(writes(command), *expected, "{command}");
        }
    }

    #[test]
    fn redirections_and_the_programs_that_write_are_read() {
        check(&[
            ("echo a > x.rs", &["x.rs"]),
            ("echo a >> x.rs 2>err.log", &["x.rs", "err.log"]),
            ("echo a >| x.rs", &["x.rs"]),
            ("make &> out.log", &["out.log"]),
            ("make 2>&1 < in.txt", &[]),
            ("cat > 'a b.md' <<'EOF'\n> not.a.redirect\nEOF", &["a b.md"]),
            ("make | tee -a one.log two.log", &["one.log", "two.log"]),
            ("make > >(tee log.txt)", &["log.txt"]),
            ("touch -d yesterday a.rs b.rs", &["a.rs", "b.rs"]),
            ("cp a.rs b.rs", &["b.rs"]),
            ("cp a/x.rs y.rs src/", &["src/x.rs", "src/y.rs"]),
            ("mv -t src a/x.rs", &["src/x.rs"]),
            ("git -C sub mv a.rs b.rs", &["sub/b.rs"]),
            ("mkdir -p a/new && cp x.rs a/new", &["a/new/x.rs"]),
            ("bash.exe -c 'echo > x.rs'", &["x.rs"]),
        ]);
    }

    #[test]
    fn an_edit_in_place_writes_its_files_and_not_its_script() {
        check(&[
            ("sed -i 's/a.rs/b.rs/' x.rs y.rs", &["x.rs", "y.rs"]),
            ("sed -i '' -e 's/a/b/' x.rs", &["x.rs"]),
            ("sed -i '' 's/a/b/' x.rs", &["x.rs"]),
            ("sed -Ei.bak 's/a/b/' x.rs", &["x.rs"]),
            ("sed --in-place 's/a/b/' x.rs", &["x.rs"]),
            ("sed -n 's/a/b/p' x.rs", &[]),
            ("perl -0pi -e 's/a/b/' x.rs", &["x.rs"]),
            ("perl -MList::Util -ne 'print' x.rs", &[]),
        ]);
    }

    #[test]
    fn a_patch_from_a_here_document_writes_the_files_it_names() {
        let patch = "--- a/x.rs\n+++ b/x.rs\n@@ -1 +1 @@\n--- old\n+++ new\n\
                     --- a/gone.rs\n+++ /dev/null\n@@ -1 +0,0 @@\n-x\n";
        check(&[
            (
                &format!("patch -p1 <<'EOF'\n{patch}EOF"),
                &["x.rs", "gone.rs"],
            ),
            (
                &format!("git apply <<'EOF'\n{patch}EOF"),
                &["x.rs", "gone.rs"],
            ),
            ("patch x.rs < fix.patch", &["x.rs"]),
            (
                "apply_patch <<'EOF'\n*** Begin Patch\n*** Add File: a.rs\n+x\n\
                 *** Update File: b.rs\n*** Move to: c.rs\n@@\n-x\n+*** Delete File: no.rs\n\
                 *** Delete File: d.rs\n*** End Patch\nEOF",
                &["a.rs", "b.rs", "c.rs", "d.rs"],
            ),
        ]);
    }

    #[test]
    fn an_inline_script_that_writes_writes_the_paths_it_names() {
        check(&[
            (
                "python3 - <<'EOF'\n# don't stop\nopen('src/x.rs', 'w').write(\"a, b\")\nEOF",
                &["src/x.rs"],
            ),
            ("python3 -c \"print(open('x.rs').read())\"", &[]),
            ("python3 -c \"import sys; sys.stdout.write('x.rs')\"", &[]),
            ("node -e \"fs.writeFileSync('x.js', '')\"", &["x.js"]),
            ("perl -e 'open(F, \">\", \"x.pl\")'", &["x.pl"]),
            ("ruby -e 'File.write(\"x.rb\", \"\")'", &["x.rb"]),
            ("python3 - src <<'EOF'\nopen('x.rs', 'w')\nEOF", &["x.rs"]),
            (
                "python3 <<'EOF'\nopen('x.rs', 'w').write('see `y.rs`')\nEOF",
                &["x.rs"],
            ),
            ("python3 tool.py <<'EOF'\n'x.rs' 'w'\nEOF", &[]),
            ("python3 -E -Wignore -c \"open('x.rs', 'w')\"", &["x.rs"]),
            (
                "perl -MFile::Basename -e 'open(F, \">\", \"x.pl\")'",
                &["x.pl"],
            ),
            ("ruby -rdate -e 'File.write(\"x.rb\", \"\")'", &["x.rb"]),
            ("python3 -Ic \"open('x.rs', 'w')\"", &["x.rs"]),
            ("perl -We 'open(F, \">\", \"x.pl\")'", &["x.pl"]),
            ("node -e \"fs.appendFileSync('x.js', '')\"", &["x.js"]),
            (
                "python3 -c \"shutil.copy('a.rs', 'b.rs')\"",
                &["a.rs", "b.rs"],
            ),
            (
                "python3 -c \"os.replace('a.rs', 'b.rs')\"",
                &["a.rs", "b.rs"],
            ),
            (
                "python3 -c \"os.rename('a.rs', 'b.rs')\"",
                &["a.rs", "b.rs"],
            ),
            ("python3 -c \"print('x.rs'.replace('.rs', ''))\"", &[]),
            ("python3 -c \"read('x.csv').rename(columns={})\"", &[]),
        ]);
    }

    #[test]
    fn the_folder_and_the_variables_the_text_sets_are_followed() {
        check(&[
            ("cd src && echo > x.rs", &["src/x.rs"]),
            ("cd src || exit 1; echo > x.rs", &["src/x.rs"]),
            (
                "mkdir -p a/b; cd a/b; echo > ../x.rs; cd ../..; echo > y.rs",
                &["a/x.rs", "y.rs"],
            ),
            ("(cd src; echo > x.rs); echo > y.rs", &["src/x.rs", "y.rs"]),
            ("cd src | cat; echo > y.rs", &["y.rs"]),
            (
                "F=src/x.rs; echo > \"$F\"; F+=.bak; echo > $F",
                &["src/x.rs", "src/x.rs.bak"],
            ),
            ("export D=src; echo > ${D}/x.rs", &["src/x.rs"]),
            ("D=src F=$D/x.rs; echo > $F", &["src/x.rs"]),
            (
                "bash -c 'cd src; echo > x.rs'; echo > y.rs",
                &["src/x.rs", "y.rs"],
            ),
            ("bash -o pipefail -lc 'echo > x.rs'", &["x.rs"]),
            ("sh <<'EOF'\necho > x.rs\nEOF", &["x.rs"]),
        ]);
        let home = Path::new(HOME);
        for command in ["echo > ~/x.rs", "echo > $HOME/x.rs", "cd; echo > x.rs"] {
            assert_eq!(read(command).writes, [home.join("x.rs")], "{command}");
        }
    }

    #[test]
    fn what_only_the_shell_could_tell_is_left_out() {
        check(&[
            ("echo > $UNSET", &[]),
            ("echo > \"$(mktemp)\"", &[]),
            ("cd \"$(mktemp -d)\"; echo > x.rs", &[]),
            ("cd - && echo > x.rs", &[]),
            ("F=x.rs; read F; echo > $F", &[]),
            ("F=x.rs; if true; then F=y.rs; fi; echo > $F", &[]),
            ("if true; then cd a; else cd b; fi; echo > x.rs", &[]),
            ("F='a.rs b.rs'; touch $F", &[]),
            ("F=x.rs; F=y.rs make; echo > $F", &["x.rs"]),
            ("echo 'unclosed > x.rs", &[]),
            ("X='a b'; set -- ${=X}; echo > $1", &[]),
        ]);
    }

    #[test]
    fn loops_conditions_functions_and_substitutions_are_read() {
        check(&[
            (
                "for f in a.rs b.rs; do sed -i s/a/b/ $f; done",
                &["a.rs", "b.rs"],
            ),
            ("for f in $(ls); do echo > $f; echo > x.rs; done", &["x.rs"]),
            (
                "for f in $(ls) a.rs $(echo > b.rs); do sed -i s/a/b/ $f; done",
                &["b.rs", "a.rs"],
            ),
            ("while read f; do echo > x.rs; done", &["x.rs"]),
            (
                "if true; then echo > a.rs; elif true; then echo > b.rs; else echo > c.rs; fi",
                &["a.rs", "b.rs", "c.rs"],
            ),
            (
                "case $1 in a) echo > a.rs;; *) echo > b.rs;; esac",
                &["a.rs", "b.rs"],
            ),
            (
                "f() { echo > \"$1\"; f \"$1\"; }; f a.rs; f b.rs",
                &["a.rs", "b.rs"],
            ),
            ("f() { echo > a.rs; }", &[]),
            ("f() { shift; echo > $1; }; f a.rs b.rs", &["b.rs"]),
            ("f() { shift 2; echo > $1; }; f a.rs b.rs c.rs", &["c.rs"]),
            ("f() { if x; then shift; fi; echo > $1; }; f a b", &[]),
            ("f() { [ x ] && shift; echo > $1; }; f a b", &[]),
            ("set -- a.rs b.rs; echo > $2", &["b.rs"]),
            ("set -- a.rs $X b.rs; echo > $1 > $3", &["a.rs"]),
            (
                "F=a.rs; f() { local F=b.rs; echo > $F; }; f; echo > $F",
                &["b.rs", "a.rs"],
            ),
            ("F=a.rs; f() { local F; F=$(ls); }; f; echo > $F", &["a.rs"]),
            ("F=a.rs; f() { F=b.rs; }; f; echo > $F", &["b.rs"]),
            ("echo \"$(echo > a.rs)\" `echo > b.rs`", &["a.rs", "b.rs"]),
            ("{ echo > a.rs; } > b.rs &", &["b.rs", "a.rs"]),
        ]);
    }

    #[test]
    fn nested_loops_over_long_lists_end() {
        let words = "x ".repeat(100);
        let loops = "for a in $W; do ".replace("$W", &words).repeat(8);
        let ends = "; done".repeat(8);

        let reading = read(&format!("{loops} : {ends}"));

        assert_eq!(reading.runs.len(), LIMIT);
    }

    /// The commands `command` runs, an unknown word shown as `?`.
    fn runs(command: &str) -> Vec<String> {
        read(command)
            .runs
            .iter()
            .map(|run| {
                let words = run.words.iter().map(|word| word.as_deref().unwrap_or("?"));
                words.collect::<Vec<_>>().join(" ")
            })
            .collect()
    }

    #[test]
    fn each_command_is_read_as_words_also_behind_a_program_that_runs_another() {
        for (command, expected) in [
            (
                "git commit -m \"$(date)\"",
                &["date", "git commit -m ?"][..],
            ),
            ("A=1 make && ls", &["make", "ls"]),
            ("env -u A B=1 make", &["env -u A B=1 make", "make"]),
            (
                "nice -n 10 cargo test",
                &["nice -n 10 cargo test", "cargo test"],
            ),
            ("timeout 5 ls", &["timeout 5 ls", "ls"]),
            ("command -v git", &["command -v git"]),
            ("ls | xargs git add", &["ls", "xargs git add", "git add"]),
            ("time ls", &["ls"]),
        ] {
            assert_eq!(runs(command), expected, "{command}");
        }
    }

    #[test]
    fn a_commit_is_found_with_the_folder_it_runs_in() {
        let work = Path::new(WORK);
        for (command, folders) in [
            ("git commit -m x", vec![work.to_path_buf()]),
            ("git -C sub -c a=b commit", vec![work.join("sub")]),
            ("cd sub && git add . && git commit", vec![work.join("sub")]),
            // Where only the shell could tell, the folder it starts in stands for it.
            ("git -C \"$(pwd)\" commit", vec![work.to_path_buf()]),
            ("pushd sub; popd; git commit", vec![work.to_path_buf()]),
            ("git.exe -C sub commit", vec![work.join("sub")]),
            (
                "mkdir -p a/b && cd a/b && cd ../.. && git commit",
                vec![work.to_path_buf()],
            ),
            ("git log --grep commit", vec![]),
        ] {
            assert_eq!(read(command).commits, folders, "{command}");
        }
    }

    #[test]
    fn a_text_that_is_not_bash_is_told_from_one_that_does_nothing() {
        for (command, unread) in [
            ("true", false),
            ("ls *.md(N); echo > x.rs", true),
            ("bash -c 'if'", true),
        ] {
            assert_eq!(read(command).unread, unread, "{command}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_path_of_git_bash_is_on_its_drive() {
        for (command, path) in [
            ("echo > /c/work/x.rs", "C:\\work\\x.rs"),
            ("cd /d && echo > x.rs", "D:\\x.rs"),
            ("echo > C:/work/x.rs", "C:\\work\\x.rs"),
        ] {
            assert_eq!(read(command).writes, [Path::new(path)], "{command}");
        }
    }
}
