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

use easy_ext::ext;

use crate::{domain::standards::step::StrExt as ProgramExt, worktree::PathExt as _};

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
    /// tell. Not one in a repository the text starts in a folder it makes, which has no changes
    /// from before it.
    pub commits: Vec<PathBuf>,
    /// Each folder it runs `git push` or `tj review` in, placed as those of [`Self::commits`].
    pub ships: Vec<PathBuf>,
    /// Whether it commits to or pushes a repository whose folder its text doesn't tell, which
    /// [`Self::commits`] and [`Self::ships`] leave out.
    pub unplaced: bool,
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
    /// command that isn't Bash is only [`Self::unread`]. A script it runs by name is read too, where
    /// `scripts` gives the text of that file or the command itself saves it.
    pub fn of(
        command: &str,
        folder: &Path,
        home: Option<&Path>,
        scripts: &dyn Fn(&Path) -> Option<String>,
    ) -> Self {
        let mut reader = Reader {
            home,
            scripts,
            saved: HashMap::new(),
            piped: None,
            passed: None,
            skippable: 0,
            running: Vec::new(),
            started: folder,
            made: HashSet::new(),
            begun: HashSet::new(),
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

    /// What that patch adds to each file.
    pub fn patched(patch: &str, folder: &Path) -> HashMap<PathBuf, String> {
        let mut added: HashMap<PathBuf, String> = HashMap::new();
        // A file that moves has the lines under both its names.
        let mut files: Vec<PathBuf> = Vec::new();
        let mut in_lines = false;
        for line in patch.lines() {
            if let Some(file) = patched(line).next() {
                if in_lines {
                    files.clear();
                }
                in_lines = false;
                files.push(folder.join(file));
            } else {
                in_lines = true;
                if let Some(text) = line.strip_prefix('+') {
                    for file in &files {
                        let known = added.entry(file.clone()).or_default();
                        known.push_str(text);
                        known.push('\n');
                    }
                }
            }
        }
        added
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
        for (name, body) in &other.functions {
            if !self.functions.contains_key(name) {
                self.functions.insert(name.clone(), body.clone());
            }
        }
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
    scripts: &'a dyn Fn(&Path) -> Option<String>,
    /// The text of each file the command saves from its own, and of each script read so far.
    saved: HashMap<PathBuf, String>,
    /// What the command before it in a pipeline gives the next command as its input, where that is
    /// known.
    piped: Option<String>,
    /// What the last command passed on.
    passed: Option<String>,
    /// How many of the parts being read the shell may skip.
    skippable: usize,
    /// The scripts being read, so one that runs itself is read once.
    running: Vec<PathBuf>,
    /// The folder the text starts in.
    started: &'a Path,
    /// The folders the text makes.
    made: HashSet<PathBuf>,
    /// The roots of the repositories the text starts with `git init` in folders it makes.
    begun: HashSet<PathBuf>,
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
        self.skippable += 1;
        let after = self.apart(read);
        self.skippable -= 1;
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
            let mut piped = None;
            for command in &pipeline.seq {
                self.piped = piped;
                self.apart(|reader| reader.command(command));
                piped = self.passed.take();
            }
            self.piped = None;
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
                    .flat_map(|value| self.words(&value.value))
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
            self.skippable += 1;
            let scope = self.apart(|reader| reader.list(branch));
            self.skippable -= 1;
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
            IoRedirect::HereDocument(_, document) => {
                let text = &document.doc.value;
                let pieces = document
                    .requires_expansion
                    .then(|| word::parse_heredoc(text, &self.options).ok())
                    .flatten();
                // What only the shell could tell stays as written, and the rest still counts.
                let expanded = pieces.map(|pieces| {
                    let piece = |piece: &WordPieceWithSource| {
                        let known = self.piece(&piece.piece, true);
                        let written = || text.get(piece.start_index..piece.end_index);
                        known.or_else(|| written().map(str::to_owned))
                    };
                    pieces.iter().filter_map(piece).collect()
                });
                Some(expanded.unwrap_or_else(|| text.clone()))
            }
            IoRedirect::HereString(_, word) => self.expand(&word.value),
        }
    }

    fn write(&mut self, file: Option<&str>) {
        self.reading
            .writes
            .extend(file.and_then(|file| self.scope.path(file)));
    }

    /// The command leaves nothing in `file`. Where the shell may skip it, what the file held still
    /// counts.
    fn empty(&mut self, file: PathBuf) {
        if self.skippable == 0 {
            self.saved.insert(file, String::new());
        }
    }

    fn simple(&mut self, command: &SimpleCommand) {
        self.left = self.left.saturating_sub(1);
        let before = self.reading.writes.len();
        let mut input = self.piped.take();
        // Which of the writes add to what the file held.
        let mut appended = HashSet::new();
        // Whether its output goes to a file.
        let mut kept = false;
        let mut words = Vec::new();
        let mut assigned = Vec::new();
        let alone = command.word_or_name.is_none();
        let mut item =
            |reader: &mut Self, item: &CommandPrefixOrSuffixItem, before: bool| match item {
                CommandPrefixOrSuffixItem::IoRedirect(redirect) => {
                    let first = reader.reading.writes.len();
                    if let Some(text) = reader.redirect(redirect) {
                        input = Some(text);
                    }
                    if matches!(
                        redirect,
                        IoRedirect::File(_, IoFileRedirectKind::Append, _)
                            | IoRedirect::OutputAndError(_, true)
                    ) {
                        appended.extend(first..reader.reading.writes.len());
                    }
                    kept |= match redirect {
                        IoRedirect::File(None | Some(1), _, IoFileRedirectTarget::Filename(_)) => {
                            reader.reading.writes.len() > first
                        }
                        IoRedirect::OutputAndError(..) => true,
                        _ => false,
                    };
                }
                CommandPrefixOrSuffixItem::Word(word) => words.extend(reader.words(&word.value)),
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
        let declares = program.is_some_and(|program| {
            ["export", "declare", "typeset", "local", "readonly"].contains(&program)
        });
        let variables = &mut self.scope.variables;
        // Those set for this command alone, as they were before it.
        let outer: Vec<(String, Option<Word>)> = assigned
            .iter()
            .filter(|_| !declares)
            .map(|(name, _)| (name.clone(), variables.get(name).cloned()))
            .collect();
        variables.extend(assigned);
        let first = self.reading.writes.len();
        self.run(&words, input.as_deref());
        for (name, value) in outer.into_iter().rev() {
            match value {
                Some(value) => self.scope.variables.insert(name, value),
                None => self.scope.variables.remove(&name),
            };
        }
        let program = words.first().and_then(Option::as_deref);
        let copies = match (program.map(ProgramExt::program), words.as_slice()) {
            (Some("cat"), [_]) => true,
            (Some("cat"), [_, Some(input)]) => input == "-",
            (Some("tee"), [_, options @ ..]) => {
                if options.iter().flatten().any(|word| {
                    word == "--append" || letters(word).is_some_and(|group| group.contains('a'))
                }) {
                    appended.extend(first..self.reading.writes.len());
                }
                true
            }
            _ => false,
        };
        if words.is_empty() || matches!(program, Some(":" | "true")) {
            let replaced = |(at, file): (usize, &PathBuf)| {
                (at >= before && at < first && !appended.contains(&at)).then(|| file.clone())
            };
            let writes = self.reading.writes.iter().enumerate();
            let replaced: Vec<PathBuf> = writes.filter_map(replaced).collect();
            for file in replaced {
                self.empty(file);
            }
        }
        // Set last, since a command in its words passes on its own.
        self.passed = None;
        if let Some(text) = input.filter(|_| copies) {
            for (at, file) in self.reading.writes.iter().enumerate().skip(before) {
                let held = appended.contains(&at).then(|| self.text_of(file)).flatten();
                let text = held.unwrap_or_default() + &text;
                self.saved.insert(file.clone(), text);
            }
            self.passed = (!kept).then_some(text);
        }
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

    /// The words the shell makes of `word`: each argument for one that is only `$@`, and else one.
    fn words(&mut self, word: &str) -> Vec<Word> {
        let quoted = match word {
            "\"$@\"" | "\"${@}\"" => true,
            "$@" | "${@}" | "$*" | "${*}" => false,
            _ => return vec![self.expand(word)],
        };
        if self.scope.arguments.is_empty() {
            // Perhaps because only the shell could tell them.
            return vec![None];
        }
        let one = |word: &Word| {
            let word = word.clone();
            word.filter(|word| quoted || !word.contains(char::is_whitespace))
        };
        self.scope.arguments.iter().map(one).collect()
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
    /// Its option that names the folder the command runs in.
    folder: Option<Named>,
}

/// An option by its two names, the short one without its `-`.
type Named = (char, &'static str);

const WRAPPERS: [Wrapper; 12] = [
    Wrapper::new("builtin", &[], 0),
    Wrapper::new("caffeinate", &["-t", "-w"], 0),
    Wrapper::new("command", &[], 0),
    Wrapper::new("env", &["-u", "--unset", "-C", "--chdir"], 0).entering(('C', "--chdir")),
    Wrapper::new("exec", &["-a"], 0),
    Wrapper::new("nice", &["-n", "--adjustment"], 0),
    Wrapper::new("nohup", &[], 0),
    Wrapper::new("stdbuf", &["-i", "-o", "-e"], 0),
    Wrapper::new("sudo", &["-u", "-g", "-h", "-p", "-C", "-D", "--chdir"], 0)
        .entering(('D', "--chdir")),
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
            folder: None,
        }
    }

    const fn entering(mut self, folder: Named) -> Self {
        self.folder = Some(folder);
        self
    }

    /// The words of its own in `arguments` and then the command, if they hold one it runs.
    fn split<'a>(&self, arguments: &'a [Word]) -> Option<(&'a [Word], &'a [Word])> {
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
                return Some(arguments.split_at(index));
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

/// The value `arguments` give the option `named`, beside it or as the next word, if they have it.
fn value(arguments: &[Word], (short, long): Named) -> Option<Word> {
    let own = arguments
        .iter()
        .take_while(|word| word.as_deref() != Some("--"));
    own.enumerate().find_map(|(at, word)| {
        let word = word.as_deref()?;
        let beside = letters(word)
            .and_then(|letters| letters.strip_prefix(short))
            .or_else(|| match word.strip_prefix(long)? {
                "" => Some(""),
                rest => rest.strip_prefix('='),
            })?;
        Some(if beside.is_empty() {
            arguments.get(at + 1).cloned().flatten()
        } else {
            Some(beside.to_owned())
        })
    })
}

/// The letters of a group of short options, such as `pi` of `-pi`, or `None` for another word.
fn letters(word: &str) -> Option<&str> {
    let letters = word.strip_prefix('-')?;
    (!letters.is_empty() && !letters.starts_with('-')).then_some(letters)
}

/// An interpreter's or in-place editor's short options that hold a value, by their letters.
struct Letters {
    /// Those before code or a file of it.
    code: &'static str,
    /// Its long options before the same.
    long: &'static [&'static str],
    /// Its other long options that take the next word.
    named: &'static [&'static str],
    /// The others that take the next word when nothing is written beside them.
    next: &'static str,
    /// The rest, whose value is only what is written beside them, or whose next word is the
    /// script, as Python's `-m` has it.
    beside: &'static str,
}

impl Letters {
    fn of(program: &str) -> Self {
        const NODE: &[&str] = &[
            "--conditions",
            "--env-file",
            "--experimental-loader",
            "--import",
            "--loader",
            "--require",
        ];
        let (code, long, next, beside): (_, &[_], _, _) = match program {
            "sed" => ("ef", &["--expression", "--file"], "", "i"),
            "perl" => ("eE", &[], "I", "CDFMimx"),
            "ruby" => ("e", &[], "CEIr", "FKTWix"),
            "node" => ("e", &["--eval"], "Cr", ""),
            _ => ("c", &[], "WX", "m"),
        };
        Self {
            code,
            long,
            named: if program == "node" { NODE } else { &[] },
            next,
            beside,
        }
    }

    /// The first option of the group `word` that holds a value, with what is written beside it,
    /// which may be more letters.
    fn valued<'w>(&self, word: &'w str) -> Option<(char, &'w str)> {
        let letters = letters(word)?;
        letters.char_indices().find_map(|(at, letter)| {
            let valued = [self.code, self.next, self.beside]
                .iter()
                .any(|letters| letters.contains(letter));
            valued.then(|| (letter, &letters[at + letter.len_utf8()..]))
        })
    }

    /// Whether `arguments` have the option to edit files in place, as `-i`, `-pi` and `-i.bak` do.
    fn edit_in_place(&self, arguments: &[Word]) -> bool {
        arguments.iter().flatten().any(|word| {
            word == "--in-place"
                || word.starts_with("--in-place=")
                || matches!(self.valued(word), Some(('i', _)))
        })
    }

    /// The code after the option `word`, or `None` for another word: what is written beside it,
    /// or nothing where the next word holds it.
    fn code<'w>(&self, word: &'w str) -> Option<&'w str> {
        self.long
            .iter()
            .find_map(|option| match word.strip_prefix(option)? {
                "" => Some(""),
                rest => rest.strip_prefix('='),
            })
            .or_else(|| {
                let (letter, beside) = self.valued(word)?;
                self.code.contains(letter).then_some(beside)
            })
    }

    /// Whether the option `word` takes the next word.
    fn takes_next(&self, word: &str) -> bool {
        self.code(word) == Some("")
            || self.named.contains(&word)
            || matches!(self.valued(word), Some((letter, "")) if self.next.contains(letter))
    }
}

