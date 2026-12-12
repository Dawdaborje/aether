//! `--split-logs`: Aether's logs and SurrealDB's logs in two terminal panes.
//!
//! The logger (see `logging.rs`) writes each side to a channel; one thread draws them.
//! shortcut: panes follow the tail only (no scrolling), and anything else printed straight to
//! the terminal (a panic, `println!`) garbles the screen; use `--log-file` / `--db-log-file`
//! to keep a full record.

use std::{
    collections::VecDeque,
    io::{self, IsTerminal, Write},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};

use ratatui::{
    Frame,
    crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    layout::{Constraint, Layout, Rect},
    text::Line,
    widgets::{Block, Borders, Paragraph},
};

use super::args::Args;

/// Lines kept per pane.
const KEEP: usize = 5_000;

/// The two sinks the logger writes to while the panes are up.
pub struct Panes {
    pub aether: Box<dyn Write + Send>,
    pub db: Box<dyn Write + Send>,
}

struct PaneWriter(Sender<String>);

impl Write for PaneWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        for line in String::from_utf8_lossy(buf).lines() {
            // The window closed: nobody is reading, drop the line.
            let _ = self.0.send(line.to_string());
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Start the panes when `--split-logs` is given with `--serve` in a terminal.
pub fn start(args: &Args) -> Option<Panes> {
    if !args.split_logs {
        return None;
    }
    if args.serve.is_none() || !io::stdout().is_terminal() {
        eprintln!("--split-logs needs --serve in a terminal; logging as usual");
        return None;
    }
    let (aether_tx, aether_rx) = mpsc::channel();
    let (db_tx, db_rx) = mpsc::channel();
    thread::spawn(move || run(aether_rx, db_rx));
    Some(Panes {
        aether: Box::new(PaneWriter(aether_tx)),
        db: Box::new(PaneWriter(db_tx)),
    })
}

fn run(aether: Receiver<String>, db: Receiver<String>) {
    let mut terminal = ratatui::init();
    let (mut aether_lines, mut db_lines) = (VecDeque::new(), VecDeque::new());
    loop {
        push_all(&mut aether_lines, &aether);
        push_all(&mut db_lines, &db);
        if terminal.draw(|frame| draw(frame, &aether_lines, &db_lines)).is_err() {
            break;
        }
        if event::poll(Duration::from_millis(100)).unwrap_or(false)
            && let Ok(Event::Key(key)) = event::read()
            && key.kind == KeyEventKind::Press
            && (key.code == KeyCode::Char('q')
                || (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL)))
        {
            break;
        }
    }
    ratatui::restore();
    // Raw mode swallows Ctrl-C, so ask the server to shut down the way Ctrl-C would.
    #[cfg(unix)]
    unsafe {
        libc::raise(libc::SIGINT);
    }
    #[cfg(not(unix))]
    std::process::exit(130);
}

fn push_all(lines: &mut VecDeque<String>, rx: &Receiver<String>) {
    for line in rx.try_iter() {
        if lines.len() == KEEP {
            lines.pop_front();
        }
        lines.push_back(line);
    }
}

fn draw(frame: &mut Frame, aether: &VecDeque<String>, db: &VecDeque<String>) {
    let [top, bottom] =
        Layout::vertical([Constraint::Percentage(60), Constraint::Percentage(40)]).areas(frame.area());
    pane(frame, top, " Aether ", aether);
    pane(frame, bottom, " SurrealDB (q quits) ", db);
}

fn pane(frame: &mut Frame, area: Rect, title: &str, lines: &VecDeque<String>) {
    let rows = usize::from(area.height.saturating_sub(2));
    let tail = lines.iter().skip(lines.len().saturating_sub(rows));
    let text: Vec<Line> = tail.map(|line| Line::raw(line.as_str())).collect();
    frame.render_widget(
        Paragraph::new(text).block(Block::default().borders(Borders::ALL).title(title)),
        area,
    );
}
