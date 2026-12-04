use std::{
    io,
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};

use anyhow::Result;
use chrono::{DateTime, Utc};
use ratatui::{
    DefaultTerminal, Frame,
    crossterm::{
        event::{
            self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind,
            MouseButton, MouseEventKind,
        },
        execute,
    },
    layout::{Constraint, Layout, Position, Rect},
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, BorderType, Paragraph},
};
use tj_listener::{
    domain::status::{Checks, Review, Stage, State, Tab},
    status::Open,
    terminal::kitty::{Kitty, TabId},
};

use super::Snapshot;

const BOX_WIDTH: u16 = 60;
const BOX_HEIGHT: u16 = 8;
/// How long a message about the last click stays in the header.
const NOTICE: Duration = Duration::from_secs(6);

/// A state's word, mark and colour.
// Muted tones rather than the terminal's bright defaults, so nothing shouts but what needs Tommy.
const RED: Color = Color::Rgb(224, 108, 108);
const AMBER: Color = Color::Rgb(229, 192, 123);
const GREEN: Color = Color::Rgb(128, 190, 128);
const CYAN: Color = Color::Rgb(110, 182, 196);
const GREY: Color = Color::Rgb(140, 140, 140);
const BLUE: Color = Color::Rgb(130, 165, 230);

fn look(state: State) -> (&'static str, &'static str, Color) {
    match state {
        State::Waiting => ("WAITING FOR YOU", "●", RED),
        State::Running => ("RUNNING", "●", GREEN),
        State::Idle => ("IDLE", "◌", CYAN),
        State::Stopped => ("STOPPED", "■", GREY),
        State::Unknown => ("STATE UNKNOWN", "?", GREY),
        State::Finished => ("FINISHED · safe to close", "○", BLUE),
    }
}

fn label(state: State) -> &'static str {
    match state {
        State::Waiting => "waiting",
        State::Running => "running",
        State::Idle => "idle",
        State::Stopped => "stopped",
        State::Unknown => "unknown",
        State::Finished => "finished",
    }
}

/// How long ago, in the fewest units that say it.
fn age(since: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let minutes = (now - since).num_minutes().max(0);
    match minutes {
        0 => "now".to_owned(),
        m if m < 60 => format!("{m}m"),
        m if m < 24 * 60 => format!("{}h {:02}m", m / 60, m % 60),
        m => format!("{}d {}h", m / (24 * 60), m / 60 % 24),
    }
}

/// What a click or key acts on.
#[derive(Clone)]
enum Target {
    Tab(TabId, String),
    Project(Option<String>),
    State(Option<State>),
}

struct App {
    scope: String,
    snapshot: Option<Snapshot>,
    project: Option<String>,
    state: Option<State>,
    selected: usize,
    /// Move the view to the selection on the next draw, after a key moved it.
    follow: bool,
    scroll: u16,
    notice: Option<(String, bool, Instant)>,
    hits: Vec<(Rect, Target)>,
    columns: usize,
    page: u16,
}

impl App {
    fn tabs(&self) -> &[Open] {
        self.snapshot.as_ref().map_or(&[], |s| &s.tabs[..])
    }

    /// The tabs the filters let through, grouped by project, in screen order.
    fn groups(&self) -> Vec<(String, Vec<&Open>)> {
        let mut shown: Vec<&Open> = self
            .tabs()
            .iter()
            .filter(|o| self.project.as_ref().is_none_or(|p| *p == o.tab.project))
            .filter(|o| self.state.is_none_or(|s| s == o.tab.state()))
            .collect();
        shown.sort_by(|a, b| a.tab.urgency(&b.tab));
        let mut groups: Vec<(String, Vec<&Open>)> = Vec::new();
        for open in shown {
            match groups.iter_mut().find(|(p, _)| *p == open.tab.project) {
                Some((_, list)) => list.push(open),
                None => groups.push((open.tab.project.clone(), vec![open])),
            }
        }
        groups
    }

    fn projects(&self) -> Vec<(String, usize)> {
        let mut projects: Vec<(String, usize)> = Vec::new();
        for open in self.tabs() {
            match projects.iter_mut().find(|(p, _)| *p == open.tab.project) {
                Some((_, n)) => *n += 1,
                None => projects.push((open.tab.project.clone(), 1)),
            }
        }
        projects.sort();
        projects
    }

