use super::*;

fn guest(email: &str, response: ResponseStatus) -> Attendee {
    Attendee {
        response,
        ..Attendee::invitee(email, None)
    }
}

#[test]
fn a_diff_names_who_is_added_and_removed_by_address_without_regard_to_case() {
    let current = [
        guest("ann@example.com", ResponseStatus::Accepted),
        guest("bob@example.com", ResponseStatus::Declined),
    ];
    let wanted = [
        Attendee::invitee("ANN@example.com", None),
        Attendee::invitee("cy@example.com", Some("Cy")),
    ];

    let diff = diff_attendees(&current, &wanted);

    assert_eq!(diff.added, ["cy@example.com"]);
    assert_eq!(diff.removed, ["bob@example.com"]);
    assert!(diff_attendees(&current, &current).is_empty());
}

#[test]
fn a_merged_list_is_complete_keeps_known_answers_and_drops_repeats() {
    let mut organizer = guest("me@example.com", ResponseStatus::Accepted);
    organizer.organizer = true;
    organizer.is_self = true;
    let current = [
        organizer.clone(),
        guest("ann@example.com", ResponseStatus::Declined),
    ];
    let wanted = [
        Attendee::invitee("ann@example.com", Some("Ann")),
        Attendee::invitee("new@example.com", None),
        Attendee::invitee("NEW@example.com", None),
        Attendee {
            optional: true,
            ..Attendee::invitee("me@example.com", None)
        },
    ];

    let merged = merged_attendees(&current, &wanted);

    assert_eq!(merged.len(), 3, "a repeated address is one guest");
    assert_eq!(
        merged[0].response,
        ResponseStatus::Declined,
        "the answer is Google's"
    );
    assert_eq!(merged[0].display_name.as_deref(), Some("Ann"));
    assert_eq!(merged[1].response, ResponseStatus::NeedsAction);
    assert!(merged[2].organizer && merged[2].is_self && merged[2].optional);
}

#[test]
fn google_names_map_both_ways_and_confidential_reads_as_private() {
    assert_eq!(Visibility::from_google("confidential"), Visibility::Private);
    assert_eq!(Visibility::from_google("private"), Visibility::Private);
    assert_eq!(Visibility::from_google("public"), Visibility::Public);
    assert_eq!(
        Visibility::from_google("something new"),
        Visibility::Default
    );
    assert_eq!(Visibility::Private.google_name(), "private");
    assert_eq!(Availability::from_google("transparent"), Availability::Free);
    assert_eq!(Availability::from_google("opaque"), Availability::Busy);
    assert_eq!(Availability::Free.google_name(), "transparent");
    assert_eq!(
        ResponseStatus::from_google("tentative"),
        ResponseStatus::Tentative
    );
    assert_eq!(
        ResponseStatus::from_google("?"),
        ResponseStatus::NeedsAction
    );
    assert_eq!(SendUpdates::None.google_name(), "none");
}

#[test]
fn addresses_are_checked_loosely() {
    for good in ["a@b.co", "first.last+tag@sub.example.com"] {
        assert!(is_plausible_email(good), "{good}");
    }
    for bad in [
        "", "a", "a@", "@b.co", "a@b", "a b@c.co", "a@@b.co", "a@.co", "a@b.",
    ] {
        assert!(!is_plausible_email(bad), "{bad}");
    }
}

#[test]
fn details_serialize_without_their_defaults_and_read_back() {
    assert_eq!(
        serde_json::to_string(&EventDetails::default()).unwrap(),
        "{}"
    );
    assert!(EventDetails::default().is_default());

    let details = EventDetails {
        attendees: vec![guest("ann@example.com", ResponseStatus::Accepted)],
        availability: Availability::Free,
        meet_link: Some("https://meet.google.com/abc-defg-hij".into()),
        ..EventDetails::default()
    };
    let text = serde_json::to_string(&details).unwrap();

    assert!(!text.contains("organizer") && !text.contains("recurrence"));
    assert_eq!(
        serde_json::from_str::<EventDetails>(&text).unwrap(),
        details
    );
    assert!(!details.is_default() && !details.is_series_master());
}

fn organizer(email: &str) -> Attendee {
    Attendee {
        organizer: true,
        is_self: true,
        response: ResponseStatus::Accepted,
        ..Attendee::invitee(email, None)
    }
}

#[test]
fn a_list_without_the_organizer_keeps_them_and_does_not_count_as_a_change() {
    let room = Attendee {
        resource: true,
        ..Attendee::invitee("room@resource.example.com", Some("Room 1"))
    };
    let current = [
        organizer("me@example.com"),
        guest("ann@example.com", ResponseStatus::Accepted),
        room.clone(),
    ];
    let wanted = [Attendee::invitee("ann@example.com", None)];

    assert!(
        diff_attendees(&current, &wanted).is_empty(),
        "the organizer and the room are not removable, so leaving them out changes nothing"
    );
    let merged = merged_attendees(&current, &wanted);
    let emails: Vec<_> = merged
        .iter()
        .map(|attendee| attendee.email.as_str())
        .collect();
    assert_eq!(
        emails,
        [
            "me@example.com",
            "room@resource.example.com",
            "ann@example.com"
        ]
    );
    assert!(merged[0].organizer && merged[1].resource);
    assert_eq!(merged[2].response, ResponseStatus::Accepted);
}

#[test]
fn a_guests_note_and_extra_people_survive_a_merge() {
    let current = [Attendee {
        comment: Some("running late".into()),
        additional_guests: 2,
        ..guest("ann@example.com", ResponseStatus::Tentative)
    }];

    let merged = merged_attendees(&current, &[Attendee::invitee("ann@example.com", None)]);

    assert_eq!(merged[0].comment.as_deref(), Some("running late"));
    assert_eq!(merged[0].additional_guests, 2);
}

#[test]
fn a_series_list_applies_the_change_to_the_masters_guests_not_the_occurrences() {
    let occurrence = [
        organizer("me@example.com"),
        guest("ann@example.com", ResponseStatus::Accepted),
    ];
    // The master also has Bob, who was taken off this one occurrence.
    let master = [
        organizer("me@example.com"),
        guest("ann@example.com", ResponseStatus::Accepted),
        guest("bob@example.com", ResponseStatus::Accepted),
    ];
    let wanted = [
        Attendee::invitee("me@example.com", None),
        Attendee::invitee("ann@example.com", None),
        Attendee::invitee("cy@example.com", None),
    ];

    let list = series_attendees(&occurrence, &master, &wanted).unwrap();
    let emails: Vec<_> = list
        .iter()
        .map(|attendee| attendee.email.as_str())
        .collect();

    assert_eq!(
        emails,
        [
            "me@example.com",
            "ann@example.com",
            "bob@example.com",
            "cy@example.com"
        ],
        "Cy is added, Bob stays because the user did not remove him"
    );
    assert!(
        series_attendees(&occurrence, &master, &occurrence).is_none(),
        "no change to the guests: the master's list is not sent"
    );
}

#[test]
fn a_series_list_follows_a_removal_and_an_optional_flag() {
    let occurrence = [
        guest("ann@example.com", ResponseStatus::Accepted),
        guest("bob@example.com", ResponseStatus::Accepted),
    ];
    let master = occurrence.clone();
    let wanted = [Attendee {
        optional: true,
        ..Attendee::invitee("ann@example.com", None)
    }];

    let list = series_attendees(&occurrence, &master, &wanted).unwrap();

    assert_eq!(list.len(), 1, "Bob is removed");
    assert!(list[0].optional);
    assert_eq!(list[0].response, ResponseStatus::Accepted);
}
