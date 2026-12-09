//! The command bar's list: every action the app offers, built from the current state (one
//! show/hide and one events-panel command per calendar, a "Go to" command for a typed date).

use super::form_time::{date_text, parse_date};
use super::navigation::day_count_limits;
use super::preferences::{ClockFormat, ThemeChoice};
use super::zones::{ZoneMode, ZoneTarget};
use super::*;
use chrono::Datelike;

type Action = fn(&mut Shell, &mut Window, &mut Context<Shell>);

/// What a command does when it runs.
#[derive(Clone)]
pub(super) enum CommandAction {
    Run(Action),
    GoToDate(NaiveDate),
    Settings(&'static str),
    ToggleCalendar(String),
    CalendarPanel(String),
}

/// One entry of the command bar.
#[derive(Clone)]
pub(super) struct Command {
    pub(super) id: String,
    pub(super) label: String,
    /// The shortcut shown at the right, when it has one.
    pub(super) keys: Option<&'static str>,
    pub(super) action: CommandAction,
}

fn fixed(id: &str, label: &str, keys: Option<&'static str>, run: Action) -> Command {
    Command {
        id: id.to_owned(),
        label: label.to_owned(),
        keys,
        action: CommandAction::Run(run),
    }
}

/// The commands that do not depend on the data: navigation, views, layout, Settings pages, time
/// zones and the display choices.
fn fixed_commands() -> Vec<Command> {
    let mut commands = vec![
        fixed("go-today", "Go to today", Some("T"), |app, _, context| {
            app.go_today();
            context.notify();
        }),
        fixed(
            "go-previous",
            "Go to the previous period",
            None,
            |app, _, context| app.navigate(false, context),
        ),
        fixed(
            "go-next",
            "Go to the next period",
            None,
            |app, _, context| app.navigate(true, context),
        ),
        fixed(
            "new-event",
            "New event",
            Some("N"),
            |app, window, context| app.new_event(window, context),
        ),
        fixed(
            "view-day",
            "Switch to Day view",
            Some("D"),
            |app, _, context| app.set_view(GridView::Day, context),
        ),
        fixed(
            "view-week",
            "Switch to Week view",
            Some("W"),
            |app, _, context| app.set_view(GridView::Week, context),
        ),
        fixed(
            "view-month",
            "Switch to Month view",
            Some("M"),
            |app, _, context| app.set_view(GridView::Month, context),
        ),
        fixed(
            "days-shown",
            "Change days shown",
            None,
            |app, _, context| {
                if day_count_limits(app.view).is_some() {
                    app.day_count_open = true;
                    context.notify();
                }
            },
        ),
        fixed(
            "toggle-sidebar",
            "Show or hide the sidebar",
            Some("Ctrl \\"),
            |app, _, context| app.set_sidebar_hidden(!app.sidebar_hidden, context),
        ),
        fixed(
            "add-time-zone",
            "Add a time zone",
            None,
            |app, window, context| {
                if app.view == GridView::Month {
                    app.set_view(GridView::Week, context);
                }
                app.open_zone_menu(ZoneTarget::Primary, context);
                app.set_zone_mode(ZoneMode::Add, String::new(), window, context);
            },
        ),
        fixed(
            "add-account",
            "Add calendar account",
            None,
            |app, window, context| app.open_settings("accounts", window, context),
        ),
        fixed(
            "shortcuts",
            "Keyboard shortcuts",
            Some("?"),
            |app, _, context| {
                app.shortcuts_open = true;
                context.notify();
            },
        ),
        fixed(
            "settings",
            "Open settings",
            Some("Ctrl ,"),
            |app, window, context| app.show_settings(window, context),
        ),
        fixed(
            "theme-system",
            "Theme: follow Windows",
            None,
            |app, window, context| app.choose_theme(ThemeChoice::System, window, context),
        ),
        fixed(
            "theme-light",
            "Theme: light",
            None,
            |app, window, context| app.choose_theme(ThemeChoice::Light, window, context),
        ),
        fixed("theme-dark", "Theme: dark", None, |app, window, context| {
            app.choose_theme(ThemeChoice::Dark, window, context)
        }),
        fixed(
            "clock-12",
            "Time format: 12-hour",
            None,
            |app, _, context| {
                app.save_preferences(context, |preferences| {
                    preferences.clock = ClockFormat::Hours12
                })
            },
        ),
        fixed(
            "clock-24",
            "Time format: 24-hour",
            None,
            |app, _, context| {
                app.save_preferences(context, |preferences| {
                    preferences.clock = ClockFormat::Hours24
                })
            },
        ),
        fixed(
            "week-monday",
            "Week starts on Monday",
            None,
            |app, _, context| app.set_week_start(false, context),
        ),
        fixed(
            "week-sunday",
            "Week starts on Sunday",
            None,
            |app, _, context| app.set_week_start(true, context),
        ),
    ];
    commands.extend(
        super::settings::settings_pages().map(|(page, title)| Command {
            id: format!("settings-{page}"),
            label: format!("Settings: {title}"),
            keys: None,
            action: CommandAction::Settings(page),
        }),
    );

    commands
}

impl Shell {
    /// Every command the bar can list now, in display order. A typed date ("Dec 24",
    /// "2026-12-24") adds a "Go to" command in front.
    pub(super) fn commands(&self, query: &str) -> Vec<Command> {
        let year = Utc::now().with_timezone(&self.timezone).year();
        let mut commands: Vec<Command> = parse_date(query, year)
            .map(|date| Command {
                id: "go-to-date".to_owned(),
                label: format!("Go to {}", date_text(date, year)),
                keys: None,
                action: CommandAction::GoToDate(date),
            })
            .into_iter()
            .collect();
        commands.extend(fixed_commands());
        for account in &self.snapshot.accounts {
            for calendar in &account.calendars {
                let hidden = self.hidden_calendars.contains(&calendar.key);
                commands.push(Command {
                    id: format!("calendar-toggle-{}", calendar.key),
                    label: format!(
                        "{} calendar: {}",
                        if hidden { "Show" } else { "Hide" },
                        calendar.summary
                    ),
                    keys: None,
                    action: CommandAction::ToggleCalendar(calendar.key.clone()),
                });
                commands.push(Command {
                    id: format!("calendar-panel-{}", calendar.key),
                    label: format!("Events panel: {}", calendar.summary),
                    keys: None,
                    action: CommandAction::CalendarPanel(calendar.key.clone()),
                });
            }
        }

        commands
    }

