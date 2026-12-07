//! The colour of a calendar: `calendarList.patch` on the account's own list entry.
//!
//! Not an event write, so it has no journal: setting a colour twice leaves the same colour, so a
//! caller that cannot tell whether a request got through (`WriteError::Unknown`) repeats it, and
//! the next calendar-list sync reads whatever Google holds in any case.

use super::{Syncer, WriteError};
use crate::{Error, Store};

pub struct CalendarColorRequest {
    pub account_id: String,
    pub calendar_id: String,
    /// Names the request in the answer and in the log; nothing is stored under it.
    pub operation_id: String,
    /// The wanted background colour as `0xRRGGBB`; the foreground (black or white) is derived.
    pub rgb: u32,
}

impl Syncer {
    /// Asks Google to colour the calendar and, once it confirms, records that colour in the cache.
    /// Returns the colour Google reports, which is `rgb` unless Google adjusted it. Every role may
    /// do this, because it changes only the account's own view of the calendar. A failure leaves
    /// the cache as it was.
    pub fn set_calendar_color(
        &mut self,
        store: &mut Store,
        request: &CalendarColorRequest,
        refresh_token: impl Fn(&str) -> Option<String>,
    ) -> Result<u32, WriteError> {
        let result = self.set_calendar_color_inner(store, request, &refresh_token);
        tracing::info!(
            action = "calendar_color_write",
            operation_id = %request.operation_id,
            account_id = %request.account_id,
            outcome = result.as_ref().map_or_else(|error| error.to_string(), |_| "applied".into())
        );

        result
    }

    fn set_calendar_color_inner(
        &mut self,
        store: &mut Store,
        request: &CalendarColorRequest,
        refresh_token: &impl Fn(&str) -> Option<String>,
    ) -> Result<u32, WriteError> {
        let known = store
            .calendars(&request.account_id)?
            .iter()
            .any(|calendar| calendar.id == request.calendar_id);
        if !known {
            return Err(Error::Google(brief_google::Error::NotFound).into());
        }
        let access_token = self.access_token(&request.account_id, refresh_token)?;

        match self
            .google
            .set_calendar_color(&access_token, &request.calendar_id, request.rgb)
        {
            Ok(entry) => {
                let confirmed =
                    brief_model::parse_hex_color(&entry.background_color).unwrap_or(request.rgb);
                store.set_calendar_color(
                    &request.account_id,
                    &request.calendar_id,
                    &brief_model::hex_color(confirmed),
                )?;

                Ok(confirmed)
            }
            Err(
                brief_google::Error::Unreachable
                | brief_google::Error::ServerUnavailable
                | brief_google::Error::InvalidResponse,
            ) => Err(WriteError::Unknown),
            Err(error) => {
                let error = Error::Google(error);
                self.forget_token_after(&request.account_id, &error);

                Err(error.into())
            }
        }
    }
}

#[cfg(test)]
mod tests;