    fn act(&mut self, target: Target) {
        match target {
            Target::Tab(id, title) => {
                self.notice = Some(match Kitty.focus(id) {
                    Ok(()) => (format!("switched to {title}"), false),
                    Err(error) => (format!("can't switch to {title}: {error}"), true),
                })
                .map(|(text, bad)| (text, bad, Instant::now()));
            }
            Target::Project(project) => {
                self.project = if self.project == project {
                    None
                } else {
                    project
                };
                self.selected = 0;
                self.scroll = 0;
            }
            Target::State(state) => {
                self.state = if self.state == state { None } else { state };
                self.selected = 0;
                self.scroll = 0;
            }
        }
    }

    /// The next filter value after `current` among `values`, then none.
    fn cycle<T: PartialEq + Clone>(values: &[T], current: Option<&T>) -> Option<T> {
        match current.and_then(|c| values.iter().position(|v| v == c)) {
            None => values.first().cloned(),
            Some(i) => values.get(i + 1).cloned(),
        }
    }

    /// Handle a key; `false` quits.
    fn key(&mut self, code: KeyCode, asks: &mpsc::Sender<()>) -> bool {
        let count = self.groups().iter().map(|(_, t)| t.len()).sum::<usize>();
        let last = count.saturating_sub(1);
        match code {
            KeyCode::Char('q') | KeyCode::Esc => return false,
            KeyCode::Char('r') => {
                let _ = asks.send(());
                self.notice = Some(("refreshing".to_owned(), false, Instant::now()));
            }
            KeyCode::Char('a') => {
                self.project = None;
                self.state = None;
                self.selected = 0;
            }
            KeyCode::Char('p') => {
                let names: Vec<String> = self.projects().into_iter().map(|(p, _)| p).collect();
                self.project = Self::cycle(&names, self.project.as_ref());
                self.selected = 0;
            }
            KeyCode::Char('s') => {
                let present: Vec<State> = State::ALL
                    .into_iter()
                    .filter(|s| self.tabs().iter().any(|o| o.tab.state() == *s))
                    .collect();
                self.state = Self::cycle(&present, self.state.as_ref());
                self.selected = 0;
            }
            KeyCode::Left | KeyCode::Char('h') => self.selected = self.selected.saturating_sub(1),
            KeyCode::Right | KeyCode::Char('l') => self.selected = (self.selected + 1).min(last),
            KeyCode::Up | KeyCode::Char('k') => {
                self.selected = self.selected.saturating_sub(self.columns);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.selected = (self.selected + self.columns).min(last);
            }
            KeyCode::PageDown => self.scroll = self.scroll.saturating_add(self.page),
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(self.page),
            KeyCode::Enter => {
                let target = self
                    .groups()
                    .iter()
                    .flat_map(|(_, t)| t)
                    .nth(self.selected)
                    .map(|o| Target::Tab(o.kitty, o.tab.title.clone()));
                if let Some(target) = target {
                    self.act(target);
                }
            }
            _ => return true,
        }
        if matches!(
            code,
            KeyCode::Left
                | KeyCode::Right
                | KeyCode::Up
                | KeyCode::Down
                | KeyCode::Char('h' | 'j' | 'k' | 'l')
        ) {
            self.follow = true;
        }
        true
    }

    fn click(&mut self, column: u16, row: u16) {
        let at = Position::new(column, row);
        let hit = self
            .hits
            .iter()
            .find(|(area, _)| area.contains(at))
            .map(|(_, t)| t.clone());
        if let Some(target) = hit {
            self.act(target);
        }
    }