    /// The commands whose name contains every word of `query`, in list order; all of them for an
    /// empty query. A "Go to" command for a typed date always stays.
    pub(super) fn matching_commands(&self, query: &str) -> Vec<Command> {
        let lowered = query.trim().to_lowercase();

        self.commands(query)
            .into_iter()
            .filter(|command| {
                let label = command.label.to_lowercase();
                matches!(command.action, CommandAction::GoToDate(_))
                    || lowered.split_whitespace().all(|word| label.contains(word))
            })
            .collect()
    }

    pub(super) fn run_command(
        &mut self,
        command: Command,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        self.close_command_bar(window, context);
        tracing::info!(action = "command_run", command = command.id.as_str());
        match command.action {
            CommandAction::Run(run) => run(self, window, context),
            CommandAction::GoToDate(date) => {
                self.select_date(date);
                context.notify();
            }
            CommandAction::Settings(page) => self.open_settings(page, window, context),
            CommandAction::ToggleCalendar(key) => {
                self.toggle_calendar_visibility(&key);
                context.notify();
            }
            CommandAction::CalendarPanel(key) => self.toggle_upcoming(&key, context),
        }
    }

    fn choose_theme(
        &mut self,
        choice: ThemeChoice,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        self.save_preferences(context, |preferences| preferences.theme = choice);
        self.apply_theme(window, context);
    }
}

#[cfg(test)]
mod tests {
    use super::fixed_commands;
    use core::prelude::v1::test;

    #[test]
    fn command_ids_are_unique_and_labelled() {
        let commands = fixed_commands();
        let mut ids: Vec<&str> = commands.iter().map(|command| command.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), commands.len());
        assert!(commands.iter().all(|command| !command.label.is_empty()));
    }
}