/// The text of a script.
#[ext(StrExt)]
impl str {
    /// The program its first line names to run it, or the shell, which runs one that names none.
    fn interpreter(&self) -> &str {
        let line = self.lines().next().and_then(|line| line.strip_prefix("#!"));
        let words = line.unwrap_or("sh").split_whitespace();
        let mut programs = words.map(ProgramExt::program);
        programs
            .find(|word| *word != "env" && !word.starts_with('-'))
            .unwrap_or("sh")
    }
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
        if program.contains('/') && self.is_known(program) {
            return self.saved(program, |reader, text| match text.interpreter() {
                "bash" | "sh" | "zsh" | "dash" => reader.subshell(text, arguments),
                name => reader.code(name, text),
            });
        }
        match name {
            "cd" | "pushd" => self.enter(arguments),
            "popd" => self.scope.folder = None,
            "mkdir" => {
                let folders = operands(arguments, |option| option == "-m");
                let folders = folders.into_iter().flatten();
                for folder in folders.filter_map(|folder| self.scope.path(folder)) {
                    // With `-p` it makes those above that are missing. Without, it fails there.
                    let missing = folder
                        .ancestors()
                        .skip(1)
                        .take_while(|above| !self.started.starts_with(above) && !above.exists());
                    self.made.extend(missing.map(Path::to_path_buf));
                    self.made.insert(folder);
                }
            }
            "set" => {
                if let Some(at) = arguments
                    .iter()
                    .position(|word| word.as_deref() == Some("--"))
                {
                    // An unknown word may be several. zsh's `${=words}` comes as text.
                    let known = |word: &Word| word.clone().filter(|word| !word.starts_with('$'));
                    let given = &arguments[at + 1..];
                    let mut held: Vec<Word> = given.iter().map_while(known).map(Some).collect();
                    if held.len() < given.len() {
                        held.push(None);
                    }
                    self.scope.arguments = held;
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
            "source" | "." => {
                if let Some((Some(file), given)) = arguments.split_first() {
                    self.saved(file, |reader, text| {
                        // Without any of its own, the script sees the shell's.
                        let outer = (!given.is_empty())
                            .then(|| mem::replace(&mut reader.scope.arguments, given.to_vec()));
                        reader.text(text);
                        if let Some(outer) = outer {
                            reader.scope.arguments = outer;
                        }
                    });
                }
            }
            "tee" => self.write_each(operands(arguments, |_| false)),
            "rm" => {
                for file in operands(arguments, |_| false) {
                    if let Some(path) = file.and_then(|file| self.scope.path(file)) {
                        self.empty(path);
                    }
                }
            }
            "touch" => self.write_each(operands(arguments, |option| {
                matches!(option, "-d" | "-r" | "-t")
            })),
            "cp" | "mv" => self.put(arguments),
            "git" => self.git(arguments, input),
            "tj" if operands(arguments, |_| false).first() == Some(&Some("review")) => {
                let folder = self.here();
                self.reading.ships.extend(self.placed(&folder));
            }
            "patch" => {
                let files = operands(arguments, |option| {
                    matches!(option, "-i" | "-d" | "--directory" | "-p" | "-o" | "-r")
                });
                let folder = value(arguments, ('d', "--directory"));
                self.within(folder, |reader| match files.first() {
                    Some(file) => reader.write(*file),
                    None => reader.diff(input),
                });
            }
            "apply_patch" => {
                let patch = arguments.first().and_then(Option::as_deref).or(input);
                for file in patch.into_iter().flat_map(patched) {
                    self.write(Some(file));
                }
            }
            "sed" | "perl" | "ruby" if Letters::of(name).edit_in_place(arguments) => {
                let letters = Letters::of(name);
                let mut words = arguments.iter().flatten();
                let code = words.any(|word| letters.code(word).is_some());
                // BSD's `-i ''` gives the backup's ending as a word of its own.
                let files = operands(arguments, |word| letters.takes_next(word))
                    .into_iter()
                    .filter(|file| *file != Some(""));
                self.write_each(files.skip(usize::from(!code)));
            }
            "node" | "perl" | "ruby" => self.script(name, arguments, input),
            _ if name.starts_with("python") => self.script(name, arguments, input),
            _ => {
                let wrapper = WRAPPERS.iter().find(|wrapper| wrapper.program == name);
                if let Some(wrapper) = wrapper
                    && let Some((own, command)) = wrapper.split(arguments)
                {
                    let folder = wrapper.folder.and_then(|folder| value(own, folder));
                    self.within(folder, |reader| reader.run(command, input));
                }
            }
        }
    }

    /// Do `read` in `folder`, which an option names, or in the folder the shell is in without one.
    /// A command there leaves the shell where it is.
    fn within(&mut self, folder: Option<Word>, read: impl FnOnce(&mut Self)) {
        let Some(folder) = folder else {
            return read(self);
        };
        let folder = folder.and_then(|folder| self.scope.path(&folder));
        let started = mem::replace(&mut self.scope.folder, folder);
        read(self);
        self.scope.folder = started;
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

    /// The text of the script `path`, where that is known.
    fn text_of(&self, path: &Path) -> Option<String> {
        let saved = self.saved.get(path).cloned();
        saved.or_else(|| (self.scripts)(path))
    }

    /// Whether the text of the script `file` is known.
    fn is_known(&self, file: &str) -> bool {
        let path = self.scope.path(file);
        path.is_some_and(|path| self.text_of(&path).is_some())
    }

    /// Do `read` with the text of the script `file`, where that is known and it isn't being read.
    fn saved(&mut self, file: &str, read: impl FnOnce(&mut Self, &str)) {
        let Some(path) = self.scope.path(file) else {
            return;
        };
        if self.running.contains(&path) {
            return;
        }
        let Some(text) = self.text_of(&path) else {
            return;
        };
        self.saved.insert(path.clone(), text.clone());
        self.running.push(path);
        read(self, &text);
        self.running.pop();
    }

    /// Read `text` as commands of a shell of its own, given `arguments`.
    fn subshell(&mut self, text: &str, arguments: &[Word]) {
        self.apart(|reader| {
            reader.scope.functions.clear();
            reader.scope.arguments = arguments.to_vec();
            reader.text(text);
        });
    }

    /// Write what `code`, for the interpreter `program`, writes.
    fn code(&mut self, program: &str, code: &str) {
        for file in scripted(program, code) {
            self.write(Some(file));
        }
    }

    /// A shell of its own, whose commands are the word after `-c`, its script's, or its input
    /// without either.
    fn shell(&mut self, arguments: &[Word], input: Option<&str>) {
        let mut words = arguments.iter();
        let (mut coded, mut unknown) = (false, false);
        // Its own options, up to its commands or its script, whose arguments come after. One only
        // the shell could tell may be more of them, or the script.
        while let Some(option) = words.as_slice().first().filter(|word| {
            let option = |word: &String| word.starts_with(['-', '+']);
            word.as_ref().is_none_or(option) && !(coded && word.is_none())
        }) {
            words.next();
            let Some(option) = option else {
                unknown = true;
                continue;
            };
            if matches!(option.as_str(), "-" | "--") {
                break;
            }
            let group = letters(option).or_else(|| option.strip_prefix('+'));
            coded |= letters(option).is_some_and(|letters| letters.contains('c'));
            if group.is_some_and(|letters| letters.contains(['o', 'O']))
                || matches!(option.as_str(), "--rcfile" | "--init-file" | "--emulate")
            {
                words.next();
            }
        }
        match words.as_slice() {
            // The word after the commands is the shell's name, `$0`.
            [Some(text), given @ ..] if coded => {
                self.subshell(text, given.get(1..).unwrap_or_default());
            }
            _ if unknown && !coded => {}
            [] if !coded => {
                if let Some(text) = input {
                    self.subshell(text, &[]);
                }
            }
            [Some(file), given @ ..] => {
                self.saved(file, |reader, text| reader.subshell(text, given));
            }
            _ => {}
        }
    }

    /// `cp`, `mv` and `git mv`: the file made, or one for each source put in a folder.
    fn put(&mut self, arguments: &[Word]) {
        let mut named = operands(arguments, |option| {
            matches!(option, "-t" | "--target-directory" | "-S" | "--suffix")
        });
        let folder = value(arguments, ('t', "--target-directory"));
        let into = folder.is_some();
        let Some(target) = (match &folder {
            Some(folder) => folder.as_deref(),
            None => named.pop().flatten(),
        }) else {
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
            for source in named.into_iter().flatten() {
                if let Some(name) = Path::new(source).file_name() {
                    self.copy(Some(source), path.join(name));
                }
            }
        } else {
            self.copy(named.first().copied().flatten(), path);
        }
    }

    /// Write `file` with what `source` holds.
    fn copy(&mut self, source: Option<&str>, file: PathBuf) {
        let source = source.and_then(|source| self.scope.path(source));
        if let Some(text) = source.and_then(|source| self.text_of(&source)) {
            self.saved.insert(file.clone(), text);
        }
        self.reading.writes.push(file);
    }

    fn git(&mut self, arguments: &[Word], input: Option<&str>) {
        let started = self.scope.folder.clone();
        let (mut directory, mut tree) = (None, None);
        let mut words = arguments.iter();
        while let Some(word) = words.next() {
            match word.as_deref() {
                Some("-C") => {
                    let folder = words.next().and_then(Option::as_deref);
                    self.scope.folder = folder.and_then(|folder| self.scope.path(folder));
                }
                // It may name the repository too.
                None => directory = Some(None),
                Some("--git-dir") => directory = Some(words.next().cloned().flatten()),
                Some("--work-tree") => tree = Some(words.next().cloned().flatten()),
                Some("-c" | "--namespace") => {
                    words.next();
                }
                Some(option) if option.starts_with("--git-dir=") => {
                    directory = Some(option.strip_prefix("--git-dir=").map(str::to_owned));
                }
                Some(option) if option.starts_with("--work-tree=") => {
                    tree = Some(option.strip_prefix("--work-tree=").map(str::to_owned));
                }
                Some(option) if option.starts_with('-') => {}
                Some(step @ ("commit" | "push")) => {
                    let folder = if directory.is_some() || tree.is_some() {
                        self.repository(directory, tree)
                    } else {
                        Some(self.here())
                    };
                    let Some(folder) = folder else {
                        self.reading.unplaced = true;
                        break;
                    };
                    let placed = self.placed(&folder);
                    if step == "commit" {
                        self.reading.commits.extend(placed);
                    } else {
                        self.reading.ships.extend(placed);
                    }
                    break;
                }
                Some("init") if directory.is_none() => {
                    let named = operands(words.as_slice(), |option| {
                        matches!(
                            option,
                            "-b" | "--initial-branch"
                                | "--template"
                                | "--separate-git-dir"
                                | "--object-format"
                                | "--ref-format"
                        )
                    });
                    let folder = match named.first() {
                        Some(named) => named.and_then(|named| self.scope.path(named)),
                        None => self.scope.folder.clone(),
                    };
                    // A folder that is there already may hold files, or be in a repository.
                    self.begun
                        .extend(folder.filter(|folder| {
                            !self.started.starts_with(folder) && !folder.exists()
                        }));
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

    /// The folder the shell is in, or the one it started in where only the shell could tell.
    fn here(&self) -> PathBuf {
        let folder = self.scope.folder.as_deref();
        folder.unwrap_or(self.started).to_path_buf()
    }

    /// Where the repository that holds `folder` is now, or `None` for one the text starts.
    fn placed(&self, mut folder: &Path) -> Option<PathBuf> {
        let root = folder
            .ancestors()
            .find(|above| self.begun.contains(*above) || above.join(".git").exists());
        if root.is_some_and(|root| self.begun.contains(root)) {
            return None;
        }
        if self.made.contains(folder) {
            // One the text makes is in the repository of the folder it is made in.
            folder = folder
                .ancestors()
                .find(|above| above.exists())
                .unwrap_or(folder);
        }
        Some(folder.to_path_buf())
    }

    /// The root of the checkout that Git's `--git-dir` and `--work-tree`, where given, name.
    /// `None` where they put the files elsewhere, such as in a home whose repository is
    /// `~/.dotfiles`, since what a checkout has changed is asked of the checkout alone.
    fn repository(&self, directory: Option<Word>, tree: Option<Word>) -> Option<PathBuf> {
        let folder = self.scope.folder.as_deref();
        let tree = match tree {
            Some(tree) => Some(self.scope.path(&tree?)?),
            None => None,
        };
        let (root, tree) = match directory {
            Some(directory) => {
                let directory = self.scope.path(&directory?)?;
                if directory.file_name()? != ".git" {
                    return None;
                }
                // Without a work tree named, the folder Git runs in is the whole of it.
                let tree = tree.or_else(|| folder.map(Path::to_path_buf))?;
                (directory.parent()?.to_path_buf(), tree)
            }
            None => (folder?.repository()?.to_path_buf(), tree?),
        };
        let real = |path: &Path| dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        (real(&root) == real(&tree)).then_some(root)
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

    /// Python, Node, Ruby or Perl: the code after `-c` or `-e`, its script's, or its input without
    /// either.
    fn script(&mut self, program: &str, arguments: &[Word], input: Option<&str>) {
        let letters = Letters::of(program);
        let mut before = "";
        let (mut unknown, mut guessed) = (false, false);
        // Those after the script, or the `-` that stands for it, are the script's own.
        let own = arguments
            .iter()
            .take_while(|given| {
                let word = given.as_deref().unwrap_or_default();
                let before = mem::replace(&mut before, word);
                // A long option may take the word after it, which a file's name hardly is.
                let long = before.starts_with("--") && !before.contains('=');
                let guess = long
                    && !word.is_empty()
                    && !word.starts_with('-')
                    && Path::new(word).extension().is_none()
                    && !self.is_known(word);
                let takes = letters.takes_next(before);
                let value = takes || guess;
                guessed |= guess && !takes;
                unknown |= given.is_none() && !value;
                !matches!(word, "-" | "--") && (word.is_empty() || word.starts_with('-') || value)
            })
            .count();
        let (own, rest) = arguments.split_at(own);
        let given = own.iter().enumerate().find_map(|(at, word)| {
            let beside = letters.code(word.as_deref()?)?;
            Some((at, beside))
        });
        let rest = match rest {
            [Some(end), rest @ ..] if end == "--" => rest,
            rest => rest,
        };
        let code = match (given, rest) {
            (Some((at, "")), _) => own.get(at + 1).and_then(Option::as_deref),
            (Some((_, beside)), _) => Some(beside),
            (None, _) if unknown => None,
            // That word may have been its script.
            (None, []) if guessed => None,
            (None, []) => input,
            (None, [None, ..]) => None,
            // The code's own arguments follow a `-`.
            (None, [Some(file), ..]) if file == "-" => input,
            (None, [Some(file), ..]) => {
                return self.saved(file, |reader, text| reader.code(program, text));
            }
        };
        if let Some(code) = code {
            self.code(program, code);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = if cfg!(windows) { "C:\\home" } else { "/home" };
    const WORK: &str = if cfg!(windows) { "C:\\work" } else { "/work" };

    fn read(command: &str) -> Reading {
        Reading::of(command, Path::new(WORK), Some(Path::new(HOME)), &|script| {
            let name = script.strip_prefix(WORK).ok()?.to_str()?;
            let text = match name {
                "own.py" => "open('x.rs', 'w')",
                "run.sh" => "echo > \"$1\"; git commit",
                "again.sh" => "echo > x.rs; ./again.sh",
                "tool" => "#!/usr/bin/env -S python3 -u\nopen('x.rs', 'w')",
                "python_tool" => "#!/usr/bin/env python3\nopen('x.rs', 'w')",
                "plain" => "echo > x.rs",
                "out.sh" => "echo > \"$OUT\"",
                "second.sh" => "echo > \"$2\"",
                "edit.mjs" => "fs.writeFileSync('x.rs', '')",
                _ => return None,
            };
            Some(text.to_owned())
        })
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
            ("mkdir -p a/new/deep && cp x.rs a/new", &["a/new/x.rs"]),
            ("env -C sub touch x.rs; touch y.rs", &["sub/x.rs", "y.rs"]),
            ("env --chdir=sub touch x.rs", &["sub/x.rs"]),
            ("env touch -C sub", &["sub"]),
            ("sudo -u me -D sub touch x.rs", &["sub/x.rs"]),
            ("patch -d sub x.rs < fix.patch", &["sub/x.rs"]),
            ("patch -dsub x.rs < fix.patch", &["sub/x.rs"]),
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
            ("sed -i -e's/a/b/' x.rs", &["x.rs"]),
            ("sed -e's/this/that/' x.rs y.rs", &[]),
            ("sed -i -fedit.sed x.rs", &["x.rs"]),
            ("perl -F: -lani -e 'print' x.rs", &["x.rs"]),
            ("perl -i -pe's/a/b/' x.rs", &["x.rs"]),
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
            (
                "python3 - --file data.json <<'EOF'\nopen('x.rs', 'w')\nEOF",
                &["x.rs"],
            ),
            (
                "python3 - -source x <<'EOF'\nopen('x.rs', 'w')\nEOF",
                &["x.rs"],
            ),
            (
                "node --require m --eval \"fs.writeFileSync('x.js', '')\"",
                &["x.js"],
            ),
            (
                "node -C development -e \"fs.writeFileSync('x.js', '')\"",
                &["x.js"],
            ),
            ("python3 -E -Wignore -c \"open('x.rs', 'w')\"", &["x.rs"]),
            (
                "perl -MFile::Basename -e 'open(F, \">\", \"x.pl\")'",
                &["x.pl"],
            ),
            ("ruby -rdate -e 'File.write(\"x.rb\", \"\")'", &["x.rb"]),
            ("python3 -Ic \"open('x.rs', 'w')\"", &["x.rs"]),
            ("python3 -c\"open('x.rs', 'w')\"", &["x.rs"]),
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
    fn a_script_run_by_name_is_read_where_its_text_is_known() {
        check(&[
            ("python3 -u own.py --all", &["x.rs"]),
            ("cd src && python3 ../own.py", &["src/x.rs"]),
            ("bash -e run.sh y.rs", &["y.rs"]),
            ("nice ./run.sh y.rs", &["y.rs"]),
            ("bash -euo pipefail run.sh y.rs", &["y.rs"]),
            ("bash second.sh --force y.rs", &["y.rs"]),
            ("bash run.sh -c prod", &["-c"]),
            ("bash -c 'echo > \"$1\"' bash y.rs", &["y.rs"]),
            ("bash $FLAGS -c 'echo > x.rs'", &["x.rs"]),
            ("bash $FILE run.sh y.rs", &[]),
            ("zsh --emulate sh -c 'echo > x.rs'", &["x.rs"]),
            ("OUT=y.rs bash out.sh; echo > \"$OUT\"", &["y.rs"]),
            ("node --import tsx edit.mjs", &["x.rs"]),
            ("node --env-file-if-exists .env edit.mjs", &["x.rs"]),
            ("node --no-warnings edit.mjs -e prod", &["x.rs"]),
            (
                "node --test-reporter spec -e \"fs.writeFileSync('y.rs', '')\"",
                &["y.rs"],
            ),
            ("source plain", &["x.rs"]),
            ("source run.sh y.rs", &["y.rs"]),
            ("cd src; . ../plain", &["src/x.rs"]),
            ("./tool", &["x.rs"]),
            ("./plain", &["x.rs"]),
            ("./python_tool", &["x.rs"]),
            ("cp own.py new.py; python3 new.py", &["new.py", "x.rs"]),
            ("bash again.sh", &["x.rs"]),
            ("python3 other.py", &[]),
            ("plain", &[]),
            (
                "cat > new.py <<'EOF'\nopen('x.rs', 'w')\nEOF\npython3 new.py",
                &["new.py", "x.rs"],
            ),
            (
                "tee new.sh <<'EOF'\necho > x.rs\nEOF\nchmod +x new.sh && ./new.sh",
                &["new.sh", "x.rs"],
            ),
            (
                "cat > own.py <<'EOF'\nprint('x.rs')\nEOF\npython3 own.py",
                &["own.py"],
            ),
            (
                "cat >> own.py <<'EOF'\nprint(1)\nEOF\npython3 own.py",
                &["own.py", "x.rs"],
            ),
            (
                "cat > own.py 2>> err.log <<'EOF'\nprint(1)\nEOF\npython3 own.py",
                &["own.py", "err.log"],
            ),
            (
                ": > own.py; cat >> own.py <<'EOF'\nprint(1)\nEOF\npython3 own.py",
                &["own.py", "own.py"],
            ),
            (
                "rm own.py; cat >> own.py <<'EOF'\nprint(1)\nEOF\npython3 own.py",
                &["own.py"],
            ),
            (
                "[ -n \"$RESET\" ] || rm own.py; if x; then : > own.py; fi; python3 own.py",
                &["own.py", "x.rs"],
            ),
            (
                "sed s/a/b/ own.py > tmp.py && mv tmp.py own.py && python3 own.py",
                &["tmp.py", "own.py", "x.rs"],
            ),
            (
                "mkdir -p bin && cp own.py bin/ && python3 bin/own.py",
                &["bin/own.py", "x.rs"],
            ),
            (
                "db \"$(cat <<'EOF'\nn > 5\nEOF\n)\" | sh; cat <<'EOF' > q | sh\nn > 5\nEOF",
                &["q"],
            ),
            (
                "node --no-warnings tool.mjs edit.mjs; node --no-warnings \"$SCRIPT\" edit.mjs",
                &[],
            ),
            (
                "node --no-warnings other <<'EOF'\nfs.writeFileSync('x.rs', '')\nEOF",
                &[],
            ),
            (
                "cat <<'EOF' | tee new.py\nopen('x.rs', 'w')\nEOF\npython3 new.py",
                &["new.py", "x.rs"],
            ),
            ("cat - <<'EOF' | bash -s\necho > x.rs\nEOF", &["x.rs"]),
            ("cat <<'EOF' | python3\nopen('x.rs', 'w')\nEOF", &["x.rs"]),
            (
                "cat > new.sh <<EOF\n# $(date)\necho > \"\\$1\"\nEOF\nbash new.sh y.rs",
                &["new.sh", "y.rs"],
            ),
            (
                "OUT=x.rs; cat > new.sh <<EOF\necho > $OUT; echo > \"\\$1\"\nEOF\nbash new.sh y.rs",
                &["new.sh", "x.rs", "y.rs"],
            ),
        ]);
        assert_eq!(
            runs("sh run.sh y.rs"),
            ["sh run.sh y.rs", "echo", "git commit"]
        );
        assert_eq!(read("sh run.sh y.rs").commits, [Path::new(WORK)]);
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
            ("set -- a.rs $X; cp \"$@\"", &[]),
            ("f() { \"$@\"; }; f touch a.rs", &["a.rs"]),
            ("f() { touch $@ x.rs; }; f a.rs 'b c.rs'", &["a.rs", "x.rs"]),
            (
                "f() { for a in \"$@\"; do touch \"$a\"; done; }; f a.rs 'b c.rs'",
                &["a.rs", "b c.rs"],
            ),
            ("f() { touch \"$@\"; }; f \"$(ls)\" a.rs", &["a.rs"]),
            ("if x; then f() { touch a.rs; }; fi; f", &["a.rs"]),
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
            (
                "run() { echo \"+ $*\"; \"$@\"; }; run git -C sub commit -am x",
                vec![work.join("sub")],
            ),
            ("env -C sub git commit", vec![work.join("sub")]),
            (
                "git --git-dir=sub/.git --work-tree=sub commit",
                vec![work.join("sub")],
            ),
            ("git --git-dir .git -C sub commit", vec![work.join("sub")]),
            // A repository the text starts in a folder it makes has no changes from before it.
            ("mkdir -p a/b && cd a && git init && git commit", vec![]),
            (
                "git init && git add . && git commit",
                vec![work.to_path_buf()],
            ),
            (
                "git init; cd \"$(git rev-parse --show-toplevel)\"; git commit",
                vec![work.to_path_buf()],
            ),
            ("git init -b main a && cd a && git commit", vec![]),
            ("git -C a init && git -C a commit", vec![]),
            (
                "git --git-dir ../other init && git commit",
                vec![work.to_path_buf()],
            ),
            (
                "git init a && git commit && mkdir a/b && cd a/b && git commit",
                vec![work.to_path_buf()],
            ),
        ] {
            let reading = read(command);
            assert_eq!(reading.commits, folders, "{command}");
            assert!(!reading.unplaced, "{command}");
        }
    }

    #[test]
    fn a_push_or_a_review_is_found_with_the_folder_it_runs_in() {
        let work = Path::new(WORK);
        for (command, folders) in [
            ("git push", vec![work.to_path_buf()]),
            ("git -C sub push -u origin x", vec![work.join("sub")]),
            (
                "git --git-dir=sub/.git --work-tree=sub push",
                vec![work.join("sub")],
            ),
            (
                "cd sub && git push && tj review 7 --lane L4",
                vec![work.join("sub"), work.join("sub")],
            ),
            ("/opt/tj review '#7'", vec![work.to_path_buf()]),
            ("tj.exe review 7", vec![work.to_path_buf()]),
            ("bash -c 'cd sub; tj review 7'", vec![work.join("sub")]),
            ("git stash push", vec![]),
            ("tj item create review", vec![]),
            ("echo tj review 7; grep push log", vec![]),
        ] {
            let reading = read(command);
            assert_eq!(reading.ships, folders, "{command}");
            assert!(!reading.unplaced, "{command}");
        }
        assert!(read("git --git-dir=dotfiles --work-tree=. push").unplaced);
    }

    #[test]
    fn a_commit_to_a_repository_its_options_do_not_place_is_told() {
        for command in [
            "git --git-dir=dotfiles --work-tree=. commit",
            "git --git-dir=sub/.git --work-tree=other commit",
            "git --work-tree=../other commit",
            // Git takes the folder it runs in as the whole work tree.
            "git --git-dir=../other/.git commit -a",
            "cd sub && git --git-dir=../.git commit -a",
            "git --git-dir=\"$(ls)\" commit",
        ] {
            let reading = read(command);
            assert!(reading.unplaced && reading.commits.is_empty(), "{command}");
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