    fn draw(&mut self, frame: &mut Frame) {
        self.hits.clear();
        let now = Utc::now();
        let area = frame.area();
        let mut waiting: Vec<&Open> = self
            .tabs()
            .iter()
            .filter(|o| o.tab.needs().is_some())
            .collect();
        waiting.sort_by_key(|o| o.tab.moved_at);
        let strip = if waiting.is_empty() {
            0
        } else {
            u16::try_from(waiting.len())
                .unwrap_or(u16::MAX)
                .saturating_add(2)
        };
        let [header, needs, body, filters] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(strip),
            Constraint::Fill(1),
            Constraint::Length(1),
        ])
        .areas(area);
        self.header(frame, header, waiting.len(), now);
        let lines: Vec<(Line, Target)> = waiting
            .iter()
            .map(|o| (Self::strip_line(&o.tab, needs.width, now), Self::target(o)))
            .collect();
        if !lines.is_empty() {
            let block = Block::bordered()
                .border_type(BorderType::Thick)
                .border_style(Style::new().fg(RED))
                .title(Line::from(" Needs you ").fg(RED).bold());
            let inner = block.inner(needs);
            frame.render_widget(block, needs);
            for (row, (line, target)) in (inner.y..inner.bottom()).zip(lines) {
                let line_area = Rect::new(inner.x, row, inner.width, 1);
                frame.render_widget(Paragraph::new(line), line_area);
                self.hits.push((line_area, target));
            }
        }
        self.body(frame, body, now);
        self.filters(frame, filters);
    }

    fn target(open: &Open) -> Target {
        Target::Tab(open.kitty, open.tab.title.clone())
    }

    fn header(&self, frame: &mut Frame, area: Rect, waiting: usize, now: DateTime<Utc>) {
        let projects = self.projects().len();
        let mut left = vec![
            " tj dashboard ".black().on_white().bold(),
            Span::raw(format!("  {}   ", self.scope)),
            if waiting == 0 {
                "nothing needs you".fg(GREEN)
            } else {
                format!("{waiting} need you").fg(RED).bold()
            },
            Span::raw(format!(
                " · {} tabs · {projects} project{}",
                self.tabs().len(),
                if projects == 1 { "" } else { "s" }
            )),
        ];
        if let Some(project) = &self.project {
            left.push(format!("   showing {project}").fg(CYAN));
        }
        if let Some(state) = self.state {
            left.push(format!("   showing {}", label(state)).fg(CYAN));
        }
        let left = Line::from(left);
        let right = match (&self.notice, &self.snapshot) {
            (Some((text, bad, _)), _) => {
                let line = Line::from(format!("{text} "));
                if *bad { line.fg(RED) } else { line.fg(GREEN) }
            }
            (None, None) => Line::from("reading tabs… ").dim(),
            (None, Some(snapshot)) => {
                if let Some(error) = &snapshot.local_error {
                    Line::from(format!("{error} ")).fg(RED)
                } else if let Some(error) = &snapshot.github_error {
                    let since = snapshot
                        .github_at
                        .map_or("never".to_owned(), |at| format!("{} ago", age(at, now)));
                    Line::from(format!("{error}; GitHub last read {since} ")).fg(RED)
                } else {
                    let github = snapshot
                        .github_at
                        .map_or("asking GitHub…".to_owned(), |at| {
                            format!("GitHub {}", age(at, now))
                        });
                    Line::from(format!(
                        "updated {} · {github} · q quits ",
                        age(snapshot.taken_at, now)
                    ))
                    .dim()
                }
            }
        };
        let room = usize::from(area.width).saturating_sub(left.width() + 2);
        frame.render_widget(Paragraph::new(left), area);
        if right.width() <= room {
            frame.render_widget(Paragraph::new(right.right_aligned()), area);
        }
    }

    fn strip_line(tab: &Tab, width: u16, now: DateTime<Utc>) -> Line<'static> {
        let mut spans = vec![
            format!(" {:>8}  ", age(tab.moved_at, now)).fg(RED).bold(),
            Span::raw(format!("{:<34} ", clip(&tab.title, 34))).bold(),
        ];
        if width >= 120 {
            spans.push(format!("{:<26} ", clip(&tab.project, 26)).dim());
        }
        spans.push(Span::raw(tab.needs().unwrap_or_default()));
        Line::from(spans)
    }

    fn body(&mut self, frame: &mut Frame, area: Rect, now: DateTime<Utc>) {
        let groups = self.groups();
        let columns = usize::from((area.width / BOX_WIDTH).max(1));
        let count: usize = groups.iter().map(|(_, t)| t.len()).sum();
        if count == 0 {
            let text = if self.snapshot.is_none() {
                "Reading your tabs…"
            } else if self.tabs().is_empty() {
                "No agent tabs are open under this folder."
            } else {
                "No tab matches the filter. Press a to show all."
            };
            frame.render_widget(Paragraph::new(Line::from(text).dim()), area);
            return;
        }
        let selected = self.selected.min(count - 1);
        // Where each line of the screen starts, scrolled to fit.
        let mut placed: Vec<(u16, Placed)> = Vec::new();
        let mut y: u16 = 0;
        let mut index = 0;
        let mut selected_y = 0;
        for (project, tabs) in &groups {
            placed.push((y, Placed::Rule(project.clone())));
            y = y.saturating_add(1);
            for row in tabs.chunks(columns) {
                for (column, open) in row.iter().enumerate() {
                    if index == selected {
                        selected_y = y;
                    }
                    placed.push((y, Placed::Box(column, (*open).clone(), index == selected)));
                    index += 1;
                }
                y = y.saturating_add(BOX_HEIGHT);
            }
        }
        let total = y;
        if self.follow {
            if selected_y < self.scroll {
                self.scroll = selected_y.saturating_sub(1);
            } else if selected_y + BOX_HEIGHT > self.scroll + area.height {
                self.scroll = (selected_y + BOX_HEIGHT).saturating_sub(area.height);
            }
            self.follow = false;
        }
        self.scroll = self.scroll.min(total.saturating_sub(area.height));
        self.columns = columns;
        self.page = area.height.max(1);
        self.selected = selected;
        let width = area.width / u16::try_from(columns).unwrap_or(1);
        for (top, item) in placed {
            let Some(row) = top.checked_sub(self.scroll) else {
                continue;
            };
            match item {
                Placed::Rule(name) if row < area.height => {
                    let rule = format!("━ {name} {}", "━".repeat(usize::from(area.width)));
                    frame.render_widget(
                        Paragraph::new(Line::from(rule).bold()),
                        Rect::new(area.x, area.y + row, area.width, 1),
                    );
                }
                Placed::Box(column, open, chosen) if row + BOX_HEIGHT <= area.height => {
                    let column = u16::try_from(column).unwrap_or(0);
                    let cell = Rect::new(area.x + column * width, area.y + row, width, BOX_HEIGHT);
                    draw_box(frame, cell, &open.tab, chosen, now);
                    self.hits.push((cell, Self::target(&open)));
                }
                _ => {}
            }
        }
    }

    fn filters(&mut self, frame: &mut Frame, area: Rect) {
        let on = Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD);
        let all = self.project.is_none() && self.state.is_none();
        let mut chips = vec![(
            format!(" All {} ", self.tabs().len()),
            if all { on } else { Style::new() },
            Target::Project(None),
        )];
        for (project, count) in self.projects() {
            let style = if self.project.as_ref() == Some(&project) {
                on
            } else {
                Style::new()
            };
            chips.push((
                format!(" {project} {count} "),
                style,
                Target::Project(Some(project)),
            ));
        }
        for state in State::ALL {
            let count = self
                .tabs()
                .iter()
                .filter(|o| o.tab.state() == state)
                .count();
            if count == 0 {
                continue;
            }
            let base = Style::new().fg(look(state).2);
            let style = if self.state == Some(state) {
                base.patch(on)
            } else {
                base
            };
            chips.push((
                format!(" {} {count} ", label(state)),
                style,
                Target::State(Some(state)),
            ));
        }
        let mut x = area.x;
        for (text, style, target) in chips {
            let width = u16::try_from(text.chars().count()).unwrap_or(u16::MAX);
            if x.saturating_add(width) > area.right() {
                break;
            }
            let chip_area = Rect::new(x, area.y, width, 1);
            frame.render_widget(Paragraph::new(Span::styled(text, style)), chip_area);
            self.hits.push((chip_area, target));
            x += width + 1;
        }
        let hint =
            " click a box or Enter: go to its tab · arrows select · p project · s state · a all ";
        let used = x - area.x;
        if usize::from(area.width.saturating_sub(used)) > hint.chars().count() {
            frame.render_widget(Paragraph::new(Line::from(hint).dim().right_aligned()), area);
        }
    }
}

enum Placed {
    Rule(String),
    Box(usize, Open, bool),
}

/// At most `width` characters of `text`, ending in `…` when cut.
fn clip(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        text.to_owned()
    } else {
        let mut cut: String = text.chars().take(width.saturating_sub(1)).collect();
        cut.push('…');
        cut
    }
}

fn draw_box(frame: &mut Frame, area: Rect, tab: &Tab, chosen: bool, now: DateTime<Utc>) {
    let state = tab.state();
    let (word, mark, colour) = look(state);
    // The border says what the tab needs from Tommy before what it's doing: red for a prompt,
    // amber for points to decide.
    let needs_you = tab.needs().is_some();
    let edge = match (state, needs_you) {
        (State::Waiting, _) => RED,
        (_, true) => AMBER,
        _ => colour,
    };
    let mut border = Style::new().fg(edge);
    if needs_you || chosen {
        border = border.add_modifier(Modifier::BOLD);
    }
    let mut title = Span::from(format!(" {} ", tab.title)).bold().fg(edge);
    if chosen {
        title = title.reversed();
    }
    let block = Block::bordered()
        .border_type(if needs_you || chosen {
            BorderType::Thick
        } else {
            BorderType::Rounded
        })
        .border_style(border)
        .title(Line::from(title));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let status = Line::from(format!("{mark} {word}")).fg(colour).bold();
    let moved = Line::from(age(tab.moved_at, now)).dim().right_aligned();
    let needs = match tab.needs() {
        Some(text) => Line::from(vec!["needs ".fg(edge).bold(), Span::raw(text)]),
        None => Line::from("needs nothing").dim(),
    };
    let item = match &tab.item {
        Some(item) => Line::from(vec![
            "item  ".dim(),
            Span::raw(item.url.clone()).underlined(),
        ]),
        None => Line::from("item  none found").dim(),
    };
    let pulls = tab.item.as_ref().map_or(&[][..], |i| &i.pulls[..]);
    let shown = pulls
        .iter()
        .find(|p| p.stage != Stage::Merged)
        .or_else(|| pulls.first());
    let (pull, pull_state) = match shown {
        Some(pull) => {
            let mut url = vec!["PR    ".dim(), Span::raw(pull.url.clone()).underlined()];
            if pulls.len() > 1 {
                url.push(format!(" +{}", pulls.len() - 1).dim());
            }
            let mut spans = vec![Span::raw("      ")];
            spans.push(match pull.stage {
                Stage::Draft => "draft".fg(AMBER),
                Stage::Ready => "ready".fg(GREEN),
                Stage::Merged => "merged".fg(BLUE),
            });
            if pull.stage != Stage::Merged {
                spans.push(Span::raw(" · CI "));
                spans.push(match pull.checks {
                    Checks::Passed => "✓".fg(GREEN),
                    Checks::Failed => "✗".fg(RED),
                    Checks::Running => "…".fg(AMBER),
                    Checks::None => "–".dim(),
                });
                spans.push(Span::raw(" · review "));
                spans.push(match &pull.review {
                    Review::Passed(verdict) => format!("✓ {verdict}").fg(GREEN),
                    Review::Blocked(verdict) => format!("✗ {verdict}").fg(RED),
                    Review::Running => "…".fg(AMBER),
                    Review::Failed(_) => "didn't finish".fg(RED),
                    Review::Missing => "–".dim(),
                });
                if pull.decisions > 0 {
                    spans.push(Span::raw(" · "));
                    spans.push(format!("{} for you", pull.decisions).fg(AMBER).bold());
                }
            }
            (Line::from(url), Line::from(spans))
        }
        None => (Line::from("PR    none").dim(), Line::default()),
    };
    // Going to the tab is the one thing a box does, so the selected box says how.
    let go = if chosen {
        Line::from(" ⏎ Enter or click: go to this tab ")
            .fg(Color::Black)
            .bg(CYAN)
            .bold()
    } else {
        Line::from("click to go to this tab").dim()
    };
    let rows = Layout::vertical([Constraint::Length(1); 6]).split(inner);
    frame.render_widget(Paragraph::new(status), rows[0]);
    frame.render_widget(Paragraph::new(moved), rows[0]);
    for (row, line) in rows[1..].iter().zip([needs, item, pull, pull_state, go]) {
        frame.render_widget(Paragraph::new(line), *row);
    }
}

/// Draw until the developer quits, with each snapshot the gatherer sends.
pub(super) fn run(
    scope: &Path,
    snapshots: &mpsc::Receiver<Snapshot>,
    asks: &mpsc::Sender<()>,
) -> Result<()> {
    let scope = match dirs::home_dir().and_then(|h| scope.strip_prefix(h).ok().map(Path::to_owned))
    {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => scope.display().to_string(),
    };
    let mut app = App {
        scope,
        snapshot: None,
        project: None,
        state: None,
        selected: 0,
        follow: false,
        scroll: 0,
        notice: None,
        hits: Vec::new(),
        columns: 1,
        page: 1,
    };
    let mut terminal = ratatui::init();
    execute!(io::stdout(), EnableMouseCapture)?;
    let result = run_loop(&mut terminal, &mut app, snapshots, asks);
    let _ = execute!(io::stdout(), DisableMouseCapture);
    ratatui::restore();
    result
}

fn run_loop(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    snapshots: &mpsc::Receiver<Snapshot>,
    asks: &mpsc::Sender<()>,
) -> Result<()> {
    loop {
        while let Ok(snapshot) = snapshots.try_recv() {
            app.snapshot = Some(snapshot);
        }
        if app
            .notice
            .as_ref()
            .is_some_and(|(_, _, at)| at.elapsed() > NOTICE)
        {
            app.notice = None;
        }
        terminal.draw(|frame| app.draw(frame))?;
        if !event::poll(Duration::from_millis(250))? {
            continue;
        }
        match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                if !app.key(key.code, asks) {
                    return Ok(());
                }
            }
            Event::Mouse(mouse) => match mouse.kind {
                MouseEventKind::Down(MouseButton::Left) => app.click(mouse.column, mouse.row),
                MouseEventKind::ScrollDown => app.scroll = app.scroll.saturating_add(3),
                MouseEventKind::ScrollUp => app.scroll = app.scroll.saturating_sub(3),
                _ => {}
            },
            _ => {}
        }
    }
}
